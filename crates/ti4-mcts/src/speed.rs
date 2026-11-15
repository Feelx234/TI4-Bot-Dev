//! Lane speed-c (`docs/MCTS_SPEED_C.md`): where the simulations go, and the per-kind budget schedule.
//!
//! * Instrumentation (env `TI4_MCTS_SPEED=1`; off: nothing is counted, play unchanged either way): per searched decision of an MCTS seat its
//!   tree kind, budget, simulations, whether the choice is the net's top-prior option, the reuse (cursor kept, the visits it brought), the
//!   evaluator calls and times; per round the simulations. [`SpeedDiag::json`] is the seat's `speed` field of `mcts_tables`.
//! * Shadow searches (env `TI4_MCTS_SHADOW=16/4,64/16,256/64[,1024/256]`, needs `TI4_MCTS_SPEED`): before every own search, fresh-tree searches
//!   of the same determinised root with each listed budget (same full/fast draw, same Gumbel stream); their choices are only recorded (the
//!   real search and the game are unchanged: [`crate::agent`] restores nothing because the shadows touch no state of the agent).
//!   `TI4_MCTS_SHADOW_EVERY=N`: only every N-th search (subsample for the costly budgets).
//! * Repeated evaluations (with `TI4_MCTS_SPEED`): a 64-bit hash of the net's encoded input per evaluation, counted against the hashes of
//!   the same search and of the whole game (the potential of an exact evaluation cache).

use std::cell::RefCell;
use std::collections::HashSet;

use ti4_mcts_features::kind::TreeKind;

/// Per tree kind and full/fast.
#[derive(Debug, Clone, Copy, Default)]
pub struct KindStat {
    pub searches: u64,
    /// Simulations attempted (the budget used) and backed up.
    pub attempted: u64,
    pub sims: u64,
    /// The chosen option is the root prior's argmax; the simulations spent on those searches.
    pub agree: u64,
    pub agree_sims: u64,
    /// Top prior >= 0.95 (searches, of them agreeing, their simulations).
    pub sharp: u64,
    pub sharp_agree: u64,
    pub sharp_sims: u64,
    /// Searches on a reused subtree, and the root visits it brought (simulations inherited).
    pub reused: u64,
    pub reused_n: u64,
    pub evals: u64,
    pub cands: u64,
    pub wall_ns: u64,
    pub eval_ns: u64,
    pub engine_ns: u64,
    /// Summed visit share of the chosen candidate (per mille) and Q gap chosen - best other visited (milli).
    pub share_pm: u64,
    pub qgap_m: i64,
    pub qgap_n: u64,
}

/// A search's root as recorded: the chosen slot, Q (milli, the actor's; `i32::MIN` unvisited) and visits per candidate slot.
#[derive(Debug, Clone)]
pub struct RootLine {
    pub chosen: usize,
    pub q: Vec<i32>,
    pub n: Vec<u32>,
}

impl RootLine {
    #[must_use]
    pub fn of(r: &crate::search::SearchResult) -> Self {
        Self { chosen: r.chosen, q: r.q.iter().map(|q| if q.is_nan() { i32::MIN } else { (q * 1000.0).round() as i32 }).collect(), n: r.visits.clone() }
    }

    fn json(&self) -> serde_json::Value {
        serde_json::json!([self.chosen, self.q.iter().map(|q| if *q == i32::MIN { serde_json::Value::Null } else { serde_json::json!(q) }).collect::<Vec<_>>(), self.n])
    }
}

/// One shadow comparison: the decision's kind, phase (round, the highest VP of any seat), the prior (top slot, its mass), the real search
/// (with reuse) and the fresh-tree shadow searches of each budget.
#[derive(Debug, Clone)]
pub struct ShadowRow {
    pub kind: u8,
    pub full: bool,
    pub round: u32,
    pub max_vp: i16,
    pub top_prior: usize,
    pub prior_max_pm: u16,
    pub reused: bool,
    pub real: RootLine,
    pub shadow: Vec<RootLine>,
}

#[derive(Debug, Clone, Default)]
pub struct SpeedDiag {
    pub kinds: [[KindStat; 2]; TreeKind::ALL.len()],
    /// Per round (index min(round,15)): searches, attempted simulations.
    pub rounds: [[u64; 2]; 16],
    pub shadow: Vec<ShadowRow>,
    /// Searches seen (the shadow subsample counter).
    pub seen: u64,
    /// Evaluations, of them a repeat inside the same search, of the game (any earlier search of this seat's thread).
    pub evals: u64,
    pub rep_search: u64,
    pub rep_game: u64,
}

thread_local! {
    static ON: bool = std::env::var("TI4_MCTS_SPEED").is_ok_and(|v| v == "1");
    static SHADOW: Vec<(usize, usize)> = std::env::var("TI4_MCTS_SHADOW").ok().map(|v| v.split(',').filter_map(|p| {
        let (a, b) = p.split_once('/')?;
        Some((a.parse().ok()?, b.parse().ok()?))
    }).collect()).unwrap_or_default();
    static EVERY: u64 = std::env::var("TI4_MCTS_SHADOW_EVERY").ok().and_then(|v| v.parse().ok()).unwrap_or(1).max(1);
    static HASHES: RefCell<(HashSet<u64>, HashSet<u64>, u64, u64, u64)> = RefCell::new((HashSet::new(), HashSet::new(), 0, 0, 0));
    /// Per search: input hash -> the node key of its first evaluation; repeats with the same key (the same node evaluated again) and
    /// with another key (another node with the same input).
    static KEYS: RefCell<(std::collections::HashMap<u64, u64>, u64, u64)> = RefCell::new((std::collections::HashMap::new(), 0, 0));
}

#[must_use]
pub fn on() -> bool {
    ON.with(|o| *o)
}

/// The shadow budgets (`FULL/FAST` pairs), empty when off.
#[must_use]
pub fn shadow_budgets() -> Vec<(usize, usize)> {
    if on() { SHADOW.with(Clone::clone) } else { Vec::new() }
}

#[must_use]
pub fn shadow_every() -> u64 {
    EVERY.with(|e| *e)
}

/// A new search begins (the per-search hash set is cleared).
pub fn begin_search() {
    if on() {
        HASHES.with(|h| h.borrow_mut().0.clear());
        KEYS.with(|k| k.borrow_mut().0.clear());
    }
}

/// A new game begins on this thread.
pub fn begin_game() {
    HASHES.with(|h| *h.borrow_mut() = (HashSet::new(), HashSet::new(), 0, 0, 0));
    KEYS.with(|k| *k.borrow_mut() = (std::collections::HashMap::new(), 0, 0));
}

thread_local! {
    static PAUSED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Pause the hash counting (the shadow searches must not count).
pub fn pause(on: bool) {
    PAUSED.with(|p| p.set(on));
}

/// Note one evaluation's encoded input.
pub fn note_eval(e: &ti4_mcts_features::encode::Encoded, key: u64) {
    if !on() || PAUSED.with(std::cell::Cell::get) {
        return;
    }
    let h = hash_encoded(e);
    KEYS.with(|k| {
        let mut k = k.borrow_mut();
        match k.0.get(&h).copied() {
            Some(first) if first == key => k.1 += 1,
            Some(_) => k.2 += 1,
            None => {
                k.0.insert(h, key);
            }
        }
    });
    HASHES.with(|c| {
        let mut c = c.borrow_mut();
        c.2 += 1;
        if !c.0.insert(h) {
            c.3 += 1;
        }
        if !c.1.insert(h) {
            c.4 += 1;
        }
    });
}

/// (evaluations, repeats within a search, repeats within the game, within-search repeats of the same node key, of another key) since [`begin_game`].
#[must_use]
pub fn eval_counts() -> (u64, u64, u64, u64, u64) {
    let (a, b) = KEYS.with(|k| {
        let k = k.borrow();
        (k.1, k.2)
    });
    HASHES.with(|c| {
        let c = c.borrow();
        (c.2, c.3, c.4, a, b)
    })
}

/// FNV-1a-like 64-bit hash of every input array of the net.
#[must_use]
pub fn hash_encoded(e: &ti4_mcts_features::encode::Encoded) -> u64 {
    hash_encoded_seeded(e, 0xcbf2_9ce4_8422_2325)
}

/// [`hash_encoded`] from another start value (two of them make the 128-bit key of [`EvalCache`]).
#[must_use]
pub fn hash_encoded_seeded(e: &ti4_mcts_features::encode::Encoded, seed: u64) -> u64 {
    let mut h: u64 = seed;
    let mut mix = |x: u64| {
        h ^= x;
        h = h.wrapping_mul(0x0100_0000_01b3);
        h ^= h >> 29;
    };
    for v in e.sys.iter().chain(&e.seat).chain(&e.obj).chain(&e.glob).chain(&e.opt) {
        mix(u64::from(v.to_bits()));
    }
    for v in e.sys_id.iter().chain(&e.seat_fac).chain(&e.obj_id).chain(&e.opt_kind).chain(&e.opt_ptr) {
        mix(u64::from(*v as u16));
    }
    for v in &e.adj {
        mix(u64::from(*v));
    }
    for v in &e.mask {
        mix(u64::from(*v));
    }
    mix(u64::from(e.ask_kind as u16));
    mix(e.sys.len() as u64 ^ ((e.opt.len() as u64) << 32));
    h
}

impl SpeedDiag {
    /// Record one real search.
    #[allow(clippy::too_many_arguments)]
    pub fn note(&mut self, kind: TreeKind, full: bool, round: u32, r: &crate::search::SearchResult, reused_n: Option<u32>) {
        let s = &mut self.kinds[kind.index()][usize::from(full)];
        s.searches += 1;
        s.attempted += r.attempted as u64;
        s.sims += r.sims as u64;
        let top = argmax(&r.prior);
        let agree = top == r.chosen;
        s.agree += u64::from(agree);
        if agree {
            s.agree_sims += r.attempted as u64;
        }
        let pmax = r.prior.get(top).copied().unwrap_or(0.0);
        if pmax >= 0.95 {
            s.sharp += 1;
            s.sharp_agree += u64::from(agree);
            s.sharp_sims += r.attempted as u64;
        }
        if let Some(n) = reused_n {
            s.reused += 1;
            s.reused_n += u64::from(n);
        }
        s.evals += r.stats.evals;
        s.cands += r.cands.len() as u64;
        s.wall_ns += r.stats.wall_ns;
        s.eval_ns += r.stats.eval_ns;
        s.engine_ns += r.stats.engine_ns;
        let (share, gap) = share_gap(r, r.chosen);
        s.share_pm += u64::from(share);
        if let Some(g) = gap {
            s.qgap_m += i64::from(g);
            s.qgap_n += 1;
        }
        let ri = (round as usize).min(15);
        self.rounds[ri][0] += 1;
        self.rounds[ri][1] += r.attempted as u64;
    }

    #[must_use]
    pub fn json(&self) -> serde_json::Value {
        let mut kinds = serde_json::Map::new();
        for k in TreeKind::ALL {
            for full in [false, true] {
                let s = &self.kinds[k.index()][usize::from(full)];
                if s.searches == 0 {
                    continue;
                }
                kinds.insert(format!("{}{}", k.name(), if full { ":full" } else { ":fast" }), serde_json::json!([s.searches, s.attempted, s.sims, s.agree, s.agree_sims, s.sharp, s.sharp_agree, s.sharp_sims, s.reused, s.reused_n, s.evals, s.cands, s.wall_ns, s.eval_ns, s.engine_ns, s.share_pm, s.qgap_m, s.qgap_n]));
            }
        }
        let shadow: Vec<_> = self.shadow.iter().map(|r| serde_json::json!([r.kind, u8::from(r.full), r.round, r.max_vp, r.top_prior, r.prior_max_pm, u8::from(r.reused), r.real.json(), r.shadow.iter().map(RootLine::json).collect::<Vec<_>>()])).collect();
        serde_json::json!({"kinds": kinds, "rounds": self.rounds, "shadow": shadow, "evals": [self.evals, self.rep_search, self.rep_game]})
    }
}

/// The chosen candidate's visit share (per mille) and its Q minus the best other visited candidate's Q (milli; `None`: no other visited).
#[must_use]
pub fn share_gap(r: &crate::search::SearchResult, chosen: usize) -> (u16, Option<i32>) {
    let total: u32 = r.visits.iter().sum();
    let share = if total == 0 { 0 } else { u16::try_from(u64::from(r.visits[chosen]) * 1000 / u64::from(total)).unwrap_or(1000) };
    let qc = r.q.get(chosen).copied().unwrap_or(f32::NAN);
    let other = r.q.iter().enumerate().filter(|(i, q)| *i != chosen && !q.is_nan()).map(|(_, q)| *q).fold(f32::NAN, f32::max);
    let gap = (!qc.is_nan() && !other.is_nan()).then(|| ((qc - other) * 1000.0).round() as i32);
    (share, gap)
}

#[must_use]
pub fn argmax(x: &[f32]) -> usize {
    (0..x.len()).max_by(|a, b| x[*a].total_cmp(&x[*b]).then(b.cmp(a))).unwrap_or(0)
}

/// An exact cache of the net's outputs keyed by a 128-bit hash of its whole encoded input (env `TI4_MCTS_EVAL_CACHE=1`, default off):
/// the forward pass is a pure function of the input, so a hit returns the very same numbers. Bounded: cleared at `CAP` entries.
#[derive(Default)]
pub struct EvalCache {
    map: std::collections::HashMap<(u64, u64), ti4_mcts_net::Out>,
    pub hits: u64,
    pub misses: u64,
}

impl EvalCache {
    const CAP: usize = 4096;

    #[must_use]
    pub fn enabled() -> bool {
        std::env::var("TI4_MCTS_EVAL_CACHE").is_ok_and(|v| v == "1")
    }

    #[must_use]
    pub fn key(e: &ti4_mcts_features::encode::Encoded) -> (u64, u64) {
        (hash_encoded(e), hash_encoded_seeded(e, 0x84ca_a73b_6c3f_1d55))
    }

    #[must_use]
    pub fn get(&mut self, k: (u64, u64)) -> Option<ti4_mcts_net::Out> {
        let r = self.map.get(&k).cloned();
        if r.is_some() { self.hits += 1 } else { self.misses += 1 }
        r
    }

    pub fn put(&mut self, k: (u64, u64), out: &ti4_mcts_net::Out) {
        if self.map.len() >= Self::CAP {
            self.map.clear();
        }
        self.map.insert(k, out.clone());
    }
}

impl Drop for EvalCache {
    fn drop(&mut self) {
        if on() {
            eprintln!("eval-cache: {} hits, {} misses", self.hits, self.misses);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::search::{Config, KindRule};

    #[test]
    fn the_schedule_rules_parse_and_match_by_kind_round_and_endgame() {
        let r = KindRule::parse("menu+activate@256/64@r1-3").unwrap();
        assert!(r.matches(TreeKind::Menu, 2, false) && r.matches(TreeKind::Activate, 3, true));
        assert!(!r.matches(TreeKind::Menu, 4, false) && !r.matches(TreeKind::Draft, 1, false));
        let e = KindRule::parse("all@16/4@r4+@noend").unwrap();
        assert!(e.matches(TreeKind::Score, 9, false) && !e.matches(TreeKind::Score, 9, true) && !e.matches(TreeKind::Score, 3, false));
        assert!(KindRule::parse("nosuch@1/1").is_err() && KindRule::parse("menu").is_err());
        let cfg = Config { sims_full: 64, sims_fast: 16, kind_sims: vec![r, e], ..Config::default() };
        assert_eq!(cfg.budget_at(TreeKind::Menu, true, 1, false), 256);
        assert_eq!(cfg.budget_at(TreeKind::Activate, false, 2, false), 64);
        assert_eq!(cfg.budget_at(TreeKind::Move, true, 5, false), 8);
        assert_eq!(cfg.budget_at(TreeKind::Move, true, 5, true), 32);
        // No rule: the plain budget.
        let plain = Config { sims_full: 64, sims_fast: 16, ..Config::default() };
        for k in TreeKind::ALL.into_iter().filter(|k| !k.is_new()) {
            for full in [false, true] {
                assert_eq!(plain.budget_at(k, full, 3, false), plain.budget(k, full));
            }
        }
    }

    #[test]
    fn the_new_kinds_have_their_own_default_budgets() {
        // docs/MCTS_NEWKINDS.md: target at most 16/4, Jol-Nar hero 256/64, Sucaban at least 64/16, Diplomacy and retreat the plain budget.
        let at = |sims: (usize, usize), rules: &[&str], k: TreeKind| {
            let cfg = Config { sims_full: sims.0, sims_fast: sims.1, kind_sims: rules.iter().map(|r| KindRule::parse(r).unwrap()).collect(), ..Config::default() };
            (cfg.budget_at(k, true, 3, false), cfg.budget_at(k, false, 3, false))
        };
        assert_eq!(at((64, 16), &[], TreeKind::Target), (16, 4));
        assert_eq!(at((8, 2), &[], TreeKind::Target), (8, 2));
        assert_eq!(at((16, 4), &[], TreeKind::JolnarHero), (256, 64));
        assert_eq!(at((16, 4), &[], TreeKind::JolnarAgent), (64, 16));
        assert_eq!(at((256, 64), &[], TreeKind::JolnarAgent), (256, 64));
        assert_eq!(at((256, 64), &[], TreeKind::Diplomacy), (256, 64));
        assert_eq!(at((64, 16), &[], TreeKind::Retreat), (64, 16));
        assert_eq!(at((64, 16), &[], TreeKind::RetreatAnnounce), (64, 16));
        assert_eq!(at((256, 64), &[], TreeKind::Window), (16, 4));
        assert_eq!(at((256, 64), &[], TreeKind::LegendaryUse), (16, 4));
        // `all` leaves the new kinds at their defaults; a rule naming one wins.
        assert_eq!(at((64, 16), &["all@32/8"], TreeKind::JolnarHero), (256, 64));
        assert_eq!(at((64, 16), &["all@32/8"], TreeKind::Menu), (32, 8));
        assert_eq!(at((64, 16), &["target+jolnar_hero@64/16"], TreeKind::JolnarHero), (64, 16));
        assert_eq!(at((64, 16), &["target+jolnar_hero@64/16"], TreeKind::Target), (64, 16));
    }

    #[test]
    fn the_encoded_hash_sees_every_array() {
        let mut e = ti4_mcts_features::encode::Encoded::default();
        e.sys = vec![0.0; 4];
        e.mask = vec![true, false];
        let h = hash_encoded(&e);
        e.mask[1] = true;
        assert_ne!(h, hash_encoded(&e));
        e.sys[3] = 1.0;
        assert_ne!(EvalCache::key(&e).0, h);
    }
}
