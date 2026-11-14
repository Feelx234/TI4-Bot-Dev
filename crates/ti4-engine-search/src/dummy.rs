//! Dummy seats and the game clock of the solo line (`docs/MCTS_SOLO.md`). Everything here is OFF unless a harness installs a [`DummyCfg`] on
//! the thread (`set_cfg`) or switches the trace on (`set_trace`).
//!
//! * [`Clock`]: counters a [`crate::Position`] keeps for every seat (own turns and actions of the round, who passed, cumulative actions),
//!   updated by the position itself, so a fork carries them. `Position::clock_t(seat)` is the fractional-round clock; `Position::win_stamp()`
//!   the exact moment a game ended.
//! * Dummy seats: a seat in `DummyCfg::mask` answers by [`answer`] (called from `RuleBotAgent::decide`, also inside the search's forks, and
//!   `default_tree` leaves its questions to the delegate): it drafts, plays its strategy cards, takes filler tactical actions and passes
//!   according to tables learned from real games ([`Tables`]), declines everything optional and lets the rule bot answer what is forced.
//! * The trace: draft picks, every own action-menu answer and the round-start token pools of real games, for the tables.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

use serde_json::{Value, json};
use ti4_engine_core::choice::{Ask, Choice, Opt, strategy, tactical, turn};

use crate::Position;

pub const MAXSEATS: usize = 8;

/// The phase of a game moment, for the clock and the win stamp.
pub const PHASE_NAMES: [&str; 4] = ["strategy", "action", "status", "agenda"];

/// Per-round action-count normalisers of the clock (own non-pass action-menu answers, cards included, a seat takes in round r on average: 468 rule-bot games).
pub const NORM: [f32; 6] = [5.1, 5.3, 5.7, 6.0, 6.1, 6.2];

/// The exact moment a game was won.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Win {
    pub seat: u8,
    pub round: u32,
    /// 0 strategy, 1 action, 2 status, 3 agenda.
    pub phase: u8,
    /// The winner's own actions of that round before the win.
    pub acts_round: u8,
    /// The winner's cumulative own actions at the win.
    pub acts_total: u16,
    /// The fractional-round clock of the win.
    pub t: f32,
}

/// What a position counts for the clock (copied by `fork`).
#[derive(Debug, Clone, Copy, Default)]
pub struct Clock {
    pub round: u32,
    /// Non-pass action-menu answers per seat this round.
    pub acts: [u8; MAXSEATS],
    /// Action-menu answers per seat this round (passes included).
    pub turns: [u8; MAXSEATS],
    /// Bit mask of the seats that passed this round.
    pub passed: u8,
    /// Cumulative non-pass action-menu answers per seat.
    pub total: [u16; MAXSEATS],
    /// Draft picks of this round so far.
    pub drafts: u8,
    /// The last round the dummy seats' tokens were topped up.
    pub dummy_round: u32,
    /// Victory points of the first four seats at the end of each round (index round-1).
    pub vp_end: [[i16; 4]; 16],
    pub win: Option<Win>,
    /// The speaker of the first strategy phase.
    pub speaker0: u8,
    /// The clock at which each of the first four seats first reached VP level 1..=10 (index level-1; negative: not reached).
    pub vp_t: [[f32; 10]; 4],
    pub vp_seen: [i8; 4],
    /// Per round (index round-1): the seats (bit mask) that did not control their whole home system when the status phase began (61.16).
    pub status_home_bars: [u8; 16],
    /// The last round whose status phase was counted in `status_home_bars`.
    pub status_round: u32,
}

impl Clock {
    /// The fractional round clock for `seat` at `round`/`phase` (0 strategy, 1 action, 2 status, 3 agenda): `(round - 1) + f`, `f` in [0, 1):
    /// strategy phase 0.00-0.08 by the draft picks made; action phase 0.08-0.80 by `p`, the seat's progress (`a / (a + N_round / 4)` until it passes, 1 after); the status phase 0.86 (its scoring comes first), the agenda phase 0.96.
    #[must_use]
    pub fn t(&self, seat: usize, round: u32, phase: u8) -> f32 {
        let f = match phase {
            0 => 0.08 * f32::from(self.drafts.min(8)) / 8.0,
            1 => {
                let p = if self.passed >> seat & 1 == 1 {
                    1.0
                } else {
                    let a = f32::from(self.acts[seat]);
                    a / (a + 0.25 * NORM[(round.max(1) as usize - 1).min(NORM.len() - 1)])
                };
                0.08 + 0.72 * p
            }
            2 => 0.86,
            _ => 0.96,
        };
        (round.max(1) - 1) as f32 + f
    }

    /// Start a new round's counters (round `round`).
    pub fn reset_round(&mut self, round: u32) {
        self.round = round;
        self.acts = [0; MAXSEATS];
        self.turns = [0; MAXSEATS];
        self.passed = 0;
        self.drafts = 0;
    }
}

// ---------------------------------------------------------------------------------------------------------------------------------
// Tables learned from real games
// ---------------------------------------------------------------------------------------------------------------------------------

fn rb(round: u32) -> u32 {
    round.clamp(1, 6)
}

const MIN_CELL: f64 = 20.0;

/// The learned behaviour tables (`tools/mcts/solo/make_tables.py` writes them from the trace of real games).
///
/// JSON: `{"draft": {"r<rb>|p<pick>"|"p<pick>"|"r<rb>"|"all": {"off": [8], "ch": [8]}}, "play": {"c<init>|r<rb>"|"c<init>"|"all|r<rb>"|"all":
/// [counts of own turn 1..=10]}, "pass": {"r<rb>"|"all": [counts of the turn the pass is taken, 1..=12]}}`; cards by initiative 1..8.
#[derive(Debug, Clone, Default)]
pub struct Tables {
    pub draft: BTreeMap<String, ([f64; 8], [f64; 8])>,
    pub play: BTreeMap<String, Vec<f64>>,
    pub pass: BTreeMap<String, Vec<f64>>,
}

fn arr8(v: &Value) -> [f64; 8] {
    let mut a = [0.0; 8];
    for (i, x) in v.as_array().into_iter().flatten().take(8).enumerate() {
        a[i] = x.as_f64().unwrap_or(0.0);
    }
    a
}

fn vecs(v: &Value) -> BTreeMap<String, Vec<f64>> {
    v.as_object().into_iter().flatten().map(|(k, x)| (k.clone(), x.as_array().into_iter().flatten().map(|n| n.as_f64().unwrap_or(0.0)).collect())).collect()
}

impl Tables {
    /// # Errors
    /// Text that is not the table JSON.
    pub fn from_json(text: &str) -> Result<Self, String> {
        let v: Value = serde_json::from_str(text).map_err(|e| e.to_string())?;
        let draft = v.get("draft").and_then(Value::as_object).into_iter().flatten().map(|(k, c)| (k.clone(), (arr8(&c["off"]), arr8(&c["ch"])))).collect();
        Ok(Self { draft, play: vecs(&v["play"]), pass: vecs(&v["pass"]) })
    }

    /// The index of the card to draft among `avail` (initiatives 1..8), by the rate at which real seats took each card when it was on the table
    /// (`round`, `pick` = 0..7, the pick's place in the round's draft; backs off to simpler cells when the offers are thin), drawn by `u` in [0, 1).
    #[must_use]
    pub fn draft(&self, round: u32, pick: u32, avail: &[usize], u: f64) -> usize {
        let keys = [format!("r{}|p{pick}", rb(round)), format!("p{pick}"), format!("r{}", rb(round)), "all".to_owned()];
        let mut w = vec![1.0; avail.len()];
        for k in &keys {
            let Some((off, ch)) = self.draft.get(k) else { continue };
            let seen: f64 = avail.iter().map(|&c| off[c.saturating_sub(1).min(7)]).sum();
            if seen >= 30.0 {
                w = avail.iter().map(|&c| (ch[c.saturating_sub(1).min(7)] + 0.2) / (off[c.saturating_sub(1).min(7)] + 2.0)).collect();
                break;
            }
        }
        pick_weighted(&w, u)
    }

    fn cell<'a>(map: &'a BTreeMap<String, Vec<f64>>, keys: &[String]) -> Option<&'a Vec<f64>> {
        keys.iter().filter_map(|k| map.get(k)).find(|c| c.iter().sum::<f64>() >= MIN_CELL)
    }

    /// The turn (1-based) the pass is taken, drawn by `u`; at least 3 (two cards and the pass).
    #[must_use]
    pub fn pass_turn(&self, round: u32, u: f64) -> u32 {
        let keys = [format!("r{}", rb(round)), "all".to_owned()];
        let w: Vec<f64> = Self::cell(&self.pass, &keys).map_or_else(|| vec![0.0, 0.0, 1.0, 1.0, 1.0], |c| c.iter().enumerate().map(|(i, x)| if i < 2 { 0.0 } else { *x }).collect());
        pick_weighted(&w, u) as u32 + 1
    }

    /// The own turn (1-based) a card is played at, drawn by `u`, restricted to turns `1..=max` (renormalised). `flat`: the cell pooled over all cards.
    #[must_use]
    pub fn play_turn(&self, init: usize, round: u32, max: u32, flat: bool, u: f64) -> u32 {
        let keys = if flat { vec![format!("all|r{}", rb(round)), "all".to_owned()] } else { vec![format!("c{init}|r{}", rb(round)), format!("c{init}"), format!("all|r{}", rb(round)), "all".to_owned()] };
        let max = max.max(1) as usize;
        let w: Vec<f64> = Self::cell(&self.play, &keys).map_or_else(|| vec![1.0; max], |c| c.iter().take(max).copied().collect());
        let w = if w.iter().sum::<f64>() <= 0.0 { vec![1.0; max] } else { w };
        pick_weighted(&w, u) as u32 + 1
    }
}

fn pick_weighted(w: &[f64], u: f64) -> usize {
    let total: f64 = w.iter().sum();
    let mut x = u * total;
    for (i, v) in w.iter().enumerate() {
        if x < *v {
            return i;
        }
        x -= v;
    }
    w.len().saturating_sub(1)
}

/// splitmix64 of a key: the draws of a dummy are hashes of (game seed, seat, round, what), so replays and forks agree.
fn unit(seed: u64, seat: usize, round: u32, tag: u64) -> f64 {
    let mut z = seed ^ (seat as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15) ^ u64::from(round).wrapping_mul(0xbf58_476d_1ce4_e5b9) ^ tag.wrapping_mul(0x94d0_49bb_1331_11eb);
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^= z >> 31;
    (z >> 11) as f64 / (1u64 << 53) as f64
}

// ---------------------------------------------------------------------------------------------------------------------------------
// Configuration
// ---------------------------------------------------------------------------------------------------------------------------------

/// How a dummy times its strategy cards.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Timing {
    /// The turn drawn from the card x round table.
    Table,
    /// The turn drawn from the pooled table (every card and round alike): the old bench's flat hazard.
    Flat,
    /// Both cards at the first turns (no delay).
    Asap,
}

#[derive(Debug, Clone)]
pub struct DummyCfg {
    /// Bit mask of the dummy seats.
    pub mask: u8,
    pub tables: Rc<Tables>,
    pub timing: Timing,
    /// Extra tactical tokens at the start of every round (on top of the top-up).
    pub tok_add: i32,
    /// The tactical pool is topped up to at least this at the start of every round.
    pub tok_min: i32,
    /// Follow strategy card secondaries (default: decline, as the old bench did).
    pub follow: bool,
    /// `dseed=N`: the dummies' draws are keyed by N instead of the game seed (variance experiments: vary the engine or the dummies alone).
    pub dseed: Option<u64>,
}

thread_local! {
    static CFG: RefCell<Option<Rc<DummyCfg>>> = const { RefCell::new(None) };
    static TRACE: RefCell<Option<Vec<Value>>> = const { RefCell::new(None) };
    static COUNTERS: RefCell<BTreeMap<String, u64>> = const { RefCell::new(BTreeMap::new()) };
}

/// Install (or clear) the dummy configuration of this thread; also clears the counters.
pub fn set_cfg(cfg: Option<DummyCfg>) {
    CFG.with(|c| *c.borrow_mut() = cfg.map(Rc::new));
    COUNTERS.with(|c| c.borrow_mut().clear());
}

#[must_use]
pub fn cfg() -> Option<Rc<DummyCfg>> {
    CFG.with(|c| c.borrow().clone())
}

#[must_use]
pub fn is_dummy(seat: u8) -> bool {
    CFG.with(|c| c.borrow().as_ref().is_some_and(|c| seat < 8 && c.mask >> seat & 1 == 1))
}

/// Counters of what the dummies did in real play (forks do not count).
pub fn take_counters() -> BTreeMap<String, u64> {
    COUNTERS.with(|c| std::mem::take(&mut *c.borrow_mut()))
}

fn bump(key: &str) {
    COUNTERS.with(|c| *c.borrow_mut().entry(key.to_owned()).or_default() += 1);
}

/// Switch the trace of real-play events on (empty) or off.
pub fn set_trace(on: bool) {
    TRACE.with(|t| *t.borrow_mut() = on.then(Vec::new));
}

#[must_use]
pub fn trace_on() -> bool {
    TRACE.with(|t| t.borrow().is_some())
}

pub fn trace(ev: Value) {
    TRACE.with(|t| {
        if let Some(v) = t.borrow_mut().as_mut() {
            v.push(ev);
        }
    });
}

#[must_use]
pub fn take_trace() -> Vec<Value> {
    TRACE.with(|t| t.borrow_mut().as_mut().map(std::mem::take).unwrap_or_default())
}

// ---------------------------------------------------------------------------------------------------------------------------------
// The dummy's answers
// ---------------------------------------------------------------------------------------------------------------------------------

/// The initiative number (1..8) of a strategy card.
#[must_use]
pub fn init_of(card: ti4_engine_core::generated::StrategyCard) -> usize {
    usize::from(card.data().initiative)
}

/// The index of the option a dummy answers `choice` with, or `None` to let the rule bot answer (a forced, non-optional question).
/// `real`: the position plays the real game (counters).
#[must_use]
pub fn answer(pos: &Position, choice: &Choice) -> Option<usize> {
    let cfg = cfg()?;
    let seat = choice.actor.0;
    if !is_dummy(seat) {
        return None;
    }
    let real = pos.mode() == crate::Mode::Play;
    let s = usize::from(seat);
    let (seed, round) = (cfg.dseed.unwrap_or(pos.table().seed), pos.round());
    let opts = choice.opts.as_slice();
    let find = |f: &dyn Fn(&Opt) -> bool| opts.iter().position(f);
    let count = |k: &str| {
        if real {
            bump(k);
        }
    };
    match choice.ask {
        Ask::Strategy(strategy::Ask::Draft) => {
            let cards: Vec<(usize, usize)> = opts.iter().enumerate().filter_map(|(i, o)| if let Opt::Strategy(strategy::Opt::Card(c)) = o { Some((i, init_of(*c))) } else { None }).collect();
            if cards.is_empty() {
                return None;
            }
            let avail: Vec<usize> = cards.iter().map(|(_, c)| *c).collect();
            let u = unit(seed, s, round, 1 + u64::from(pos.clock().drafts));
            count("draft");
            Some(cards[cfg.tables.draft(round, u32::from(pos.clock().drafts), &avail, u)].0)
        }
        Ask::Turn(turn::Ask::ActionMenu) => {
            let k = u32::from(pos.clock().turns[s]) + 1;
            let unplayed: Vec<(usize, usize)> = opts.iter().enumerate().filter_map(|(i, o)| if let Opt::Turn(turn::Opt::Strategic { card, .. }) = o { Some((init_of(*card), i)) } else { None }).collect();
            let pass = find(&|o| matches!(o, Opt::Turn(turn::Opt::Pass)));
            let tactical = find(&|o| matches!(o, Opt::Turn(turn::Opt::Tactical)));
            let p_turn = if cfg.timing == Timing::Asap { 3 } else { cfg.tables.pass_turn(round, unit(seed, s, round, 100)) };
            let when = |init: usize| -> u32 {
                match cfg.timing {
                    Timing::Asap => 1,
                    t => cfg.tables.play_turn(init, round, p_turn.saturating_sub(1).max(1), t == Timing::Flat, unit(seed, s, round, 200 + init as u64)),
                }
            };
            if unplayed.is_empty() {
                if k >= p_turn || tactical.is_none() {
                    count(if k >= p_turn { "pass" } else { "pass_no_tactical" });
                    return pass;
                }
                count("filler_tactical");
                return tactical;
            }
            let n = unplayed.len() as u32;
            let (_, best) = unplayed.iter().map(|&(init, i)| ((when(init), init), i)).min().map(|(key, i)| (key, i))?;
            let due = unplayed.iter().any(|&(init, _)| when(init) <= k) || k + n >= p_turn;
            if due || tactical.is_none() {
                count(if due { "play_card" } else { "play_card_no_tactical" });
                return Some(best);
            }
            count("filler_tactical");
            tactical
        }
        // A filler tactical action: a random legal system, nothing moved.
        Ask::Tactical(tactical::Ask::Activate { .. }) => {
            let cands: Vec<usize> = (0..opts.len()).filter(|&i| !opts[i].is_decline()).collect();
            if cands.is_empty() {
                return find(&Opt::is_decline);
            }
            let u = unit(seed, s, round, 300 + u64::from(pos.clock().turns[s]));
            count("activate");
            Some(cands[(u * cands.len() as f64) as usize % cands.len()])
        }
        Ask::Strategy(strategy::Ask::Follow { .. } | strategy::Ask::CrisisPact { .. }) if !cfg.follow => find(&|o| matches!(o, Opt::Strategy(strategy::Opt::Skip))).or_else(|| find(&Opt::is_decline)),
        // Everything optional is declined; what has no decline stays with the rule bot (forced sub-questions of a primary, token splits).
        _ => find(&Opt::is_decline).or_else(|| find(&|o| matches!(o, Opt::Done))).or_else(|| find(&|o| matches!(o, Opt::Turn(turn::Opt::EndTurn)))),
    }
}
