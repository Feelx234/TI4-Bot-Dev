//! Labels for the greedy value net (`docs/MCTS_GREEDY_VALUE.md`): the victory points each seat GAINS between a position and the end of its
//! round, collected from real playouts in one pass (no replay, no search).
//!
//! A [`Collector`] is shared by the four seat agents ([`DataAgent`]) of a game. At every tree question (`default_tree`: a tree kind with
//! 2+ legal answers) it encodes the actor's view (the same record the policy/value net reads) and remembers the points of all seats. The
//! round ends when the engine's round counter moves on (the next strategy phase begins, after the status phase's scoring and the agenda
//! phase), or the game ends: every pending record then gets `gain[seat] = vp_now[seat] - vp_then[seat]`.
//!
//! The records go through the ordinary shard writer: the gains (absolute seats, rotated by the writer to the actor-relative order) are in
//! the `vp` column (divided by 10, as the writer does), the game outcome in `z` (for a later win-net hybrid), the policy target is empty.

use ti4_engine_core::choice::Choice;
use ti4_engine_search::Position;
use ti4_engine_search::advance::default_tree;
use ti4_engine_search::agent::{Answer, Decision, RuleBotAgent, SeatAgent};
use ti4_engine_search::chance::SearchRng;
use ti4_mcts_features::encode::{self, Encoder};
use ti4_mcts_features::kind::tree_kind_of;
use ti4_mcts_features::shard::{Meta, Record};

use crate::canon::{MoveKey, after_pick, candidates, is_move};
use crate::value::SEATS;

/// One position waiting for its round to end.
struct Pending {
    record: Record,
    vp_then: Vec<i16>,
    support_then: Vec<i32>,
}

/// A record whose own round is over (gain 1 known) and whose next round is running.
struct Awaiting {
    record: Record,
    gain1: [f32; SEATS],
    end1_vp: Vec<i16>,
    end1_support: Vec<i32>,
}

/// Counts of the Support for the Throne trades the seats made (rule bots answer and propose all trades).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SupportTrades {
    /// Trade questions seen whose text names a Support for the Throne.
    pub questions: u64,
    /// ... of which the seat accepted or proposed (a deal that moves one).
    pub moved: u64,
}

/// The collector of one game.
pub struct Collector {
    enc: Encoder,
    game: u64,
    seed: u64,
    round: u32,
    pending: Vec<Pending>,
    awaiting: Vec<Awaiting>,
    /// Finished records: (record, gain until the end of its round, gain over the next round, whether that round took place before the game ended), absolute seats.
    pub done: Vec<(Record, [f32; SEATS], [f32; SEATS], bool)>,
    /// Class histograms of the next-round gain (round buckets 1, 2, 3+), counted where the round took place.
    pub hist2: [[u64; 6]; 3],
    pub support: SupportTrades,
    /// Seat-rounds (seat, round) whose gain contained Support for the Throne points (subtracted from the labels), and the net points.
    pub support_rounds: Vec<(u8, u32, i32)>,
    /// Class histograms of the labels per round bucket (round 1, 2, 3+), with and without the Support points: `[bucket][class]` (class = gain clamped to 0..=5).
    pub hist_raw: [[u64; 6]; 3],
    pub hist_net: [[u64; 6]; 3],
    /// Per round-1 / later split counters for reports.
    pub names: Option<[Vec<String>; 5]>,
    version: u32,
}

impl Collector {
    #[must_use]
    pub fn new(game: u64, seed: u64, version: u32) -> Self {
        Self { enc: Encoder::with_version(version), game, seed, round: 0, pending: Vec::new(), awaiting: Vec::new(), done: Vec::new(), hist2: [[0; 6]; 3], support: SupportTrades::default(), support_rounds: Vec::new(), hist_raw: [[0; 6]; 3], hist_net: [[0; 6]; 3], names: None, version }
    }

    /// The round `self.round` is over (the counter moved on, or `last`: the game ended): records of the round before it get their next-round gain,
    /// the records of this round their own gain (and, when the game is over, a masked next-round gain of 0).
    fn finish_round(&mut self, vp_now: &[i16], support_now: &[i32], last: bool) {
        let round = self.round;
        let diff = |now: &[i16], then: &[i16], sn: &[i32], st: &[i32], s: usize| -> f32 {
            let sup = sn.get(s).copied().unwrap_or(0) - st.get(s).copied().unwrap_or(0);
            f32::from(now.get(s).copied().unwrap_or(0) - then.get(s).copied().unwrap_or(0)) - sup as f32
        };
        for a in std::mem::take(&mut self.awaiting) {
            let mut g2 = [0.0f32; SEATS];
            for (s, g) in g2.iter_mut().enumerate() {
                *g = diff(vp_now, &a.end1_vp, support_now, &a.end1_support, s);
                let b = (round.max(2) as usize - 2).min(2);
                self.hist2[b][(*g as i32).clamp(0, 5) as usize] += 1;
            }
            self.done.push((a.record, a.gain1, g2, true));
        }
        let mut seen_round = [false; SEATS];
        for p in std::mem::take(&mut self.pending) {
            let mut gain = [0.0f32; SEATS];
            for (s, g) in gain.iter_mut().enumerate() {
                let sup = support_now.get(s).copied().unwrap_or(0) - p.support_then.get(s).copied().unwrap_or(0);
                let raw = vp_now.get(s).copied().unwrap_or(0) - p.vp_then.get(s).copied().unwrap_or(0);
                *g = f32::from(raw) - sup as f32;
                let b = (round.max(1) as usize - 1).min(2);
                self.hist_raw[b][raw.clamp(0, 5) as usize] += 1;
                self.hist_net[b][(*g as i32).clamp(0, 5) as usize] += 1;
                if sup != 0 && !seen_round[s] {
                    seen_round[s] = true;
                    self.support_rounds.push((s as u8, round, sup));
                }
            }
            if last {
                self.done.push((p.record, gain, [0.0; SEATS], false));
            } else {
                self.awaiting.push(Awaiting { record: p.record, gain1: gain, end1_vp: vp_now.to_vec(), end1_support: support_now.to_vec() });
            }
        }
    }

    /// The round counter moved on (or first call): close the old round.
    pub fn tick(&mut self, pos: &Position) {
        let r = pos.round();
        if r != self.round {
            let vp = pos.vp();
            self.finish_round(&vp, &pos.support_vp(), false);
            self.round = r;
        }
    }

    /// The game is over with these points: close the last round.
    pub fn end(&mut self, vp: &[i16], support: &[i32]) {
        self.finish_round(vp, support, true);
    }

    /// Encode the tree question `choice` at `pos` as a pending record.
    pub fn note(&mut self, pos: &Position, choice: &Choice) {
        let Some(seen) = pos.seen() else { return };
        let enc = self.enc.encode(&seen, choice);
        if self.names.is_none() {
            self.names = Some(encode::column_names_v(&seen, choice, self.version));
        }
        let mut rel = [0u8; SEATS];
        for (i, s) in encode::relative_seats(&seen, choice.actor).iter().take(SEATS).enumerate() {
            rel[i] = s.0;
        }
        let meta = Meta {
            game: self.game,
            seed: self.seed,
            round: pos.round(),
            actor: choice.actor.0,
            faction: enc.seat_fac.first().copied().unwrap_or(-1),
            ask_kind: enc.ask_kind,
            tree_kind: tree_kind_of(choice).and_then(|k| i8::try_from(k.index()).ok()).unwrap_or(-1),
            smart: true,
            picked: 0,
            decision: u32::try_from(pos.decisions()).unwrap_or(u32::MAX),
            net: 0,
            sims: 0,
            rel,
            played: 0,
            noise: false,
        };
        let pi = vec![0.0; enc.k()];
        self.pending.push(Pending { record: Record { enc, pi, meta }, vp_then: pos.vp(), support_then: pos.support_vp() });
    }
}

/// A rule-bot seat that feeds a [`Collector`], with epsilon-exploration at the tree questions (a uniformly drawn candidate).
pub struct DataAgent {
    pub shared: std::rc::Rc<std::cell::RefCell<Collector>>,
    pub fallback: RuleBotAgent,
    pub epsilon: f64,
    pub seed: u64,
    last_move: Option<(u8, MoveKey)>,
}

impl DataAgent {
    #[must_use]
    pub fn new(shared: std::rc::Rc<std::cell::RefCell<Collector>>, epsilon: f64, seed: u64) -> Self {
        Self { shared, fallback: RuleBotAgent::seeing(), epsilon, seed, last_move: None }
    }
}

impl SeatAgent for DataAgent {
    fn decide(&mut self, pos: &Position, choice: &Choice) -> Result<Decision, String> {
        let mut c = self.shared.borrow_mut();
        c.tick(pos);
        let tree = default_tree(pos, choice);
        if tree {
            c.note(pos, choice);
        }
        drop(c);
        let actor = choice.actor.0;
        if !tree {
            let d = self.fallback.decide(pos, choice)?;
            self.count_support(pos, &d);
            return Ok(d);
        }
        let lm = self.last_move.filter(|(s, _)| is_move(choice) && *s == actor);
        let cands = candidates(pos, choice, lm);
        let mut rng = SearchRng::at(self.seed, &[pos.decisions() as u64, u64::from(actor), 0x6772_6565]);
        let explore = self.epsilon > 0.0 && cands.len() > 1 && crate::gumbel::uniform(&mut rng) < self.epsilon;
        let option = if explore {
            let k = (crate::gumbel::uniform(&mut rng) * cands.len() as f64) as usize;
            cands[k.min(cands.len() - 1)]
        } else {
            let d = self.fallback.decide(pos, choice)?;
            // The rule bot's own answer (it may be outside the candidate filter: it is then played as it is).
            if let Answer::Id(id) = &d.answer
                && let Some(i) = pos.rendered().and_then(|r| r.options.iter().position(|o| &o.id == id))
            {
                self.last_move = after_pick(choice, choice.opts.as_slice().get(i));
            } else {
                self.last_move = None;
            }
            return Ok(d);
        };
        let pick = choice.pick(option).ok_or("the explored option has no pick")?;
        self.last_move = after_pick(choice, choice.opts.as_slice().get(option));
        Ok(Answer::Pick(pick).into())
    }
}

impl DataAgent {
    fn count_support(&self, pos: &Position, d: &Decision) {
        let Some(r) = pos.rendered() else { return };
        let sub = r.context.as_ref().map(|c| c.subtype.as_str());
        if !matches!(sub, Some("answer_transaction" | "propose_transaction")) {
            return;
        }
        let key = "support:";
        let Answer::Id(id) = &d.answer else { return };
        let chosen = r.options.iter().find(|o| &o.id == id);
        let mut c = self.shared.borrow_mut();
        if r.prompt.contains(key) || r.options.iter().any(|o| o.label.contains(key)) {
            c.support.questions += 1;
        }
        if let Some(o) = chosen
            && !o.is_decline()
            && (r.prompt.contains(key) || o.label.contains(key))
        {
            c.support.moved += 1;
        }
    }
}
