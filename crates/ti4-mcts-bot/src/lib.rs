//! The MCTS bot as a seat of the server (docs/MCTS_ALPHA.md).
//!
//! The server plays its games on the product's engine, one question at a time through a `Decider`, which sees its own seat's question
//! and nothing of the typed core. The search needs a [`Position`] of the core. This crate keeps one per MCTS seat, a **shadow** of the
//! game: it starts from the same `GameStart` as the server's game (the same table, the same seed) and is fed the answer of every seat
//! in the order they were given (the server's *tape*), replayed through `Position::answer_id` exactly as the self-play driver replays a
//! recorded game. At the seat's own question the shadow stands at the same question; the [`MctsAgent`] searches it (hidden cards
//! determinised, the 13 tree kinds searched, everything else answered by the rule bot with its view, as in the benches
//! `mcts_tables` / `mcts_selfplay`) and the answer goes back as an option id of the server's question.
//!
//! Anything that goes wrong (the shadow cannot follow the game, the net does not load, a search fails or answers with something the
//! server's question does not offer) is an `Err`: the caller answers that question with the rule bot and, for a shadow that lost the
//! game, keeps doing so ([`MctsSeat::is_dead`]). A game never fails because of this seat.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use ti4_engine::core_setup::GameStart;
use ti4_engine_core::choice::Pick;
use ti4_engine_search::agent::{Answer, Applied, Decision, SeatAgent};
use ti4_engine_search::{Node, Position, start_from};
use ti4_mcts::eval::NetEvaluator;
use ti4_mcts::play::EvalSpec;
use ti4_mcts::{Config, MctsAgent};
use ti4_mcts_net::Net;

/// The embedded weights: `net-gb` of `docs/MCTS_DISTILL_RESULTS.md` (d 48, mean pool, weights format 1; 476,636 bytes).
pub const NET_BYTES: &[u8] = include_bytes!("../assets/net-gb.t4w");

/// The only table the net was trained on: four players, these factions, the Learn-to-play map, rules version 36.
pub const FACTIONS: [&str; 4] = ["sol", "letnev", "xxcha", "jolnar"];
/// The strategy card set of the table (`card_set::POK`).
pub const CARD_SET: &str = "pok";
/// The stored name of the map of the table (`MapChoice::stored`).
pub const MAP: &str = "4pLearnToPlayPoK";

/// Wall-clock cap of one search. A search that reaches it stops with the simulations it has (the answer is the root's best so far).
pub const MAX_SEARCH: Duration = Duration::from_secs(8);
/// The completed-Q rescale floor of the lobby bot (seat key `qnorm=floor0.1` of the generator).
pub const QNORM_FLOOR: f32 = 0.1;

/// How strong the seat searches.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    /// 64 simulations of a full search, 16 of a fast one (the bench notation `64/16`).
    Fast,
    /// 256 / 64 simulations.
    Strong,
}

impl Level {
    /// The lobby's bot kind.
    #[must_use]
    pub const fn kind(self) -> &'static str {
        match self {
            Self::Fast => "mcts-fast",
            Self::Strong => "mcts-strong",
        }
    }

    /// The name players see.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Fast => "MCTS fast",
            Self::Strong => "MCTS strong",
        }
    }

    /// `(full, fast)` simulations per search.
    #[must_use]
    pub const fn sims(self) -> (usize, usize) {
        match self {
            Self::Fast => (64, 16),
            Self::Strong => (256, 64),
        }
    }

    #[must_use]
    pub fn from_kind(kind: &str) -> Option<Self> {
        [Self::Fast, Self::Strong].into_iter().find(|l| l.kind() == kind)
    }
}

/// Why a lobby table is outside what the net was trained on (`None`: fine). The wording is shown to the host.
#[must_use]
pub fn table_problem(players: usize, map: Option<&str>, card_set: &str, factions: &[String], thunders_edge: bool) -> Option<String> {
    let what = "The MCTS bots only play the table they were trained on";
    if players != 4 {
        return Some(format!("{what}: four players (this table has {players}). Use the Rule bot instead."));
    }
    if thunders_edge {
        return Some(format!("{what}: without Thunder's Edge. Use the Rule bot instead."));
    }
    if map != Some(MAP) {
        return Some(format!("{what}: the Learn to Play map for four players. Pick that map, or use the Rule bot."));
    }
    if card_set != CARD_SET {
        return Some(format!("{what}: the Prophecy of Kings strategy cards (set '{CARD_SET}', this table plays '{card_set}'). Use the Rule bot instead."));
    }
    let mut want: Vec<&str> = FACTIONS.to_vec();
    want.sort_unstable();
    let mut have: Vec<&str> = factions.iter().map(String::as_str).collect();
    have.sort_unstable();
    if have != want {
        return Some(format!("{what}: the factions Sol, Letnev, Xxcha and Jol-Nar, one each (choose them in the lobby). Use the Rule bot instead."));
    }
    None
}

static NET: OnceLock<Result<Arc<Net>, String>> = OnceLock::new();

/// The net, loaded once for the process and shared by every seat.
///
/// # Errors
/// The embedded weights do not fit this build (a build error; the caller falls back to the rule bot).
pub fn net() -> Result<Arc<Net>, String> {
    NET.get_or_init(|| NetEvaluator::from_bytes(NET_BYTES).map(Arc::new)).clone()
}

/// Process-wide counters (for the log and the timing runs).
#[derive(Debug, Default)]
pub struct Counters {
    /// Questions answered by this crate (searched, forced or delegated to the rule bot inside the agent).
    pub answered: AtomicU64,
    /// Questions the search ran for, and the nanoseconds the agent spent on all its answers.
    pub searched: AtomicU64,
    pub nanos: AtomicU64,
    pub max_nanos: AtomicU64,
    /// Questions handed back to the caller's rule bot.
    pub fallbacks: AtomicU64,
}

/// The counters of the process.
pub static COUNTERS: Counters = Counters {
    answered: AtomicU64::new(0),
    searched: AtomicU64::new(0),
    nanos: AtomicU64::new(0),
    max_nanos: AtomicU64::new(0),
    fallbacks: AtomicU64::new(0),
};

/// One answer of the game, in order: the player (the id the server's question names; the shadow maps it to its own seat number, which
/// follows the owners table of the typed core, not the server's seat order) and the option id.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Taped {
    pub player: String,
    pub id: String,
}

/// The answers of a game, every seat's, in the order they were given (replayed ones included).
pub type Tape = Arc<Mutex<Vec<Taped>>>;

/// One MCTS seat.
pub struct MctsSeat {
    level: Level,
    player: String,
    seat: u8,
    start: Option<GameStart>,
    pos: Option<Position>,
    agent: Option<MctsAgent>,
    applied: usize,
    memory: Option<ti4_engine_search::BotMemory>,
    dead: Option<String>,
}

impl MctsSeat {
    /// `start`: a copy of the server's `GameStart` (`None`: the shadow cannot be built, every question goes to the rule bot).
    #[must_use]
    pub fn new(level: Level, player: &str, game_seed: u64, start: Option<GameStart>) -> Self {
        let seat = 0;
        let mut s = Self { level, player: player.to_owned(), seat, start, pos: None, agent: None, applied: 0, memory: None, dead: None };
        if s.start.is_none() {
            s.dead = Some("no start of the game is kept (a game loaded from disk)".to_owned());
        }
        s.agent = net().ok().map(|n| {
            let (full, fast) = level.sims();
            let cfg = Config {
                gumbel_scale: 0.0,
                sims_full: full,
                sims_fast: fast,
                max_time: Some(MAX_SEARCH),
                // Completed-Q rescale floor 0.1 (bench 2026-12: 52.5% +-2.2 over 1,920 fresh games at 0.98x cost; docs/MCTS_GENERATION_TEACHER_KNOBS.md).
                qfloor: QNORM_FLOOR,
                seed: Config::default().seed ^ game_seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) ^ (u64::from(u8::try_from(player.len()).unwrap_or(0)) << 56) ^ player.bytes().fold(0u64, |h, b| h.wrapping_mul(31).wrapping_add(u64::from(b))),
                ..Config::default()
            };
            MctsAgent::new(cfg, EvalSpec::Net(n).build())
        });
        if s.agent.is_none() {
            s.dead = Some("the net did not load".to_owned());
        }
        s
    }

    /// The shadow lost the game (or never existed): this seat plays the rule bot from now on.
    #[must_use]
    pub const fn is_dead(&self) -> Option<&String> {
        self.dead.as_ref()
    }

    /// Stop searching for good (the caller saw the search panic).
    pub fn disable(&mut self, why: &str) {
        self.kill(why.to_owned());
    }

    #[must_use]
    pub const fn level(&self) -> Level {
        self.level
    }

    fn kill(&mut self, why: String) -> String {
        self.pos = None;
        self.agent = None;
        self.start = None;
        self.dead = Some(why.clone());
        why
    }

    /// Bring the shadow to the end of `tape`.
    fn sync(&mut self, tape: &[Taped]) -> Result<(), String> {
        if self.pos.is_none() {
            let start = self.start.clone().ok_or("no start")?;
            let pos = start_from(start)?;
            self.seat = pos
                .table()
                .seats
                .iter()
                .position(|s| *s == self.player)
                .and_then(|i| u8::try_from(i).ok())
                .ok_or_else(|| format!("{} is no seat of the shadow", self.player))?;
            self.pos = Some(pos);
            self.applied = 0;
        }
        let pos = self.pos.as_mut().ok_or("no position")?;
        let agent = self.agent.as_mut().ok_or("no agent")?;
        for (i, t) in tape.iter().enumerate().skip(self.applied) {
            let seat = pos.table().seats.iter().position(|s| *s == t.player).and_then(|i| u8::try_from(i).ok());
            let choice = match pos.node() {
                Node::Decide(c) if Some(c.actor.0) == seat => c.clone(),
                other => return Err(format!("answer {i}: the shadow waits for {other:?}, the game's answer is by {}", t.player)),
            };
            // The product puts (renders) every question it asks: the shadow does too, so the code table numbers alike.
            let _ = pos.rendered();
            let answer = Answer::Id(t.id.clone());
            let pick = pos.resolve(&answer);
            pos.apply(Decision::from(answer.clone())).map_err(|e| format!("answer {i} ({}): {e}", t.id))?;
            if t.player == self.player
                && let Some(memory) = self.memory.take()
            {
                pos.set_bot_memory(memory);
            }
            let applied = Applied::Decision { seat: choice.actor.0, answer, choice: Box::new(choice), pick };
            agent.observe(pos, &applied);
            for (request, faces) in pos.rolled().to_vec() {
                agent.observe(pos, &Applied::Chance { request, faces });
            }
        }
        self.applied = tape.len();
        Ok(())
    }

    /// The index in `options` (the ids of the server's question, in its order) of the answer for the question the game waits on, which
    /// must be this seat's.
    ///
    /// # Errors
    /// The shadow could not follow the game, or the search failed, or its answer is no option of the server's question. The seat is
    /// dead after the first kind; after the others only this question is lost.
    pub fn decide(&mut self, tape: &[Taped], options: &[String]) -> Result<usize, String> {
        if let Some(why) = &self.dead {
            return Err(why.clone());
        }
        COUNTERS.answered.fetch_add(1, Ordering::Relaxed);
        if let Err(e) = self.sync(tape) {
            return Err(self.kill(format!("the shadow lost the game: {e}")));
        }
        let t0 = Instant::now();
        let (Some(pos), Some(agent)) = (self.pos.as_mut(), self.agent.as_mut()) else { return Err("no shadow".to_owned()) };
        let choice = match pos.node() {
            Node::Decide(c) if c.actor.0 == self.seat => c.clone(),
            other => {
                let why = format!("the shadow waits for {other:?}, not for seat {}", self.seat);
                return Err(self.kill(why));
            }
        };
        let rendered = pos.rendered().ok_or("the shadow's question does not render")?;
        let shadow_ids: Vec<&str> = rendered.options.iter().map(|o| o.id.as_str()).collect();
        if shadow_ids.len() != options.len() || shadow_ids.iter().zip(options).any(|(a, b)| *a != b.as_str()) {
            let why = format!("the shadow's question differs from the server's ({} vs {} options)", shadow_ids.len(), options.len());
            return Err(self.kill(why));
        }
        let before = agent.counts.searched;
        let decision = agent.decide(pos, &choice).map_err(|e| format!("search: {e}"))?;
        let index = match &decision.answer {
            Answer::Index(i) => Some(*i),
            Answer::Id(id) => options.iter().position(|o| o == id),
            Answer::Pick(p) => pick_index(pos, *p),
        };
        let spent = u64::try_from(t0.elapsed().as_nanos()).unwrap_or(u64::MAX);
        COUNTERS.nanos.fetch_add(spent, Ordering::Relaxed);
        COUNTERS.max_nanos.fetch_max(spent, Ordering::Relaxed);
        if agent.counts.searched > before {
            COUNTERS.searched.fetch_add(1, Ordering::Relaxed);
        }
        // A rule-bot answer of the agent carries the bot's movement memory: it belongs to the shadow, installed when the answer is
        // applied (the next sync), as the driver installs it with the answer.
        self.memory = decision.memory;
        index.filter(|i| *i < options.len()).ok_or_else(|| "the search's answer is no option of the question".to_owned())
    }
}

fn pick_index(pos: &Position, pick: Pick) -> Option<usize> {
    pos.legal().iter().position(|p| *p == pick)
}
