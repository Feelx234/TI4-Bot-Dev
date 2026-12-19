//! What the search asks of a position: priors over the candidates and a 4-seat value (`docs/MCTS_BOT_PLAN.md` 1.2, 3.2).
//!
//! * [`Uniform`]: flat priors, uniform value (the plumbing floor).
//! * [`RuleBotPrior`]: the rule bot's pick as the prior (`weight` of the mass on it), a heuristic value (uniform or the VP share).
//! * [`Rollout`]: a rule-bot rollout from the position (to the end, or `horizon` answers then the VP share) as the value; flat or
//!   rule-bot priors.
//! * [`NetEvaluator`]: the policy + value net of `ti4-mcts-net` (lane L4) on the features of `ti4-mcts-features`: the option logits
//!   of the candidates and the win head as the value (wired at integration 30).
//! * [`FnEvaluator`]: any closure that maps the position, the choice and the candidates to logits and an actor-relative value.

use std::path::Path;
use std::sync::Arc;

use ti4_engine_core::choice::Choice;
use ti4_engine_core::seen::Seen;
use ti4_mcts_features::encode::{self, Encoded, Encoder, Layout, MAX_OBJ, MAX_SYS};
use ti4_mcts_net::{Net, Scratch};
use ti4_engine_search::agent::{RuleBotAgent, SeatAgent};
use ti4_engine_search::chance::SearchRng;
use ti4_engine_search::{Node, Position};

use crate::value::{SEATS, UNIFORM, Value, outcome_value, to_relative, vp_value};

/// An evaluation of a decision position.
#[derive(Debug, Clone, PartialEq)]
pub struct Evaluation {
    /// One logit per candidate (the order of the candidate list the search passed).
    pub logits: Vec<f32>,
    /// Win probabilities, **actor-relative** (`value[0]` the actor of the choice, then the seats after it in seat order).
    pub value: Value,
}

/// Priors and value of decision positions.
pub trait Evaluator {
    /// Evaluate the question `choice` at `pos` over `candidates` (option indexes of `choice`). `key` names the tree node (a stochastic
    /// evaluator seeds itself with it, so the search stays deterministic). `pos` may be forked, never changed.
    ///
    /// # Errors
    /// A message that fails the expansion (the search drops the edge).
    fn evaluate(&mut self, pos: &Position, choice: &Choice, candidates: &[usize], key: u64) -> Result<Evaluation, String>;

    /// A short name for reports.
    fn name(&self) -> String {
        "evaluator".to_owned()
    }

    /// Called once per search with the real root position, before anything is evaluated (the greedy leaf measures gains from it).
    fn begin_search(&mut self, _root: &Position) {}

    /// The absolute value of an ended game, if this evaluator values it itself (default: the win vector of the outcome).
    fn terminal_value(&mut self, _pos: &Position) -> Option<Value> {
        None
    }

    /// Only the option logits (round mode's minor questions: the policy's top candidate); default: those of [`Self::evaluate`].
    ///
    /// # Errors
    /// As [`Self::evaluate`].
    fn policy(&mut self, pos: &Position, choice: &Choice, candidates: &[usize], key: u64) -> Result<Vec<f32>, String> {
        self.evaluate(pos, choice, candidates, key).map(|e| e.logits)
    }

    /// A fused node (docs/MCTS_NEWKINDS.md): one logit per pair. Default: the first options' logits, each shared by its pairs (minus
    /// `ln` of their count, so a first option's prior mass does not grow with its follow-ups).
    ///
    /// # Errors
    /// As [`Self::evaluate`].
    fn evaluate_fused(&mut self, pos: &Position, choice: &Choice, fused: &crate::fuse::Fused, key: u64) -> Result<Evaluation, String> {
        let e = self.evaluate(pos, choice, &fused.firsts, key)?;
        let count = |fi: usize| fused.pairs.iter().filter(|p| p.0 == fi).count().max(1) as f32;
        let logits = fused.pairs.iter().map(|&(fi, _)| e.logits.get(fi).copied().unwrap_or(0.0) - count(fi).ln()).collect();
        Ok(Evaluation { logits, value: e.value })
    }
}

/// Flat priors, uniform value.
#[derive(Debug, Clone, Copy, Default)]
pub struct Uniform;

impl Evaluator for Uniform {
    fn evaluate(&mut self, _pos: &Position, _choice: &Choice, candidates: &[usize], _key: u64) -> Result<Evaluation, String> {
        Ok(Evaluation { logits: vec![0.0; candidates.len()], value: UNIFORM })
    }

    fn name(&self) -> String {
        "uniform".to_owned()
    }
}

/// The leaf value of the non-rollout stubs.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum LeafValue {
    Uniform,
    /// `softmax(vp / temp)` of the position's points.
    VpShare { temp: f32 },
}

impl LeafValue {
    fn of(self, pos: &Position) -> Value {
        match self {
            Self::Uniform => UNIFORM,
            Self::VpShare { temp } => vp_value(&pos.vp(), temp),
        }
    }
}

/// Logits that give `weight` of the softmax mass to candidate `at` and spread the rest evenly (flat when `at` is `None`).
#[must_use]
pub fn one_hot_logits(k: usize, at: Option<usize>, weight: f32) -> Vec<f32> {
    let mut logits = vec![0.0; k];
    if let Some(at) = at.filter(|a| *a < k)
        && k > 1
    {
        let w = weight.clamp(1e-3, 1.0 - 1e-3);
        logits[at] = (w / (1.0 - w) * (k - 1) as f32).ln();
    }
    logits
}

/// The rule bot's pick as the prior.
#[derive(Debug, Clone, Copy)]
pub struct RuleBotPrior {
    /// The prior mass on the rule bot's pick (when it is a candidate).
    pub weight: f32,
    pub value: LeafValue,
}

impl Default for RuleBotPrior {
    fn default() -> Self {
        Self { weight: 0.6, value: LeafValue::VpShare { temp: 2.0 } }
    }
}

impl RuleBotPrior {
    /// The logits alone.
    ///
    /// # Errors
    /// The rule bot's error.
    pub fn logits(&self, pos: &Position, candidates: &[usize], key: u64) -> Result<Vec<f32>, String> {
        let bot = RuleBotAgent { view: true, seed: Some(key), index: None };
        let (picked, _, _, _) = bot.pick(pos)?;
        Ok(one_hot_logits(candidates.len(), candidates.iter().position(|c| *c == picked), self.weight))
    }
}

impl Evaluator for RuleBotPrior {
    fn evaluate(&mut self, pos: &Position, choice: &Choice, candidates: &[usize], key: u64) -> Result<Evaluation, String> {
        let logits = self.logits(pos, candidates, key)?;
        Ok(Evaluation { logits, value: to_relative(&self.value.of(pos), usize::from(choice.actor.0) % SEATS) })
    }

    fn name(&self) -> String {
        "rule-prior".to_owned()
    }
}

/// A rollout by the rule bot (with its view, seeded by the node) as the value: to the end of the game, or `horizon` answers and then
/// the VP share at `temp`. Chance requests are answered from the search's own stream (seeded by the node).
#[derive(Debug, Clone, Copy)]
pub struct Rollout {
    pub horizon: usize,
    pub temp: f32,
    /// Rule-bot priors (else flat).
    pub prior: Option<RuleBotPrior>,
    /// Answers given by all rollouts (accounting).
    pub answers: u64,
}

impl Rollout {
    /// A rollout of at most `horizon` answers with flat priors.
    #[must_use]
    pub const fn new(horizon: usize) -> Self {
        Self { horizon, temp: 2.0, prior: None, answers: 0 }
    }

    /// The same with rule-bot priors.
    #[must_use]
    pub const fn with_rule_prior(mut self) -> Self {
        self.prior = Some(RuleBotPrior { weight: 0.6, value: LeafValue::Uniform });
        self
    }

    /// The absolute value of a rollout from `pos`.
    ///
    /// # Errors
    /// A failed position or a rule-bot error.
    pub fn value(&mut self, pos: &Position, key: u64) -> Result<Value, String> {
        let mut p = pos.fork_search();
        let mut rng = SearchRng::at(key, &[0x726f_6c6c]);
        let mut bot = RuleBotAgent { view: true, seed: Some(key ^ 0x726f_6c6c), index: None };
        for _ in 0..self.horizon {
            match p.node() {
                Node::End => return Ok(outcome_value(&p.outcome())),
                Node::Failed(why) => return Err(format!("rollout: {why}")),
                Node::Chance(req) => {
                    let faces = rng.sample(&req);
                    p.answer_chance(faces).map_err(|e| e.to_string())?;
                }
                Node::Decide(choice) => {
                    let choice = choice.clone();
                    let d = bot.decide(&p, &choice)?;
                    p.apply(d).map_err(|e| e.to_string())?;
                    self.answers += 1;
                }
            }
        }
        Ok(if p.is_terminal() { outcome_value(&p.outcome()) } else { vp_value(&p.vp(), self.temp) })
    }
}

impl Evaluator for Rollout {
    fn evaluate(&mut self, pos: &Position, choice: &Choice, candidates: &[usize], key: u64) -> Result<Evaluation, String> {
        let logits = match self.prior {
            Some(p) => p.logits(pos, candidates, key)?,
            None => vec![0.0; candidates.len()],
        };
        let value = self.value(pos, key)?;
        Ok(Evaluation { logits, value: to_relative(&value, usize::from(choice.actor.0) % SEATS) })
    }

    fn name(&self) -> String {
        format!("rollout{}{}", self.horizon, if self.prior.is_some() { "+rule-prior" } else { "" })
    }
}

/// The evaluator signature of [`FnEvaluator`].
pub type EvalFn = dyn FnMut(&Position, &Choice, &[usize], u64) -> Result<Evaluation, String>;

/// The net hook: a closure (the forward pass of `ti4-mcts-net` on the features of `ti4-mcts-features`: encode the actor's `Seen`, take
/// the option logits of the candidates, rotate nothing: the net's value head is already actor-relative).
pub struct FnEvaluator {
    pub name: String,
    pub f: Box<EvalFn>,
}

impl Evaluator for FnEvaluator {
    fn evaluate(&mut self, pos: &Position, choice: &Choice, candidates: &[usize], key: u64) -> Result<Evaluation, String> {
        (self.f)(pos, choice, candidates, key)
    }

    fn name(&self) -> String {
        self.name.clone()
    }
}

/// The net as the evaluator: encode the actor's `Seen` (as the lab's greedy `PolicyAgent` does, every float rounded to the f16 the
/// shards store), one forward pass, the raw option logits of the candidates and the softmax of the win head.
///
/// Seat order: the net's value head is relative to the **seating order** (`encode::relative_seats`: the actor, then clockwise), this
/// crate's [`Evaluation::value`] to the **seat index** (`(actor + k) % 4`). The win probabilities are put back on their absolute seats
/// first and then turned actor-relative with [`to_relative`], so the two orders need not agree (they do in the MCTS setup).
/// How the solo time head enters the leaf value (`docs/MCTS_SOLO.md`): the actor's component becomes `(1 - w) * win + w * time_value`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TimeMix {
    /// Weight of the time value (1: the time term only).
    pub w: f32,
    /// `true`: `E[gamma^T]`; `false`: `1 - E[T] / scale` (clamped to 0..1).
    pub gamma_mode: bool,
    pub gamma: f32,
    pub scale: f32,
    /// Weight of the first-win term `1 - E[T_first] / scale` (the two-seat head `u1`/`u2`; 0: off).
    pub w2: f32,
    /// `twr=r0:r1:W`: the weight of the time term by the round of the decision: 0 up to round `r0`, a linear ramp to `W` at round `r1`, `W` after (`None`: `w` always).
    pub ramp: Option<(f32, f32, f32)>,
}

impl TimeMix {
    /// The weight of the time term at `round`.
    #[must_use]
    pub fn weight_at(&self, round: u32) -> f32 {
        match self.ramp {
            None => self.w,
            Some((r0, r1, w)) => {
                let r = round as f32;
                if r <= r0 {
                    0.0
                } else if r >= r1 || r1 <= r0 {
                    w
                } else {
                    w * (r - r0) / (r1 - r0)
                }
            }
        }
    }
}

/// The leaf's component vector for the own-seat fallback comparison (`fb=`): `[leaf value, -E[T_10], -E[T_9], ..., -E[T_1]]` of the actor of the last
/// evaluated leaf (`seat`), set by [`NetEvaluator`] when the time head and the milestone head exist; taken by the search after each simulation.
pub const LEAF_COMPONENTS: usize = 32;
/// Layout: 0 the leaf value; 1..=10 `-E[T_k]` of the own seat for k = 10..1; 11..=20 the same for the FASTEST rival (`-E[T_k]` of the rival with the smallest `E[T_k]`);
/// 21..=30 relative speed `E_rival_fastest[T_k] - E_own[T_k]` for k = 10..1 (higher is better for us); 31 `E[T_10]` of the fastest rival (slow the leader: higher is better).
/// The rival entries exist with a seat-general head (`Out::time_r`), else they stay 0.

thread_local! {
    /// The seat the search runs for (set by the root of a search with the fallback on): the leaf vector reads THIS seat's time heads at any leaf.
    static OWN_SEAT: std::cell::Cell<Option<u8>> = const { std::cell::Cell::new(None) };
    static LEAF_VEC: std::cell::Cell<Option<(u8, [f32; LEAF_COMPONENTS])>> = const { std::cell::Cell::new(None) };
}

/// Set (or clear) the seat the fallback compares.
pub fn set_own_seat(seat: Option<u8>) {
    OWN_SEAT.with(|o| o.set(seat));
}

/// Take (and clear) the last leaf's component vector.
pub fn take_leaf_vec() -> Option<(u8, [f32; LEAF_COMPONENTS])> {
    LEAF_VEC.with(std::cell::Cell::take)
}

/// Expected time to VP level `k` (1..=9) from the milestone head's hazards and the shared offsets (the phase masks A1/A2 as in [`time_summary`]).
#[must_use]
pub fn level_time(out: &ti4_mcts_net::Out, phase: u8, k: usize) -> f32 {
    level_time_raw(&out.mile, &out.time, phase, k)
}

/// [`level_time`] on raw head outputs (one seat's `MILE_OUT` milestone logits and `TIME_OUT` time numbers).
#[must_use]
pub fn level_time_raw(mile: &[f32], time: &[f32], phase: u8, k: usize) -> f32 {
    let slots = ti4_mcts_net::TIME_SLOTS;
    if mile.len() < ti4_mcts_net::MILE_OUT || time.len() < 2 * slots {
        return 0.0;
    }
    let (mut surv, mut et) = (1.0f32, 0.0f32);
    for s in 0..slots {
        if s < 2 && phase >= 2 {
            continue;
        }
        let h = 1.0 / (1.0 + (-mile[(k - 1) * slots + s]).exp());
        et += surv * h * time[slots + s].max(0.0);
        surv *= 1.0 - h;
    }
    et + surv * 9.0
}

thread_local! {
    static TIME_MIX: std::cell::Cell<Option<TimeMix>> = const { std::cell::Cell::new(None) };
}

/// The time mix the next [`NetEvaluator::new`] of this thread takes (`None`: off).
pub fn set_time_mix(m: Option<TimeMix>) {
    TIME_MIX.with(|t| t.set(m));
}

/// From the time head's numbers and the position's phase (0..3): `(E[gamma^T], E[T])` in rounds. Slots A1/A2 are empty from the status phase on.
#[must_use]
pub fn time_summary(t: &[f32], phase: u8, gamma: f32) -> (f32, f32) {
    let slots = ti4_mcts_net::TIME_SLOTS;
    if t.len() < 2 * slots {
        return (0.0, 0.0);
    }
    let (mut surv, mut eg, mut et) = (1.0f32, 0.0f32, 0.0f32);
    for s in 0..slots {
        if s < 2 && phase >= 2 {
            continue;
        }
        let h = 1.0 / (1.0 + (-t[s]).exp());
        let off = t[slots + s].max(0.0);
        let p = surv * h;
        eg += p * gamma.powf(off);
        et += p * off;
        surv *= 1.0 - h;
    }
    eg += surv * gamma.powf(9.0);
    et += surv * 9.0;
    (eg, et)
}

thread_local! {
    static REACH_LOG: std::cell::RefCell<Option<Option<std::io::BufWriter<std::fs::File>>>> = const { std::cell::RefCell::new(None) };
    static REACH_PARENT: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// The key of the node whose child the next evaluation is for (the redundancy log, `TI4_REACH_LOG`).
pub fn reach_log_parent(key: u64) {
    REACH_PARENT.with(|p| p.set(key));
}

/// A marker line in the redundancy log (a new root / search).
pub fn reach_log_mark(text: &str) {
    REACH_LOG.with(|l| {
        if let Some(Some(w)) = l.borrow_mut().as_mut() {
            use std::io::Write as _;
            let _ = writeln!(w, "{text}");
        }
    });
}

/// The redundancy log of the reach features (docs/MCTS_REACH_CACHE.md): one line per evaluation with the digests of the reach facts and of each seat's reach table.
fn reach_log(seen: &Seen<'_>, choice: &Choice, key: u64) {
    use std::io::Write as _;
    REACH_LOG.with(|l| {
        let mut l = l.borrow_mut();
        if l.is_none() {
            *l = Some(std::env::var("TI4_REACH_LOG").ok().and_then(|p| std::fs::File::create(format!("{p}.{:?}", std::thread::current().id()).replace(['(', ')'], "")).ok()).map(std::io::BufWriter::new));
        }
        let Some(Some(w)) = l.as_mut() else { return };
        let facts = seen.reach_facts();
        let f = encode::Frame::new_v(seen, choice.actor, 5);
        let parts = facts.part_digests();
        let mut tabs = [0u64; SEATS];
        if let Some(v4) = &f.v4 {
            for (r, s) in f.seats.iter().enumerate().take(SEATS) {
                tabs[usize::from(s.0) % SEATS] = v4.table_digest(r);
            }
        }
        let kind = ti4_mcts_features::kind::tree_kind_of(choice).map_or_else(|| "?".to_owned(), |k| format!("{k:?}"));
        let parent = REACH_PARENT.with(|p| p.replace(0));
        let fine: Vec<String> = facts.fine_digests().into_iter().map(|(k, d)| format!("{k}={d:x}")).collect();
        let keys: Vec<String> = f.seats.iter().take(SEATS).map(|s| format!("{}={:x}", s.0, facts.seat_digest(*s))).collect();
        let _ = writeln!(w, "F\t{key:x}\t{} {}", fine.join(" "), keys.join(" "));
        let _ = writeln!(w, "E\t{key:x}\t{parent:x}\t{}\t{kind}\t{:x}\t{:x}\t{:x}\t{:x}\t{:x}\t{:x}\t{:x}\t{:x}\t{:x}", choice.actor.0, parts[0], parts[1], parts[2], parts[3], facts.digest(), tabs[0], tabs[1], tabs[2], tabs[3]);
    });
}

/// On-CPU time of this thread in ns (`/proc/thread-self/schedstat`: a loaded box does not inflate it; the read itself costs a few us, the same for every version measured).
pub fn thread_cpu_ns() -> u64 {
    std::fs::read_to_string("/proc/thread-self/schedstat").ok().and_then(|t| t.split_whitespace().next().and_then(|v| v.parse().ok())).unwrap_or(0)
}

/// One variant of the `TI4_REACH_COST` measurement.
struct CostVariant {
    enc: Encoder,
    buf: Encoded,
    version: u32,
    cache: bool,
    n: u64,
    ns: u64,
}

thread_local! {
    /// `TI4_REACH_COST=3,4,5,4c,5c` (docs/MCTS_REACH_CACHE.md): after every evaluation, each variant (a feature version, `c` = with the reach cache) encodes
    /// the position on a fresh `Seen` and its CPU time is summed, all in the same run so that the box's load cancels; the evaluation itself is not touched.
    static REACH_COST: std::cell::RefCell<Vec<CostVariant>> = std::cell::RefCell::new(
        std::env::var("TI4_REACH_COST").ok().map(|v| v.split(',').filter_map(|t| {
            let cache = t.ends_with('c');
            let version = t.trim_end_matches('c').parse::<u32>().ok()?;
            Some(CostVariant { enc: Encoder::with_version(version), buf: Encoded::default(), version, cache, n: 0, ns: 0 })
        }).collect()).unwrap_or_default());
}

fn reach_cost_measure(pos: &Position, choice: &Choice) {
    use ti4_mcts_features::reach_cache::{self, Mode};
    REACH_COST.with(|c| {
        let mut c = c.borrow_mut();
        if c.is_empty() {
            return;
        }
        for v in c.iter_mut() {
            let Some(seen) = pos.seen() else { return };
            let saved = reach_cache::mode();
            reach_cache::set_mode_keep(Some(if v.cache { if saved == Mode::Off { Mode::On(1 << 16) } else { saved } } else { Mode::Off }));
            let t0 = thread_cpu_ns();
            v.enc.encode_into(&seen, choice, &mut v.buf);
            v.ns += thread_cpu_ns().saturating_sub(t0);
            reach_cache::set_mode_keep(Some(saved));
            v.n += 1;
        }
        if c[0].n % 4000 == 0 {
            let line: Vec<String> = c.iter().map(|v| format!("v{}{} {:.1} us", v.version, if v.cache { "c" } else { "" }, v.ns as f64 / 1e3 / v.n as f64)).collect();
            eprintln!("reach-cost: {} encodes: {} | cache {:?}", c[0].n, line.join(", "), reach_cache::peek_stats());
        }
    });
}

thread_local! {
    static REACH_LOG_ON: bool = std::env::var_os("TI4_REACH_LOG").is_some();
}

pub struct NetEvaluator {
    pub net: Arc<Net>,
    /// The solo time head's mix into the leaf value (off by default).
    pub time: Option<TimeMix>,
    enc: Encoder,
    buf: Encoded,
    scratch: Scratch,
    /// Forward passes made (accounting; a cache hit is not a pass).
    pub passes: u64,
    /// The outputs of the records seen so far, by a 128-bit hash of the encoded record (exact: the forward pass is a pure function of
    /// the record, so a hit returns the very floats a new pass would; `docs/MCTS_SPEED_B.md`). `None`: off (`TI4_NET_CACHE=0`).
    cache: Option<std::collections::HashMap<(u64, u64), ti4_mcts_net::Out>>,
    /// Cache hits (accounting).
    pub hits: u64,
}

impl Drop for NetEvaluator {
    fn drop(&mut self) {
        if self.cache.is_some() && std::env::var_os("TI4_NET_CACHE_STATS").is_some() {
            eprintln!("net cache: {} forward passes, {} hits, {} entries", self.passes, self.hits, self.cache.as_ref().map_or(0, std::collections::HashMap::len));
        }
    }
}

/// Entries kept in a [`NetEvaluator`]'s output cache before it is cleared (a game holds about 6,000 records).
const CACHE_CAP: usize = 16_384;

/// A fast 128-bit hash of the part of `e` the forward pass reads: the filled system and objective slots, every seat, the globals,
/// the ids, the adjacency, the options. (Two multiply-rotate lanes over 64-bit words; not cryptographic, collisions are about 2^-128
/// per pair for non-adversarial data.)
fn record_key(e: &Encoded, fs: usize, fo: usize) -> (u64, u64) {
    struct H(u64, u64);
    impl H {
        #[inline(always)]
        fn word(&mut self, w: u64) {
            self.0 = (self.0.rotate_left(23) ^ w).wrapping_mul(0x9E37_79B9_7F4A_7C15);
            self.1 = (self.1.rotate_left(31) ^ w).wrapping_mul(0xC2B2_AE3D_27D4_EB4F) ^ (self.1 >> 29);
        }
        #[inline(always)]
        fn floats(&mut self, v: &[f32]) {
            self.word(v.len() as u64);
            let mut it = v.chunks_exact(2);
            for p in &mut it {
                self.word(u64::from(p[0].to_bits()) | u64::from(p[1].to_bits()) << 32);
            }
            for x in it.remainder() {
                self.word(u64::from(x.to_bits()));
            }
        }
        #[inline(always)]
        fn ints(&mut self, v: &[i16]) {
            self.word(v.len() as u64);
            let mut it = v.chunks_exact(4);
            for p in &mut it {
                self.word(p.iter().enumerate().fold(0u64, |a, (i, x)| a | u64::from(*x as u16) << (16 * i)));
            }
            for x in it.remainder() {
                self.word(u64::from(*x as u16) + 1);
            }
        }
    }
    let mut h = H(0x243F_6A88_85A3_08D3, 0x1319_8A2E_0370_7344);
    h.ints(&e.sys_id);
    for (slot, id) in e.sys_id.iter().enumerate() {
        if *id >= 0 {
            h.floats(&e.sys[slot * fs..(slot + 1) * fs]);
        }
    }
    h.word(e.adj.len() as u64);
    for c in e.adj.chunks(8) {
        h.word(c.iter().enumerate().fold(0u64, |a, (i, x)| a | u64::from(*x) << (8 * i)));
    }
    h.floats(&e.seat);
    h.ints(&e.seat_fac);
    h.ints(&e.obj_id);
    for (slot, id) in e.obj_id.iter().enumerate() {
        if *id >= 0 {
            h.floats(&e.obj[slot * fo..(slot + 1) * fo]);
        }
    }
    h.floats(&e.glob);
    h.word(e.ask_kind as u16 as u64);
    h.floats(&e.opt);
    h.ints(&e.opt_kind);
    h.ints(&e.opt_ptr);
    h.word(e.mask.len() as u64);
    for c in e.mask.chunks(64) {
        h.word(c.iter().enumerate().fold(0u64, |a, (i, m)| a | u64::from(*m) << i));
    }
    (h.0, h.1)
}

impl NetEvaluator {
    #[must_use]
    pub fn new(net: Arc<Net>) -> Self {
        let enc = Encoder::with_version(net.dims.feature_version).with_kinds(net.dims.kinds);
        Self { net, time: TIME_MIX.with(std::cell::Cell::get), enc, buf: Encoded::default(), scratch: Scratch::default(), passes: 0, cache: (std::env::var_os("TI4_NET_CACHE").is_none_or(|v| v != "0")).then(Default::default), hits: 0 }
    }

    /// Load a `.t4w` file and check that it fits this build's features.
    ///
    /// # Errors
    /// Weights that do not load, or feature widths that are not this build's.
    pub fn load(path: &Path) -> Result<Net, String> {
        let net = Net::load(path)?;
        if !Layout::with_kinds(net.dims.feature_version, net.dims.kinds).is_some_and(|l| net.fits(l.fs, l.fp, l.fo, l.fg, l.fa, MAX_SYS, MAX_OBJ, SEATS)) {
            return Err(format!("{}: the net's feature widths {:?} are not this build's", path.display(), net.dims));
        }
        Ok(net)
    }

    /// [`Self::load`] for weights held in memory (the server's embedded net).
    ///
    /// # Errors
    /// Weights that do not parse, or feature widths that are not this build's.
    pub fn from_bytes(raw: &[u8]) -> Result<Net, String> {
        let net = Net::from_bytes(raw)?;
        if !Layout::with_kinds(net.dims.feature_version, net.dims.kinds).is_some_and(|l| net.fits(l.fs, l.fp, l.fo, l.fg, l.fa, MAX_SYS, MAX_OBJ, SEATS)) {
            return Err(format!("the net's feature widths {:?} are not this build's", net.dims));
        }
        Ok(net)
    }
}

impl NetEvaluator {
    /// The win probability and the expected final VP of `seat` at the position's pending question (value head only: the afterstate
    /// chooser of `docs/MCTS_BUDGET_BUILD.md`).
    ///
    /// # Errors
    /// No pending question, or `seat` not in the actor's relative order.
    pub fn seat_value(&mut self, pos: &Position, seat: u8) -> Result<(f32, f32), String> {
        let seen = pos.seen().ok_or("net: the position asks no question")?;
        let actor = match pos.node() {
            ti4_engine_search::Node::Decide(c) => c.actor,
            _ => return Err("net: no decision".into()),
        };
        let choice = match pos.node() {
            ti4_engine_search::Node::Decide(c) => c.clone(),
            _ => return Err("net: no decision".into()),
        };
        self.enc.encode_into(&seen, &choice, &mut self.buf);
        ti4_mcts_net::round_inputs(&mut self.buf);
        let out = self.net.forward_value(&self.buf, &mut self.scratch);
        self.passes += 1;
        let win = out.win_probs();
        let _ = actor;
        for (k, s) in encode::relative_seats(&seen, choice.actor).iter().enumerate() {
            if s.0 == seat {
                return Ok((win.get(k).copied().unwrap_or(0.0), out.vp.get(k).copied().unwrap_or(0.0) * 10.0));
            }
        }
        Err("net: seat not found".into())
    }
}

impl Evaluator for NetEvaluator {
    fn evaluate_fused(&mut self, pos: &Position, choice: &Choice, fused: &crate::fuse::Fused, key: u64) -> Result<Evaluation, String> {
        if !self.fused_layout() {
            // A net without the pair columns: the default (first options' logits shared by their pairs).
            let e = self.evaluate(pos, choice, &fused.firsts, key)?;
            let count = |fi: usize| fused.pairs.iter().filter(|p| p.0 == fi).count().max(1) as f32;
            let logits = fused.pairs.iter().map(|&(fi, _)| e.logits.get(fi).copied().unwrap_or(0.0) - count(fi).ln()).collect();
            return Ok(Evaluation { logits, value: e.value });
        }
        let mut buf = std::mem::take(&mut self.buf);
        crate::fuse::encode_fused(&mut self.enc, pos, choice, fused, &mut buf)?;
        self.buf = buf;
        let cands: Vec<usize> = (0..fused.pairs.len()).collect();
        self.evaluate_buf(pos, choice, &cands, key)
    }

    fn evaluate(&mut self, pos: &Position, choice: &Choice, candidates: &[usize], _key: u64) -> Result<Evaluation, String> {
        let seen = pos.seen().ok_or("net: the position asks no question")?;
        let look = if self.fused_layout() { crate::fuse::lookahead(pos, choice) } else { None };
        self.enc.encode_into_look(&seen, choice, &mut self.buf, look.as_deref());
        if REACH_LOG_ON.with(|o| *o) {
            reach_log(&seen, choice, _key);
        }
        reach_cost_measure(pos, choice);
        drop(seen);
        self.evaluate_buf(pos, choice, candidates, _key)
    }

    fn name(&self) -> String {
        "net".to_owned()
    }
}

impl NetEvaluator {
    /// Whether the net has the fused layout (look-ahead and pair columns, docs/MCTS_NEWKINDS.md).
    #[must_use]
    pub fn fused_layout(&self) -> bool {
        self.net.dims.kinds > ti4_mcts_features::kind::KINDS_18
    }

    /// The forward pass of the encoding in `self.buf` and the evaluation of its rows `candidates`.
    fn evaluate_buf(&mut self, pos: &Position, choice: &Choice, candidates: &[usize], _key: u64) -> Result<Evaluation, String> {
        let seen = pos.seen().ok_or("net: the position asks no question")?;
        ti4_mcts_net::round_inputs(&mut self.buf);
        crate::speed::note_eval(&self.buf, _key);
        let out = match self.cache.as_mut() {
            None => {
                self.passes += 1;
                self.net.forward(&self.buf, &mut self.scratch)
            }
            Some(cache) => {
                let key = record_key(&self.buf, self.net.dims.fs, self.net.dims.fo);
                if let Some(o) = cache.get(&key) {
                    self.hits += 1;
                    o.clone()
                } else {
                    self.passes += 1;
                    let o = self.net.forward(&self.buf, &mut self.scratch);
                    if cache.len() >= CACHE_CAP {
                        cache.clear();
                    }
                    cache.insert(key, o.clone());
                    o
                }
            }
        };
        let logits = candidates.iter().map(|&c| out.logits.get(c).copied().ok_or_else(|| format!("net: no logit for option {c}"))).collect::<Result<Vec<_>, _>>()?;
        let win = out.win_probs();
        let mut abs = [0.0; SEATS];
        for (k, seat) in encode::relative_seats(&seen, choice.actor).iter().enumerate() {
            if let (Some(slot), Some(p)) = (abs.get_mut(usize::from(seat.0) % SEATS), win.get(k)) {
                *slot = *p;
            }
        }
        let mut value = to_relative(&abs, usize::from(choice.actor.0) % SEATS);
        if let (Some(m), false) = (self.time, out.time.is_empty()) {
            let (eg, et) = time_summary(&out.time, pos.phase_ix(), m.gamma);
            let tv = if m.gamma_mode { eg } else { (1.0 - et / m.scale).clamp(0.0, 1.0) };
            let tv2 = if m.w2 > 0.0 && !out.time2.is_empty() { (1.0 - time_summary(&out.time2, pos.phase_ix(), m.gamma).1 / m.scale).clamp(0.0, 1.0) } else { 0.0 };
            let tw = m.weight_at(pos.round());
            let v0 = ((1.0 - tw - m.w2) * value[0] + tw * tv + m.w2 * tv2).clamp(0.0, 1.0);
            let rest: f32 = value[1..].iter().sum();
            for v in &mut value[1..] {
                *v = if rest > 0.0 { (1.0 - v0) * *v / rest } else { (1.0 - v0) / 3.0 };
            }
            value[0] = v0;
            if !out.mile.is_empty() {
                let ph = pos.phase_ix();
                let (tn, mn) = (ti4_mcts_net::TIME_OUT, ti4_mcts_net::MILE_OUT);
                let all = out.time_r.len() >= 3 * tn && out.mile_r.len() >= 3 * mn;
                // E[T_k] of relative seat `r` (0: the actor; the others need the seat-general head).
                let reading = |r: usize, k: usize| -> f32 {
                    if r == 0 {
                        if k == 10 { time_summary(&out.time, ph, m.gamma).1 } else { level_time(&out, ph, k) }
                    } else {
                        let (t, mi) = (&out.time_r[(r - 1) * tn..r * tn], &out.mile_r[(r - 1) * mn..r * mn]);
                        if k == 10 { time_summary(t, ph, m.gamma).1 } else { level_time_raw(mi, t, ph, k) }
                    }
                };
                let actor = usize::from(choice.actor.0) % SEATS;
                let own_abs = OWN_SEAT.with(std::cell::Cell::get).map_or(actor, usize::from);
                let own_rel = (own_abs + SEATS - actor) % SEATS;
                if own_rel == 0 || all {
                    let mut c = [0.0f32; LEAF_COMPONENTS];
                    c[0] = if own_rel == 0 { v0 } else { value[own_rel] };
                    let own: Vec<f32> = (1..=10).map(|k| reading(own_rel, k)).collect();
                    for k in 1..=10 {
                        c[1 + (10 - k)] = -own[k - 1];
                    }
                    if all {
                        for k in 1..=10 {
                            let fastest = (0..SEATS).filter(|r| *r != own_rel).map(|r| reading(r, k)).fold(f32::MAX, f32::min);
                            c[11 + (10 - k)] = -fastest;
                            c[21 + (10 - k)] = fastest - own[k - 1];
                            if k == 10 {
                                c[31] = fastest;
                            }
                        }
                    }
                    LEAF_VEC.with(|l| l.set(Some((u8::try_from(own_abs).unwrap_or(0), c))));
                }
            }
        }
        Ok(Evaluation { logits, value })
    }
}

/// The net's value with another prior (the ablation of lane selfplay-3: does the net's policy add anything over the rule bot's pick?):
/// the rule bot's pick as [`RuleBotPrior`] gives it (`rule`), or flat priors (`None`). The net's forward pass still runs (its value).
pub struct NetValuePrior {
    pub net: NetEvaluator,
    pub rule: Option<RuleBotPrior>,
}

impl Evaluator for NetValuePrior {
    fn evaluate(&mut self, pos: &Position, choice: &Choice, candidates: &[usize], key: u64) -> Result<Evaluation, String> {
        let mut e = self.net.evaluate(pos, choice, candidates, key)?;
        e.logits = match &self.rule {
            Some(r) => r.logits(pos, candidates, key)?,
            None => vec![0.0; candidates.len()],
        };
        Ok(e)
    }

    fn name(&self) -> String {
        if self.rule.is_some() { "rule-prior+net-value".to_owned() } else { "flat-prior+net-value".to_owned() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gumbel::softmax;

    #[test]
    fn one_hot_logits_put_the_weight_on_the_pick() {
        let p = softmax(&one_hot_logits(5, Some(2), 0.6));
        assert!((p[2] - 0.6).abs() < 1e-5, "{p:?}");
        assert!((p[0] - 0.1).abs() < 1e-5);
        assert_eq!(one_hot_logits(3, None, 0.6), vec![0.0; 3]);
        assert_eq!(one_hot_logits(1, Some(0), 0.6), vec![0.0]);
    }
}

/// The net ensemble (seat key `ens=PATH+PATH+..`, docs/MCTS_GENERATION_TEACHER_KNOBS.md): the seat's net and the listed nets evaluated
/// at every node; the prior is the mean of their probabilities (`ln` of the mean softmax over the candidates: a probability average,
/// not a logit average), the value the mean of their win probabilities. Every member has the seat net's input layout ([`Ensemble::new`]
/// refuses others).
pub struct Ensemble {
    pub members: Vec<NetEvaluator>,
}

impl Ensemble {
    /// # Errors
    /// No member, or a member whose input dimensions (feature version, kinds, widths) are not the first's.
    pub fn new(nets: Vec<Arc<Net>>) -> Result<Self, String> {
        let first = nets.first().ok_or("ens: no net")?.dims;
        for (i, n) in nets.iter().enumerate() {
            if n.dims != first {
                return Err(format!("ens: net {i} has the input dimensions {:?}, the seat's net {first:?}: an ensemble needs one layout", n.dims));
            }
        }
        Ok(Self { members: nets.into_iter().map(NetEvaluator::new).collect() })
    }

    /// The mean probabilities (as logits) and the mean value of the members' evaluations.
    ///
    /// # Errors
    /// Members with different numbers of logits.
    pub fn combine(es: &[Evaluation]) -> Result<Evaluation, String> {
        let n = es.len() as f32;
        let k = es.first().map_or(0, |e| e.logits.len());
        if es.iter().any(|e| e.logits.len() != k) {
            return Err("ens: the members gave different numbers of logits".to_owned());
        }
        let mut p = vec![0.0f32; k];
        let mut value = [0.0f32; SEATS];
        for e in es {
            for (a, q) in crate::gumbel::softmax(&e.logits).iter().enumerate() {
                p[a] += q / n;
            }
            for (s, v) in value.iter_mut().enumerate() {
                *v += e.value[s] / n;
            }
        }
        Ok(Evaluation { logits: p.iter().map(|x| x.max(1e-30).ln()).collect(), value })
    }
}

impl Evaluator for Ensemble {
    fn evaluate(&mut self, pos: &Position, choice: &Choice, candidates: &[usize], key: u64) -> Result<Evaluation, String> {
        let es = self.members.iter_mut().map(|m| m.evaluate(pos, choice, candidates, key)).collect::<Result<Vec<_>, _>>()?;
        Self::combine(&es)
    }

    fn evaluate_fused(&mut self, pos: &Position, choice: &Choice, fused: &crate::fuse::Fused, key: u64) -> Result<Evaluation, String> {
        let es = self.members.iter_mut().map(|m| m.evaluate_fused(pos, choice, fused, key)).collect::<Result<Vec<_>, _>>()?;
        Self::combine(&es)
    }

    fn name(&self) -> String {
        format!("ensemble of {}", self.members.len())
    }
}

#[cfg(test)]
mod ensemble_tests {
    use super::*;

    #[test]
    fn the_ensemble_averages_probabilities_and_values() {
        let a = Evaluation { logits: vec![0.0, 0.0], value: [0.4, 0.2, 0.2, 0.2] };
        let b = Evaluation { logits: vec![3.0f32.ln(), 0.0], value: [0.2, 0.4, 0.2, 0.2] };
        let e = Ensemble::combine(&[a, b]).unwrap();
        let p = crate::gumbel::softmax(&e.logits);
        // (0.5 + 0.75) / 2, (0.5 + 0.25) / 2
        assert!((p[0] - 0.625).abs() < 1e-6 && (p[1] - 0.375).abs() < 1e-6, "{p:?}");
        assert!((e.value[0] - 0.3).abs() < 1e-6 && (e.value[1] - 0.3).abs() < 1e-6);
        assert!(Ensemble::combine(&[Evaluation { logits: vec![0.0], value: UNIFORM }, Evaluation { logits: vec![0.0, 1.0], value: UNIFORM }]).is_err());
    }
}
