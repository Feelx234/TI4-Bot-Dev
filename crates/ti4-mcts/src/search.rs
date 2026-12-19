//! The search: Gumbel AlphaZero at the root (Gumbel-top-k without replacement, sequential halving, the completed-Q improved policy),
//! Gumbel or PUCT selection below it, hit-class chance nodes, max^n backups (`docs/MCTS_BOT_PLAN.md` 1.2, 1.3, 2.3, 2.6).
//!
//! A simulation descends from the root (its action fixed by the halving schedule), selects below it, and at an empty slot **expands**:
//! the parent's position forked, the edge answered (a pick, or a class's representative faces), then played on with
//! `advance_to_tree_decision` (the rule bot with its view answering the small asks, seeded by the child's key; the chance requests that
//! are no node answered from a `SearchRng` keyed alike; a tree question left with one candidate after the filter answered at once) to
//! the next tree question, hit-node request or the end. A new decision node is evaluated (priors + value) and the value backed up; a new
//! chance node is passed through in the same simulation; a terminal backs up the exact outcome.
//!
//! Deterministic: every random draw comes from streams seeded by the configuration's seed, the root's decision count and the node keys;
//! the game's streams are never read (every position is a `fork_search` copy). A wall-clock limit (`max_time`) breaks this on purpose.

use std::time::{Duration, Instant};

use ti4_engine_core::choice::Pick;
use ti4_engine_search::advance::{Halt, Rules, Walked};
use ti4_engine_search::agent::{RuleBotAgent, SeatAgent};
use ti4_engine_search::chance::{SearchRng, hit_outcomes, hits};
use ti4_engine_search::{Position, SearchError};
use ti4_mcts_features::kind::{TreeKind, tree_kind_of};

use crate::canon::{MoveKey, after_pick, candidates};
use crate::eval::Evaluator;
use crate::gumbel::{completed_q, completed_q_floor, gumbel, halving_plan, improved_policy, softmax};
use crate::tree::{Body, Ch, Dec, Node, NodeId, Tree, child_key};
use crate::value::{SEATS, Value, outcome_value, to_absolute};

/// Selection below the root.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum NonRoot {
    /// Gumbel MuZero's deterministic rule: `argmax improved(a) - n(a) / (1 + sum n)`.
    Gumbel,
    /// AlphaZero's PUCT: `argmax Q(a) + c * prior(a) * sqrt(1 + sum n) / (1 + n(a))` (unvisited Q: `v_mix`).
    Puct { c: f32 },
}

/// The search's knobs.
#[derive(Debug, Clone)]
pub struct Config {
    /// The search seed (the search's own streams; never the game's).
    pub seed: u64,
    /// Simulations of a full search (a recorded decision) and of a fast one (playout-cap randomisation, plan 2.6).
    pub sims_full: usize,
    pub sims_fast: usize,
    /// The fraction of decisions searched with `sims_full`.
    pub full_fraction: f64,
    /// `Move` and `Closing` decisions get half the simulations (user decision 2026-11-06).
    pub half_kinds: bool,
    /// Root candidates considered (Gumbel's `m`).
    pub max_considered: usize,
    /// `sigma`'s constants.
    pub c_visit: f32,
    pub c_scale: f32,
    /// Rescale the completed Q-values to `[0, 1]` per node (mctx's default).
    pub rescale_q: bool,
    /// The Gumbel noise's scale at the root (0: none, the argmax of the logits and Q).
    pub gumbel_scale: f32,
    pub non_root: NonRoot,
    /// Hit classes below this probability are merged into a neighbour (plan 2.3).
    pub chance_min_p: f64,
    /// Nodes per tree; a full tree stops the search early.
    pub max_nodes: usize,
    /// A reused subtree larger than this is dropped (a fresh tree instead).
    pub max_reuse_nodes: usize,
    /// Keep the subtree of the real line between a seat's decisions.
    pub reuse: bool,
    /// A wall-clock limit per search (breaks determinism).
    pub max_time: Option<Duration>,
    /// Answers per segment before the expansion gives up.
    pub max_segment: usize,
    /// The round-deep search ([`crate::round`]): `None` is the search above, unchanged.
    pub round: Option<crate::round::RoundCfg>,
    /// Bit `TreeKind::index()` set: the root question of this kind goes to the rule bot, not to the search (seat key `rule=draft+secondary`;
    /// docs/MCTS_TE_CARDS.md: the strategy-card decisions on a table whose card set the net never saw).
    pub rule_kinds: u32,
    /// Waste pruning and penalty of the own seat (`crate::waste`, seat keys `waste=` and `wpen=`; default off).
    pub waste: crate::waste::WasteCfg,
    /// Own-seat fallback comparison at the root (`fb=N`, `fbz`, `fbtol`; `docs/MCTS_SOLO.md`): when the two best candidates are not told apart by the leaf value
    /// (gap below `fbz` standard errors + `fbtol`), the next components decide: -E[T_10], -E[T_9], ..., up to `fb` of them (0: off).
    pub fb: u8,
    pub fbz: f32,
    pub fbtol: f32,
    /// First component compared (0: the leaf value first; 1: skip it and decide by the time components straight away, the "always fall back" extreme).
    pub fbstart: u8,
    /// `fbopp=rel|lead|both`: the fallback components use the rivals' readings (needs a seat-general head): relative speed `E_rival[T_k] - E_own[T_k]` and/or the fastest rival's `E[T_10]`.
    pub fbopp: u8,
    /// Budget schedule over kind x game phase (`kb=KINDS@F/f[@rA-B][@end|@noend]`, repeatable, the first matching rule wins; lane
    /// speed-c, default none): the `FULL/FAST` simulations replacing `sims_full` / `sims_fast` (the `Move` / `Closing` halving still applies).
    pub kind_sims: Vec<KindRule>,
    /// Sharp-prior shortcut (`ptop=0.95`, `ptopn=N`; lane speed-c, default off): a root whose top prior is at least `ptop` gets at most
    /// `ptopn` simulations (0: none, the prior's pick).
    pub ptop: f32,
    pub ptopn: usize,
    /// The tree kinds this seat searches (a prefix of `TreeKind::ALL`): its net's `dims.kinds`, or fewer with the seat key `kinds=N`
    /// (docs/MCTS_NEWKINDS.md). Default the 13 old kinds.
    pub kinds: usize,
    /// Own-seat rule `own_split` (docs/MCTS_OWNSEAT.md; adopted 2026-11-16, default on): at the round-2 status redistribution the seat
    /// plays its answer's split with one token moved to tactic (from fleet when fleet >= strategy, else from strategy), when legal.
    /// Off: seat key `split=off` or the table line's per-seat xp `"own_split": false` (the references before the adoption, e.g.
    /// b960-w5f-S2, are split off).
    pub own_split: bool,
    /// The fake-opponent round search ([`crate::fakeopp`], seat key `fakeopp=1`; `None`: off, the search above unchanged). Set only on the
    /// searches of action-phase roots (the agent does that).
    pub fakeopp: Option<crate::fakeopp::FakeOppCfg>,
    /// K-averaged search (seat key `kavg=K`, docs/MCTS_GENERATION_TEACHER_KNOBS.md; 0 or 1: off, the single search above): a searched
    /// decision runs K independent fresh-tree searches (own determinisation, chance and Gumbel streams each), each with
    /// `max(ceil(budget * kavg_mul / K), min(8, budget * kavg_mul))` simulations, and plays / records their averaged improved policy.
    pub kavg: usize,
    /// `kmul=M`: the per-search budget multiplier of `kavg` (1: equal total simulations; `kavg=4,kmul=4`: four full-budget searches).
    pub kavg_mul: f64,
    /// `kavgk=KINDS`: the tree kinds that are averaged (bit `TreeKind::index()`; 0: all). Other kinds get the single search.
    pub kavg_kinds: u32,
    /// `kpick=argmax`: play the argmax of the averaged improved policy (default `sample`: Gumbel-max sample of it, scaled by
    /// `gumbel_scale`, over the candidates some search visited: the single search's rule).
    pub kavg_argmax: bool,
    /// `qnorm=floorEPS`: the completed-Q rescale divides by `max(max - min, EPS)` (0: the plain min-max rescale; `qnorm=none` clears
    /// `rescale_q` instead). Everywhere the rescale is used (root ranking, played move, target, selection below the root).
    pub qfloor: f32,
    /// `tcscale=F` (not `tscale`: that key is the solo time head's): the `c_scale` of the RECORDED policy target only (`SearchResult::policy`); the root ranking, the played move and the
    /// selection keep `c_scale` (`None`: the target uses `c_scale`).
    pub target_c_scale: Option<f32>,
}

/// The default budget of a new kind (docs/MCTS_NEWKINDS.md) that no `kb=` rule names: `None` is the seat's plain budget.
/// * `target` (action-card, legendary, relic targets): at most 16/4 (the minor-kind budget of the S5 schedule);
/// * `jolnar_hero` (Rin's swap, a one-off power spike; user 2026-11-15: a major kind): 256/64, the deep budget of S5's menu + activate;
/// * `jolnar_agent` (Doctor Sucaban: a resource against board presence): at least 64/16;
/// * `diplomacy`, `retreat`, `retreat_announce` (stay or retreat: the fleet's fate): the plain budget (S5's "rest", 64/16 on the S5 seats);
/// * the fused `window` (play a reaction card, and which) and `legendary_use` (a free ability, and its target): at most 16/4, as the targets.
/// * `token_split` (docs/MCTS_TOKENSPLIT.md: the status redistribution, Warfare's, the gain splits; a strategic choice about once per round):
///   the plain budget (64/16 on the S5 seats).
#[must_use]
pub const fn new_kind_sims(kind: TreeKind, plain: (usize, usize)) -> (usize, usize) {
    match kind {
        TreeKind::Target | TreeKind::Window | TreeKind::LegendaryUse => (if plain.0 < 16 { plain.0 } else { 16 }, if plain.1 < 4 { plain.1 } else { 4 }),
        TreeKind::JolnarHero => (256, 64),
        TreeKind::JolnarAgent => (if plain.0 > 64 { plain.0 } else { 64 }, if plain.1 > 16 { plain.1 } else { 16 }),
        _ => plain,
    }
}

impl Default for Config {
    fn default() -> Self {
        Self {
            seed: 0x6d63_7473,
            sims_full: 32,
            sims_fast: 8,
            full_fraction: 0.25,
            half_kinds: true,
            max_considered: 8,
            c_visit: 50.0,
            c_scale: 1.0,
            rescale_q: true,
            gumbel_scale: 1.0,
            non_root: NonRoot::Gumbel,
            chance_min_p: 0.01,
            // TI4_MAX_NODES (budget study, docs/MCTS_BUDGET_TARGETS.md): the tree cap; unset = 2048 as always. Sims beyond the cap are not expanded.
            max_nodes: std::env::var("TI4_MAX_NODES").ok().and_then(|v| v.parse().ok()).unwrap_or(2048),
            max_reuse_nodes: 1536,
            reuse: true,
            max_time: None,
            max_segment: 20_000,
            round: None,
            rule_kinds: 0,
            waste: crate::waste::WasteCfg::default(),
            fb: 0,
            fbz: 1.0,
            fbtol: 0.0,
            fbstart: 0,
            fbopp: 0,
            kind_sims: Vec::new(),
            ptop: 0.0,
            ptopn: 0,
            kinds: ti4_mcts_features::kind::BASE_KINDS,
            own_split: true,
            fakeopp: None,
            kavg: 0,
            kavg_mul: 1.0,
            kavg_kinds: 0,
            kavg_argmax: false,
            qfloor: 0.0,
            target_c_scale: None,
        }
    }
}

impl Config {
    /// [`Self::budget`] under the budget schedule (`kind_sims`): the first rule matching (kind, round, endgame) sets the simulations.
    #[must_use]
    pub fn budget_at(&self, kind: TreeKind, full: bool, round: u32, endgame: bool) -> usize {
        let Some(r) = self.kind_sims.iter().find(|r| r.matches(kind, round, endgame)) else {
            if kind.is_new() {
                let (f, s) = new_kind_sims(kind, (self.sims_full, self.sims_fast));
                return if full { f } else { s };
            }
            return self.budget(kind, full);
        };
        let n = if full { r.sims.0 } else { r.sims.1 };
        if self.half_kinds && matches!(kind, TreeKind::Move | TreeKind::Closing) { (n / 2).max(1) } else { n }
    }

    /// The number of averaged searches for a decision of `kind` (`kavg`, `kavgk`): `None` for the single search.
    #[must_use]
    pub fn kavg_for(&self, kind: TreeKind) -> Option<usize> {
        (self.kavg > 1 && (self.kavg_kinds == 0 || self.kavg_kinds & (1 << kind.index()) != 0)).then_some(self.kavg)
    }

    /// The simulations of each of `k` averaged searches of a decision whose single search gets `budget`: `ceil(budget * kavg_mul / k)`,
    /// at least 8 (but never more than `budget * kavg_mul`).
    #[must_use]
    pub fn kavg_budget(&self, budget: usize, k: usize) -> usize {
        let total = (budget as f64 * self.kavg_mul).ceil().max(1.0) as usize;
        total.div_ceil(k.max(1)).max(total.min(8))
    }

    /// The simulations for a decision of `kind`: `full` or fast, halved for `Move` / `Closing` (at least 1).
    #[must_use]
    pub fn budget(&self, kind: TreeKind, full: bool) -> usize {
        let n = if full { self.sims_full } else { self.sims_fast };
        if self.half_kinds && matches!(kind, TreeKind::Move | TreeKind::Closing) { (n / 2).max(1) } else { n }
    }
}

/// A set of tree kinds (bit `TreeKind::index()`) from `NAME+NAME+..` (`all`: every kind); a leading `-` takes the complement
/// (`-draft`: every kind but draft). The seat key `kavgk=`.
///
/// # Errors
/// An unknown kind name or an empty set.
pub fn kinds_mask(v: &str) -> Result<u32, String> {
    let (neg, names) = v.strip_prefix('-').map_or((false, v), |r| (true, r));
    let all = (1u32 << TreeKind::ALL.len()) - 1;
    let mut m = 0u32;
    for name in names.split('+').filter(|n| !n.is_empty()) {
        if name == "all" {
            m = all;
            continue;
        }
        let kind = TreeKind::ALL.iter().find(|k| k.name() == name).ok_or_else(|| format!("unknown tree kind {name}"))?;
        m |= 1 << kind.index();
    }
    let m = if neg { all & !m } else { m };
    if m == 0 {
        return Err(format!("{v}: no tree kind"));
    }
    Ok(m)
}

/// One rule of the budget schedule: tree kinds (bit `TreeKind::index()`), rounds `lo..=hi`, the endgame condition (`Some(true)`: some
/// seat has 7+ VP, `Some(false)`: none has), the simulations.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct KindRule {
    pub kinds: u32,
    pub lo: u32,
    pub hi: u32,
    pub end: Option<bool>,
    pub sims: (usize, usize),
}

impl KindRule {
    /// Parse `KINDS@F/f[@rA-B][@rA+][@end|@noend]` (`KINDS`: `all` or names joined by `+`).
    ///
    /// # Errors
    /// A malformed rule.
    pub fn parse(v: &str) -> Result<Self, String> {
        let mut parts = v.split('@');
        let names = parts.next().unwrap_or_default();
        let sims = parts.next().ok_or("want KINDS@FULL/FAST")?;
        let (f, s) = sims.split_once('/').unwrap_or((sims, sims));
        let sims = (f.parse().map_err(|e| format!("{e}"))?, s.parse().map_err(|e| format!("{e}"))?);
        let mut kinds = 0u32;
        for name in names.split('+').filter(|n| !n.is_empty()) {
            if name == "all" {
                // The old kinds only: a new kind keeps its own default (`new_kind_sims`) unless a rule names it.
                kinds |= (1u32 << ti4_mcts_features::kind::BASE_KINDS) - 1;
                continue;
            }
            let kind = TreeKind::ALL.iter().find(|k| k.name() == name).ok_or_else(|| format!("unknown tree kind {name}"))?;
            kinds |= 1 << kind.index();
        }
        let (mut lo, mut hi, mut end) = (0u32, u32::MAX, None);
        for p in parts {
            if p == "end" {
                end = Some(true);
            } else if p == "noend" {
                end = Some(false);
            } else if let Some(r) = p.strip_prefix('r') {
                if let Some(a) = r.strip_suffix('+') {
                    lo = a.parse().map_err(|e| format!("{e}"))?;
                } else {
                    let (a, b) = r.split_once('-').unwrap_or((r, r));
                    lo = a.parse().map_err(|e| format!("{e}"))?;
                    hi = b.parse().map_err(|e| format!("{e}"))?;
                }
            } else {
                return Err(format!("unknown schedule condition {p}"));
            }
        }
        Ok(Self { kinds, lo, hi, end, sims })
    }

    #[must_use]
    pub fn matches(&self, kind: TreeKind, round: u32, endgame: bool) -> bool {
        self.kinds & (1 << kind.index()) != 0 && (self.lo..=self.hi).contains(&round) && self.end.is_none_or(|e| e == endgame)
    }
}

/// Counters of one search (or summed over many).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Stats {
    pub searches: u64,
    /// Simulations run (each one descent + backup, or a dropped edge).
    pub sims: u64,
    /// Nodes created (expansions; a chance chain makes several per simulation).
    pub expanded: u64,
    pub evals: u64,
    /// Positions re-derived after a reuse, and of them the ones whose halt changed (replaced by a fresh node).
    pub rederived: u64,
    pub mismatched: u64,
    /// Searches that started from a reused subtree, and the nodes it brought.
    pub reused: u64,
    pub reused_nodes: u64,
    /// Expansions that failed (the edge is dropped).
    pub errors: u64,
    /// Searches stopped by the node bound or the clock.
    pub full: u64,
    pub timed_out: u64,
    /// Answers inside the segments: delegated, single, sampled chance; forced (one candidate after the filter).
    pub delegated: u64,
    pub single: u64,
    pub sampled: u64,
    pub forced: u64,
    pub chance_nodes: u64,
    pub terminals: u64,
    pub max_depth: u64,
    /// Time in the evaluator, in the engine (fork + answer + segment) and in all.
    pub eval_ns: u64,
    pub engine_ns: u64,
    pub wall_ns: u64,
    /// Depth of the backed-up simulations ([`Depth`]): summed over them, and the deepest.
    pub depth: Depth,
    /// The same split by the root: `[major root (round mode: the round-deep search), minor root (a Move)][fast, full]`.
    pub depth_by: [[Depth; 2]; 2],
    /// Root visit distributions: the entropy of the visits over the candidates (milli-nats, summed over searches), the same divided
    /// by `ln(candidates)` (per mille), and the candidates (summed).
    pub root_entropy_mnats: u64,
    pub root_entropy_norm_pm: u64,
    pub root_cands: u64,
    /// Round mode: minor questions answered by the policy's top option (or the rule bot, `minor=rule`), major questions answered
    /// greedily in a policy leaf (`leaf=policy`), and the evaluator calls those took.
    pub minor_answered: u64,
    pub rollout_major: u64,
    pub minor_evals: u64,
    /// Fused nodes (docs/MCTS_NEWKINDS.md) and their pairs with a follow-up option.
    pub fused_nodes: u64,
    pub fused_pairs: u64,
    /// Fused first options per follow-up class (`crate::fuse::FOLLOW_CLASSES`, docs/MCTS_SABOTAGE2.md).
    pub fused_follow: [u64; crate::fuse::FOLLOW_CLASSES.len()],
    /// The fake-opponent searches' counters.
    pub fake: crate::fakeopp::FakeStats,
}

/// How deep the simulations went, counted per backed-up simulation from the root to where its value came from: the major decisions
/// (tree decision nodes of a major kind, [`crate::round::is_major`]; in a `leaf=policy` line also the ones its greedy leaf answered), all
/// decision nodes (incl. `Move`), chance nodes, and the engine steps (answers given: picks, delegated, single, sampled and forced answers,
/// minor answers). `ended_horizon` / `ended_terminal`: simulations whose value is the horizon's (round mode) or the game's end.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Depth {
    pub sims: u64,
    pub major_sum: u64,
    pub major_max: u64,
    pub decision_sum: u64,
    pub decision_max: u64,
    pub chance_sum: u64,
    pub steps_sum: u64,
    pub steps_max: u64,
    pub ended_horizon: u64,
    pub ended_terminal: u64,
}

impl Depth {
    pub fn add(&mut self, o: &Self) {
        self.sims += o.sims;
        self.major_sum += o.major_sum;
        self.major_max = self.major_max.max(o.major_max);
        self.decision_sum += o.decision_sum;
        self.decision_max = self.decision_max.max(o.decision_max);
        self.chance_sum += o.chance_sum;
        self.steps_sum += o.steps_sum;
        self.steps_max = self.steps_max.max(o.steps_max);
        self.ended_horizon += o.ended_horizon;
        self.ended_terminal += o.ended_terminal;
    }

    /// One simulation's line.
    pub fn push(&mut self, major: u64, decision: u64, chance: u64, steps: u64) {
        self.sims += 1;
        self.major_sum += major;
        self.major_max = self.major_max.max(major);
        self.decision_sum += decision;
        self.decision_max = self.decision_max.max(decision);
        self.chance_sum += chance;
        self.steps_sum += steps;
        self.steps_max = self.steps_max.max(steps);
    }

    /// Mean of a sum over the simulations.
    #[must_use]
    pub fn mean(&self, sum: u64) -> f64 {
        if self.sims == 0 { 0.0 } else { sum as f64 / self.sims as f64 }
    }
}

impl Stats {
    pub fn add(&mut self, o: &Self) {
        self.searches += o.searches;
        self.sims += o.sims;
        self.expanded += o.expanded;
        self.evals += o.evals;
        self.rederived += o.rederived;
        self.mismatched += o.mismatched;
        self.reused += o.reused;
        self.reused_nodes += o.reused_nodes;
        self.errors += o.errors;
        self.full += o.full;
        self.timed_out += o.timed_out;
        self.delegated += o.delegated;
        self.single += o.single;
        self.sampled += o.sampled;
        self.forced += o.forced;
        self.chance_nodes += o.chance_nodes;
        self.terminals += o.terminals;
        self.max_depth = self.max_depth.max(o.max_depth);
        self.eval_ns += o.eval_ns;
        self.engine_ns += o.engine_ns;
        self.wall_ns += o.wall_ns;
        self.depth.add(&o.depth);
        for (a, b) in self.depth_by.iter_mut().zip(&o.depth_by) {
            for (x, y) in a.iter_mut().zip(b) {
                x.add(y);
            }
        }
        self.root_entropy_mnats += o.root_entropy_mnats;
        self.root_entropy_norm_pm += o.root_entropy_norm_pm;
        self.root_cands += o.root_cands;
        self.minor_answered += o.minor_answered;
        self.rollout_major += o.rollout_major;
        self.minor_evals += o.minor_evals;
        self.fused_nodes += o.fused_nodes;
        self.fused_pairs += o.fused_pairs;
        for (a, b) in self.fused_follow.iter_mut().zip(o.fused_follow) {
            *a += b;
        }
        self.fake.add(&o.fake);
    }

    /// The depth and speed summary as JSON (reports).
    #[must_use]
    pub fn depth_json(&self) -> serde_json::Value {
        let line = |d: &Depth| serde_json::json!({"sims": d.sims, "major_mean": d.mean(d.major_sum), "major_max": d.major_max,
            "decision_nodes_mean": d.mean(d.decision_sum), "steps_mean": d.mean(d.steps_sum), "steps_max": d.steps_max,
            "ended_horizon": d.mean(d.ended_horizon), "ended_terminal": d.mean(d.ended_terminal)});
        let by = serde_json::json!({"major_fast": line(&self.depth_by[0][0]), "major_full": line(&self.depth_by[0][1]),
            "move_fast": line(&self.depth_by[1][0]), "move_full": line(&self.depth_by[1][1])});
        let d = &self.depth;
        let per = |x: u64| if self.searches == 0 { 0.0 } else { x as f64 / self.searches as f64 };
        serde_json::json!({
            "searches": self.searches, "sims": self.sims, "sims_per_search": per(self.sims), "sims_per_s": self.sims_per_s(),
            "ms_per_search": per(self.wall_ns) / 1e6,
            "depth_sims": d.sims,
            "major_mean": d.mean(d.major_sum), "major_max": d.major_max,
            "decision_nodes_mean": d.mean(d.decision_sum), "decision_nodes_max": d.decision_max,
            "chance_nodes_mean": d.mean(d.chance_sum),
            "steps_mean": d.mean(d.steps_sum), "steps_max": d.steps_max,
            "ended_horizon": d.mean(d.ended_horizon), "ended_terminal": d.mean(d.ended_terminal),
            "root_entropy_nats": per(self.root_entropy_mnats) / 1e3, "root_entropy_norm": per(self.root_entropy_norm_pm) / 1e3,
            "root_cands": per(self.root_cands),
            "minor_answered_per_search": per(self.minor_answered), "rollout_major_per_search": per(self.rollout_major),
            "evals_per_search": per(self.evals + self.minor_evals),
            "eval_share": if self.wall_ns == 0 { 0.0 } else { self.eval_ns as f64 / self.wall_ns as f64 },
            "engine_share": if self.wall_ns == 0 { 0.0 } else { self.engine_ns as f64 / self.wall_ns as f64 },
            "by_root": by,
            "fakeopp": self.fake.json(),
        })
    }

    /// Simulations per second of wall time.
    #[must_use]
    pub fn sims_per_s(&self) -> f64 {
        if self.wall_ns == 0 { 0.0 } else { self.sims as f64 / (self.wall_ns as f64 / 1e9) }
    }
}

/// What a search found at the root.
#[derive(Debug, Clone)]
pub struct SearchResult {
    /// A fused root (docs/MCTS_NEWKINDS.md): the chosen pair's follow-up pick and option, and the root's pairs (`cands[i]` is pair `i`'s
    /// first option; `policy` is over the pairs).
    pub second: Option<(Pick, ti4_engine_core::choice::Opt)>,
    pub fused: Option<std::rc::Rc<crate::fuse::Fused>>,
    /// The chosen candidate (index into `cands`), its option index and pick.
    pub chosen: usize,
    pub option: usize,
    pub pick: Pick,
    pub actor: u8,
    pub kind: TreeKind,
    pub cands: Vec<usize>,
    /// The completed-Q improved policy over `cands` (the training target).
    pub policy: Vec<f32>,
    /// With `tcscale=` only: the improved policy at the play `c_scale` (the target `policy` is then the softer one); `None`: `policy`.
    pub play_policy: Option<Vec<f32>>,
    /// The root's prior (softmax of the logits), visits and Q (the actor's; `NaN` unvisited) per candidate.
    pub prior: Vec<f32>,
    pub visits: Vec<u32>,
    pub q: Vec<f32>,
    /// The root's value (absolute, all visits).
    pub root_value: Value,
    /// Simulations backed up in this search, simulations attempted (backed or dropped: what the budget counts), and the budget.
    pub sims: usize,
    pub attempted: usize,
    pub budget: usize,
    pub full: bool,
    pub stats: Stats,
}

/// One step of a descent.
#[derive(Clone, Copy)]
enum Edge {
    Pick(usize),
    Class(usize),
}

/// What a derived position stands at.
enum Halted {
    Decision { cands: Vec<usize>, last_move: Option<(u8, MoveKey)> },
    Chance(ti4_chance::Request),
    End,
    /// Round mode: the horizon (a tree question of a later round than the root's): a leaf valued by the evaluator.
    Horizon { cands: Vec<usize> },
}

/// Where a leaf's value came from, beyond the tree path (a `leaf=policy` line: the majors its greedy play answered, its steps, and
/// whether it ended at the horizon or the game's end).
#[derive(Debug, Clone, Copy, Default)]
struct LeafLine {
    major: u64,
    steps: u64,
    horizon: bool,
    terminal: bool,
}

/// What [`Searcher::ensure_positions`] did.
enum Ensured {
    /// Every node on the path has its position.
    Ready,
    /// A node's halt changed: a fresh node (evaluated: its value; a chance node: `None`) ends the path.
    Replaced(Option<Value>),
}

/// How a simulation ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Sim {
    Backed,
    /// An edge was dropped (failed expansion) or a node had nothing left to select.
    Dropped,
    /// The node bound is reached.
    Full,
}

/// A search over one tree.
pub struct Searcher<'a> {
    pub cfg: &'a Config,
    pub eval: &'a mut dyn Evaluator,
    pub tree: Tree,
    pub rules: Rules,
    pub stats: Stats,
    /// The first failed expansion's message (diagnostics: `Stats::errors` counts them).
    pub first_error: Option<String>,
    /// The root position's round (round mode: the horizon is the first tree question of a later round).
    root_round: u32,
    /// The root's actor: the seat whose options the waste pruning and penalty touch.
    own: u8,
    /// The VP of every seat at the root (the fake-opponent search's leaf value is the gain over these).
    root_vp: Vec<i16>,
    /// Turn halving (`fakeopp_halving`, [`Self::run_halving`]): the last line's leaf value and its end position when the line can be
    /// extended by another own turn (`None`: it ended at the round's or the game's end). Only filled while halving is on.
    capture: Option<(Value, Option<Position>)>,
}

/// The root of a fresh tree at `pos` (a search copy), with its candidates (2+), evaluated.
///
/// # Errors
/// A position that asks no tree question, or the evaluator's error.
pub fn new_root(pos: Position, cands: Vec<usize>, last_move: Option<(u8, MoveKey)>, key: u64, eval: &mut dyn Evaluator, stats: &mut Stats) -> Result<Tree, String> {
    let mut tree = Tree::default();
    crate::eval::reach_log_mark("R");
    let decisions = pos.decisions();
    let body = decision_body(&pos, cands, last_move, key, eval, stats)?;
    let v = match &body {
        Body::Decision(d) => d.v_hat,
        _ => return Err("the root is no decision".to_owned()),
    };
    let mut w = [0.0f64; SEATS];
    for (s, x) in v.iter().enumerate() {
        w[s] = f64::from(*x);
    }
    tree.root = tree.push(Node { n: 1, w, pos: Some(pos), key, decisions, steps: 0, horizon: false, body, waste: crate::waste::NodeWaste::default() });
    Ok(tree)
}

fn decision_body(pos: &Position, cands: Vec<usize>, last_move: Option<(u8, MoveKey)>, key: u64, eval: &mut dyn Evaluator, stats: &mut Stats) -> Result<Body, String> {
    let choice = pos.choice().ok_or("no question")?.clone();
    let kind = tree_kind_of(&choice).ok_or("no tree kind")?;
    // A fused kind: the candidates become pairs when some option has an immediate follow-up of the same seat (`crate::fuse`).
    let fused = if kind.is_fused() { crate::fuse::fuse(pos, &choice, &cands).map(std::rc::Rc::new) } else { None };
    let cands = fused.as_ref().map_or(cands, |f| (0..f.pairs.len()).map(|p| f.first_opt(p)).collect());
    let picks: Vec<Pick> = cands.iter().map(|&i| choice.pick(i).ok_or_else(|| format!("option {i} has no pick"))).collect::<Result<_, _>>()?;
    let t = Instant::now();
    let e = match &fused {
        Some(f) => {
            stats.fused_nodes += 1;
            stats.fused_pairs += f.fused_pairs() as u64;
            for x in f.follow.iter().flatten() {
                stats.fused_follow[crate::fuse::follow_index(&x.choice)] += 1;
            }
            eval.evaluate_fused(pos, &choice, f, key)?
        }
        None => eval.evaluate(pos, &choice, &cands, key)?,
    };
    stats.eval_ns += u64::try_from(t.elapsed().as_nanos()).unwrap_or(u64::MAX);
    stats.evals += 1;
    if e.logits.len() != cands.len() {
        return Err(format!("the evaluator gave {} logits for {} candidates", e.logits.len(), cands.len()));
    }
    let actor = choice.actor.0;
    let v_hat = to_absolute(&e.value, usize::from(actor) % SEATS);
    let k = cands.len();
    Ok(Body::Decision(Box::new(Dec { actor, choice, kind, cands, picks, logits: e.logits, v_hat, children: vec![None; k], dead: vec![false; k], last_move, fused })))
}

/// The hit classes of a roll group, the small ones merged into the neighbour towards the mean.
fn chance_body(req: ti4_chance::Request, min_p: f64) -> Result<Body, String> {
    let classes = hit_outcomes(&req).ok_or("a chance node without hit classes")?;
    // Hit counts of the classes (the representative's), ascending.
    let counts: Vec<usize> = classes.iter().map(|(f, _)| hits(&req, f).unwrap_or(0)).collect();
    let keep: Vec<bool> = classes.iter().map(|(_, p)| *p >= min_p).collect();
    let mut faces = Vec::new();
    let mut p = Vec::new();
    let mut kept_counts = Vec::new();
    for (i, (f, w)) in classes.iter().enumerate() {
        if keep[i] {
            faces.push(*f);
            p.push(*w);
            kept_counts.push(counts[i]);
        }
    }
    if faces.is_empty() {
        // Every class is small: keep the most likely.
        let best = (0..classes.len()).max_by(|a, b| classes[*a].1.total_cmp(&classes[*b].1)).unwrap_or(0);
        faces.push(classes[best].0);
        p.push(0.0);
        kept_counts.push(counts[best]);
    }
    let max_hits = counts.iter().copied().max().unwrap_or(0);
    let mut class_of_hits = vec![0usize; max_hits + 1];
    for (h, slot) in class_of_hits.iter_mut().enumerate() {
        // The kept class with the nearest hit count (ties: towards the middle class).
        let mid = kept_counts.len() / 2;
        *slot = (0..kept_counts.len()).min_by_key(|&j| (kept_counts[j].abs_diff(h), j.abs_diff(mid))).unwrap_or(0);
    }
    for (i, (_, w)) in classes.iter().enumerate() {
        if !keep[i] {
            p[class_of_hits[counts[i]]] += *w;
        }
    }
    let total: f64 = p.iter().sum();
    for x in &mut p {
        *x /= total;
    }
    let k = faces.len();
    Ok(Body::Chance(Box::new(Ch { req, faces, p, class_of_hits, children: vec![None; k] })))
}

impl<'a> Searcher<'a> {
    #[must_use]
    pub fn new(cfg: &'a Config, eval: &'a mut dyn Evaluator, tree: Tree) -> Self {
        let mut rules = Rules { max_answers: cfg.max_segment, ..Rules::default() };
        if cfg.fakeopp.is_some() {
            rules.tree = crate::fakeopp::fake_tree;
            rules.chance_node = crate::fakeopp::no_chance_node;
        }
        let root_round = tree.nodes.get(tree.root as usize).and_then(|n| n.pos.as_ref()).map_or(0, Position::round);
        let root_vp = tree.nodes.get(tree.root as usize).and_then(|n| n.pos.as_ref()).map_or_else(Vec::new, Position::vp);
        let own = tree.nodes.get(tree.root as usize).and_then(Node::dec).map_or(u8::MAX, |d| d.actor);
        Self { cfg, eval, tree, rules, stats: Stats::default(), first_error: None, root_round, own, root_vp, capture: None }
    }

    /// Fork `parent`, answer the edge, play on to the next halt (a tree question with 2+ candidates, a hit-node request, the end; round
    /// mode: a major question, a big roll, the horizon, the end). Also the steps it took (the edge's answer included).
    fn derive(&mut self, parent: NodeId, edge: Edge, key: u64) -> Result<(Position, Halted, u32), SearchError> {
        let (t, e0) = (Instant::now(), self.stats.eval_ns);
        let result = self.derive_inner(parent, edge, key);
        // Without the evaluator's time (round mode's minor answers).
        let spent = u64::try_from(t.elapsed().as_nanos()).unwrap_or(u64::MAX);
        self.stats.engine_ns += spent.saturating_sub(self.stats.eval_ns - e0);
        result
    }

    fn derive_inner(&mut self, parent: NodeId, edge: Edge, key: u64) -> Result<(Position, Halted, u32), SearchError> {
        let node = self.tree.node(parent);
        let pos = node.pos.as_ref().ok_or_else(|| SearchError::Failed("the parent has no position".to_owned()))?;
        let mut p = pos.fork_search();
        let last_move = match (&node.body, edge) {
            (Body::Decision(d), Edge::Pick(slot)) => {
                let pick = d.picks[slot];
                p.answer(pick)?;
                // A pair of a fused node: the follow-up's pick right after (the fork asked exactly that follow-up).
                if let Some(second) = d.second(slot) {
                    p.answer(second)?;
                }
                after_pick(&d.choice, d.choice.opts.as_slice().get(d.cands[slot]))
            }
            (Body::Chance(c), Edge::Class(slot)) => {
                p.answer_chance(c.faces[slot])?;
                None
            }
            _ => return Err(SearchError::Failed("an edge of another node kind".to_owned())),
        };
        let mut delegate = RuleBotAgent { view: true, seed: Some(key), index: None };
        let mut rng = SearchRng::at(key, &[0x7365_676d]);
        let mut steps = 1u32;
        let halted = self.play_on(&mut p, last_move, &mut delegate, &mut rng, key, &mut steps)?;
        p.trim_ledger();
        Ok((p, halted, steps))
    }

    /// Play `p` on to the next halt. The old search: the next tree question with 2+ candidates (a lone candidate taken), hit-node
    /// request or the end. Round mode ([`crate::round`]): minor questions answered by the policy's top candidate (or the rule bot), only
    /// big rolls kept as chance nodes (the rest sampled from `rng`), and the horizon checked before every tree question.
    fn play_on(&mut self, p: &mut Position, mut last_move: Option<(u8, MoveKey)>, delegate: &mut RuleBotAgent, rng: &mut SearchRng, key: u64, steps: &mut u32) -> Result<Halted, SearchError> {
        let round = self.cfg.round;
        let mut walked = Walked::default();
        // One cycle guard for the whole segment: a window cycle may alternate between this loop's answers and the delegate's
        // (docs/MCTS_HUNG_GAMES.md).
        let mut guard = ti4_engine_search::advance::CycleGuard::default();
        let halted = loop {
            if ti4_engine_search::driver::past_deadline() {
                return Err(SearchError::Failed(format!("{}: the game's deadline passed inside a search", ti4_engine_search::driver::TIMEOUT_ERROR)));
            }
            let (halt, w) = ti4_engine_search::advance::advance_guarded(p, delegate, rng, &self.rules, &mut guard)?;
            walked.delegated += w.delegated;
            walked.single += w.single;
            walked.sampled += w.sampled;
            match halt {
                Halt::End => break Halted::End,
                Halt::Chance(req) => {
                    if let Some(r) = round
                        && !r.is_chance_node(&req)
                    {
                        let faces = rng.sample(&req);
                        p.answer_chance(faces)?;
                        walked.sampled += 1;
                        continue;
                    }
                    break Halted::Chance(req);
                }
                Halt::Tree => {
                    if let Some(fo) = self.cfg.fakeopp {
                        let choice = p.choice().ok_or(SearchError::NotAsking)?.clone();
                        let own_menu = choice.actor.0 == self.own && choice.ask == ti4_engine_core::choice::Ask::Turn(ti4_engine_core::choice::turn::Ask::ActionMenu);
                        if crate::fakeopp::past_horizon(p, self.root_round) || (fo.horizon == crate::fakeopp::Horizon::Turn && own_menu) {
                            if fo.value == crate::fakeopp::LeafValue::Net && tree_kind_of(&choice).is_none() {
                                // The net reads tree questions only: the delegate answers on to the next one.
                                let mut d = delegate.decide(p, &choice).map_err(SearchError::Failed)?;
                                d.answer = guard.answer(&choice, d.answer);
                                p.apply(d)?;
                                walked.delegated += 1;
                                *steps += 1;
                                continue;
                            }
                            break Halted::Horizon { cands: candidates(p, &choice, None) };
                        }
                        if choice.actor.0 != self.own {
                            let (u1, u2) = (crate::gumbel::uniform(rng), crate::gumbel::uniform(rng));
                            if choice.ask == ti4_engine_core::choice::Ask::Turn(ti4_engine_core::choice::turn::Ask::ActionMenu) {
                                let opt = ti4_engine_search::fake::play_fake_turn(p, &fo.menu, u1, u2)?;
                                self.stats.fake.opts[opt.index()] += 1;
                            } else if let Some(i) = ti4_engine_search::fake::answer_fake_seat(p, &choice, &fo.menu, u1, u2) {
                                p.answer_index(guard.index(&choice, i))?;
                            } else {
                                let mut d = delegate.decide(p, &choice).map_err(SearchError::Failed)?;
                                d.answer = guard.answer(&choice, d.answer);
                                p.apply(d)?;
                                walked.delegated += 1;
                            }
                            *steps += 1;
                            continue;
                        }
                    }
                    let choice = p.choice().ok_or(SearchError::NotAsking)?;
                    let lm = last_move.filter(|(seat, _)| crate::canon::is_move(choice) && *seat == choice.actor.0);
                    let cands = crate::waste::candidates(p, choice, candidates(p, choice, lm), &self.cfg.waste, self.own, false);
                    if let Some(r) = round
                        && r.past_horizon(p.round(), self.root_round)
                    {
                        break Halted::Horizon { cands };
                    }
                    if cands.len() == 1 {
                        let at = guard.index(choice, cands[0]);
                        let opt = choice.opts.as_slice().get(at).copied();
                        last_move = after_pick(choice, opt.as_ref());
                        let pick = choice.pick(at).ok_or(SearchError::Illegal)?;
                        p.answer(pick)?;
                        self.stats.forced += 1;
                        *steps += 1;
                        continue;
                    }
                    if let Some(r) = round
                        && !tree_kind_of(choice).is_some_and(crate::round::is_major)
                    {
                        let choice = choice.clone();
                        let at = self.answer_minor(p, &choice, &cands, r, child_key(key, *steps as usize, 5))?;
                        let at = guard.index(&choice, at);
                        last_move = after_pick(&choice, choice.opts.as_slice().get(at));
                        let pick = choice.pick(at).ok_or(SearchError::Illegal)?;
                        p.answer(pick)?;
                        self.stats.minor_answered += 1;
                        *steps += 1;
                        continue;
                    }
                    break Halted::Decision { cands, last_move: lm };
                }
            }
        };
        *steps += u32::try_from(walked.delegated + walked.single + walked.sampled).unwrap_or(u32::MAX);
        self.stats.delegated += walked.delegated as u64;
        self.stats.single += walked.single as u64;
        self.stats.sampled += walked.sampled as u64;
        Ok(halted)
    }

    /// The answer (an option index) to a minor question in round mode: the evaluator's top candidate (`minor=policy`, ties to the lower
    /// option) or the rule bot's pick (`minor=rule`, seeded by `key`).
    fn answer_minor(&mut self, p: &Position, choice: &ti4_engine_core::choice::Choice, cands: &[usize], r: crate::round::RoundCfg, key: u64) -> Result<usize, SearchError> {
        match r.minor {
            crate::round::Minor::Rule => {
                let bot = RuleBotAgent { view: true, seed: Some(key), index: None };
                let (picked, _, _, _) = bot.pick(p).map_err(SearchError::Failed)?;
                Ok(picked)
            }
            crate::round::Minor::Policy => {
                let logits = self.policy_logits(p, choice, cands, key)?;
                Ok(cands[crate::round::argmax(&logits)])
            }
        }
    }

    fn policy_logits(&mut self, p: &Position, choice: &ti4_engine_core::choice::Choice, cands: &[usize], key: u64) -> Result<Vec<f32>, SearchError> {
        let t = Instant::now();
        let e = self.eval.policy(p, choice, cands, key).map_err(SearchError::Failed);
        self.stats.eval_ns += u64::try_from(t.elapsed().as_nanos()).unwrap_or(u64::MAX);
        self.stats.minor_evals += 1;
        let e = e?;
        if e.len() != cands.len() {
            return Err(SearchError::Failed(format!("the evaluator gave {} logits for {} candidates", e.len(), cands.len())));
        }
        Ok(e)
    }

    /// The evaluator's value (absolute) at a horizon position (a tree question).
    fn horizon_value(&mut self, pos: &Position, cands: &[usize], key: u64) -> Result<Value, String> {
        let mut gain = None;
        if let Some(f) = self.cfg.fakeopp {
            let v = self.fake_value(pos, false);
            if f.value != crate::fakeopp::LeafValue::Net {
                return Ok(v);
            }
            gain = (f.blend != 0.0).then_some((v, f.blend));
        }
        if let Some((g, lambda)) = gain {
            let v = self.horizon_value_net(pos, cands, key)?;
            return Ok(crate::fakeopp::blended(&v, &g, lambda));
        }
        self.horizon_value_net(pos, cands, key)
    }

    /// The evaluator's value (absolute) at a horizon position.
    fn horizon_value_net(&mut self, pos: &Position, cands: &[usize], key: u64) -> Result<Value, String> {
        let choice = pos.choice().ok_or("the horizon asks no question")?.clone();
        let t = Instant::now();
        let e = self.eval.evaluate(pos, &choice, cands, key);
        self.stats.eval_ns += u64::try_from(t.elapsed().as_nanos()).unwrap_or(u64::MAX);
        self.stats.evals += 1;
        Ok(to_absolute(&e?.value, usize::from(choice.actor.0) % SEATS))
    }

    /// The fake-opponent search's exact leaf value (absolute): per seat its VP gained since the root (`fakeopp_value=gain`) or its VP
    /// minus the best other seat's (`margin`). Counted in [`crate::fakeopp::FakeStats`].
    fn fake_value(&mut self, pos: &Position, end: bool) -> Value {
        let vp = pos.vp();
        let at = |s: usize| f32::from(vp.get(s).copied().unwrap_or(0));
        let root = |s: usize| f32::from(self.root_vp.get(s).copied().unwrap_or(0));
        let best_other = |s: usize| (0..SEATS).filter(|t| *t != s).map(at).fold(f32::MIN, f32::max);
        let own = usize::from(self.own) % SEATS;
        let f = &mut self.stats.fake;
        f.leaves += 1;
        f.end += u64::from(end);
        f.horizon += u64::from(!end);
        f.gain_sum += (at(own) - root(own)) as i64;
        f.margin_sum += (at(own) - best_other(own)) as i64;
        let b = pos.fake_book();
        f.own_turns += u64::from(b.own_turns);
        for i in 0..3 {
            f.lead[i] += u64::from(b.lead_tokens[i]);
        }
        let margin = self.cfg.fakeopp.is_some_and(|c| c.value == crate::fakeopp::LeafValue::Margin);
        let mut v = [0.0f32; SEATS];
        for (s, x) in v.iter_mut().enumerate() {
            *x = if margin { at(s) - best_other(s) } else { at(s) - root(s) };
        }
        v
    }

    /// Whether turn halving is on (`fakeopp_halving`).
    fn halving_on(&self) -> bool {
        self.cfg.fakeopp.is_some_and(|f| f.halving.is_some())
    }

    /// Turn halving: note a line's leaf (its value; its position if the seat's next action menu of this round, else it cannot be
    /// extended).
    fn note_line(&mut self, v: Value, pos: Option<&Position>) {
        if !self.halving_on() {
            return;
        }
        let open = pos.filter(|p| {
            !crate::fakeopp::past_horizon(p, self.root_round)
                && p.choice().is_some_and(|c| c.actor.0 == self.own && c.ask == ti4_engine_core::choice::Ask::Turn(ti4_engine_core::choice::turn::Ask::ActionMenu))
        });
        self.capture = Some((v, open.map(Position::fork_search)));
    }

    /// A `leaf=policy` value: play a fork of `pos` greedily (major questions by the policy's top candidate too) to the horizon or the
    /// end; the evaluator's value there (the outcome at the end). Its own streams are keyed by `key`.
    fn policy_leaf(&mut self, pos: &Position, key: u64) -> Result<(Value, LeafLine), String> {
        let (t, e0) = (Instant::now(), self.stats.eval_ns);
        let r = self.policy_leaf_inner(pos, key);
        let spent = u64::try_from(t.elapsed().as_nanos()).unwrap_or(u64::MAX);
        self.stats.engine_ns += spent.saturating_sub(self.stats.eval_ns - e0);
        r
    }

    fn policy_leaf_inner(&mut self, pos: &Position, key: u64) -> Result<(Value, LeafLine), String> {
        let mut p = pos.fork_search();
        let mut delegate = RuleBotAgent { view: true, seed: Some(key ^ 0x6c65_6166), index: None };
        let mut rng = SearchRng::at(key, &[0x6c65_6166]);
        let mut line = LeafLine::default();
        let mut steps = 0u32;
        let mut last_move = None;
        // The node's own question first (its position stands at it).
        let mut halted = match p.choice() {
            Some(choice) => Halted::Decision { cands: candidates(&p, choice, None), last_move: None },
            None => return Err("a policy leaf at a position that asks nothing".to_owned()),
        };
        loop {
            match halted {
                Halted::End => {
                    line.terminal = true;
                    line.steps = u64::from(steps);
                    if self.cfg.fakeopp.is_some() {
                        let v = self.fake_value(&p, true);
                        if self.cfg.fakeopp.is_some_and(|f| f.value != crate::fakeopp::LeafValue::Net) {
                            return Ok((v, line));
                        }
                        let t = self.eval.terminal_value(&p).unwrap_or_else(|| outcome_value(&p.outcome()));
                        let v = crate::fakeopp::blended(&t, &v, self.cfg.fakeopp.map_or(0.0, |f| f.blend));
                        self.note_line(v, None);
                        return Ok((v, line));
                    }
                    return Ok((self.eval.terminal_value(&p).unwrap_or_else(|| outcome_value(&p.outcome())), line));
                }
                Halted::Horizon { cands } => {
                    line.horizon = true;
                    line.steps = u64::from(steps);
                    let v = self.horizon_value(&p, &cands, key)?;
                    self.note_line(v, Some(&p));
                    return Ok((v, line));
                }
                Halted::Chance(req) => {
                    let faces = rng.sample(&req);
                    p.answer_chance(faces).map_err(|e| e.to_string())?;
                    steps += 1;
                }
                Halted::Decision { cands, .. } => {
                    let choice = p.choice().ok_or("no question")?.clone();
                    let at = if self.cfg.fakeopp.is_some_and(|f| f.roll == crate::fakeopp::Roll::Rule) {
                        let bot = RuleBotAgent { view: true, seed: Some(child_key(key, steps as usize, 7)), index: None };
                        bot.pick(&p)?.0
                    } else {
                        let logits = self.policy_logits(&p, &choice, &cands, child_key(key, steps as usize, 6)).map_err(|e| e.to_string())?;
                        cands[crate::round::argmax(&logits)]
                    };
                    self.stats.fake.own_roll += u64::from(self.cfg.fakeopp.is_some());
                    last_move = after_pick(&choice, choice.opts.as_slice().get(at));
                    p.answer(choice.pick(at).ok_or("no pick")?).map_err(|e| e.to_string())?;
                    self.stats.rollout_major += 1;
                    line.major += 1;
                    steps += 1;
                }
            }
            halted = self.play_on(&mut p, last_move, &mut delegate, &mut rng, key, &mut steps).map_err(|e| e.to_string())?;
        }
    }

    /// A node for a derived position: evaluated (decision), exact (terminal) or passed through (chance: no value). Round mode: a horizon
    /// is a terminal valued by the evaluator; with `leaf=policy` a new decision node's backed-up value is its greedy line's.
    fn make_node(&mut self, pos: Position, halted: Halted, key: u64, steps: u32) -> Result<(Node, Option<Value>, LeafLine), String> {
        let decisions = pos.decisions();
        match halted {
            Halted::End => {
                let fv = self.cfg.fakeopp.map(|_| self.fake_value(&pos, true));
                let v = match (fv, self.cfg.fakeopp) {
                    (Some(v), Some(f)) if f.value != crate::fakeopp::LeafValue::Net => v,
                    (Some(g), Some(f)) => crate::fakeopp::blended(&self.eval.terminal_value(&pos).unwrap_or_else(|| outcome_value(&pos.outcome())), &g, f.blend),
                    _ => self.eval.terminal_value(&pos).unwrap_or_else(|| outcome_value(&pos.outcome())),
                };
                self.stats.terminals += 1;
                self.note_line(v, None);
                Ok((Node { n: 0, w: [0.0; SEATS], pos: None, key, decisions, steps, horizon: false, body: Body::Terminal(v), waste: crate::waste::NodeWaste::default() }, Some(v), LeafLine { terminal: true, ..LeafLine::default() }))
            }
            Halted::Horizon { cands } => {
                let v = self.horizon_value(&pos, &cands, key)?;
                self.note_line(v, Some(&pos));
                // Turn halving keeps the horizon's position: a later visit of this leaf is another line to extend from it.
                let pos = self.halving_on().then_some(pos);
                Ok((Node { n: 0, w: [0.0; SEATS], pos, key, decisions, steps, horizon: true, body: Body::Terminal(v), waste: crate::waste::NodeWaste::default() }, Some(v), LeafLine { horizon: true, ..LeafLine::default() }))
            }
            Halted::Chance(req) => {
                self.stats.chance_nodes += 1;
                let body = chance_body(req, self.cfg.chance_min_p)?;
                Ok((Node { n: 0, w: [0.0; SEATS], pos: Some(pos), key, decisions, steps, horizon: false, body, waste: crate::waste::NodeWaste::default() }, None, LeafLine::default()))
            }
            Halted::Decision { cands, last_move } => {
                let body = decision_body(&pos, cands, last_move, key, self.eval, &mut self.stats)?;
                let v = match &body {
                    Body::Decision(d) => d.v_hat,
                    _ => unreachable!(),
                };
                let (v, line) = if self.cfg.round.is_some_and(|r| r.leaf == crate::round::Leaf::Policy) || self.cfg.fakeopp.is_some() { self.policy_leaf(&pos, key)? } else { (v, LeafLine::default()) };
                // The fake-opponent search: the node's own estimate is its first line's exact value (the scale of every Q below it),
                // not the value net's.
                let mut body = body;
                if self.cfg.fakeopp.is_some()
                    && let Body::Decision(d) = &mut body
                {
                    d.v_hat = v;
                }
                Ok((Node { n: 0, w: [0.0; SEATS], pos: Some(pos), key, decisions, steps, horizon: false, body, waste: crate::waste::NodeWaste::default() }, Some(v), line))
            }
        }
    }

    /// Whether a re-derived halt is the node's.
    /// The waste data of a new child of `parent` through `edge` (`crate::waste::child_waste`; nothing when the penalty is off).
    fn waste_of(&self, parent: NodeId, edge: Edge, child: &Node) -> crate::waste::NodeWaste {
        if self.cfg.waste.pen <= 0.0 {
            return crate::waste::NodeWaste::default();
        }
        let p = self.tree.node(parent);
        let picked = match (&p.body, edge, p.pos.as_ref()) {
            (Body::Decision(d), Edge::Pick(s), Some(pp)) => Some((pp, &d.choice, d.cands[s])),
            _ => None,
        };
        let chance = matches!(child.body, Body::Chance(_));
        crate::waste::child_waste(&self.cfg.waste, self.own, picked, p.waste.track.as_deref(), child.pos.as_ref(), chance).0
    }

    fn same_halt(node: &Node, pos: &Position, halted: &Halted) -> bool {
        match (&node.body, halted) {
            (Body::Terminal(_), Halted::End | Halted::Horizon { .. }) => true,
            (Body::Chance(c), Halted::Chance(req)) => c.req == *req,
            (Body::Decision(d), Halted::Decision { cands, last_move }) => pos.choice() == Some(&d.choice) && *cands == d.cands && *last_move == d.last_move,
            _ => false,
        }
    }

    fn slot_of(&self, id: NodeId, edge: Edge) -> Option<NodeId> {
        let slot = match edge {
            Edge::Pick(s) | Edge::Class(s) => s,
        };
        self.tree.node(id).children().get(slot).copied().flatten()
    }

    fn set_slot(&mut self, id: NodeId, edge: Edge, child: Option<NodeId>) {
        let slot = match edge {
            Edge::Pick(s) | Edge::Class(s) => s,
        };
        self.tree.node_mut(id).children_mut()[slot] = child;
    }

    fn kill(&mut self, id: NodeId, edge: Edge) {
        if let (Body::Decision(d), Edge::Pick(s)) = (&mut self.tree.node_mut(id).body, edge) {
            d.dead[s] = true;
        }
        self.stats.errors += 1;
    }

    /// The selection at a decision node below the root.
    fn select_decision(&self, id: NodeId) -> Option<usize> {
        let node = self.tree.node(id);
        let d = node.dec()?;
        let actor = usize::from(d.actor) % SEATS;
        let (n, q) = self.child_stats(d, actor);
        let sum_n: u32 = n.iter().sum();
        let prior = softmax(&d.logits);
        if let Some(r) = self.cfg.round {
            // Round mode: PUCT on a sharp prior over the top-k (progressively widened) candidates.
            let raw = completed_q(&prior, &n, &q, d.v_hat[actor], false);
            return r.select(&d.logits, &n, &raw, &d.dead);
        }
        let cq = completed_q_floor(&prior, &n, &q, d.v_hat[actor], self.cfg.rescale_q, self.cfg.qfloor);
        let score: Vec<f32> = match self.cfg.non_root {
            NonRoot::Gumbel => {
                let max_n = n.iter().copied().max().unwrap_or(0);
                let pi = improved_policy(&d.logits, &cq, max_n, self.cfg.c_visit, self.cfg.c_scale);
                (0..n.len()).map(|a| pi[a] - n[a] as f32 / (1.0 + sum_n as f32)).collect()
            }
            NonRoot::Puct { c } => {
                let raw = completed_q(&prior, &n, &q, d.v_hat[actor], false);
                (0..n.len()).map(|a| raw[a] + c * prior[a] * (1.0 + sum_n as f32).sqrt() / (1.0 + n[a] as f32)).collect()
            }
        };
        (0..score.len()).filter(|a| !d.dead[*a]).max_by(|a, b| score[*a].total_cmp(&score[*b]).then(b.cmp(a)))
    }

    /// Visits and the actor's Q per candidate. A child that is the same seat's follow-up question of a two-step decision (a `target` or
    /// `diplomacy` node, docs/MCTS_NEWKINDS.md: the card is played, now which target) counts with the MAX of its visited options' Q, not the
    /// mean over every target tried: the seat will pick the best target, so the parent's option is worth that. Such nodes exist only for
    /// a net that knows the new kinds (the old tree is unchanged).
    fn child_stats(&self, d: &Dec, actor: usize) -> (Vec<u32>, Vec<f32>) {
        let mut n = vec![0u32; d.children.len()];
        let mut q = vec![0.0f32; d.children.len()];
        for (a, c) in d.children.iter().enumerate() {
            if let Some(c) = c {
                let child = self.tree.node(*c);
                n[a] = child.n;
                q[a] = self.follow_up_max(child, d.actor, actor).unwrap_or_else(|| child.q(actor).unwrap_or(0.0));
            }
        }
        (n, q)
    }

    /// The max-backup value of a follow-up node ([`Self::child_stats`]); `None` for any other node or one with no visited option.
    fn follow_up_max(&self, child: &Node, parent_actor: u8, actor: usize) -> Option<f32> {
        let cd = child.dec()?;
        if cd.actor != parent_actor || !matches!(cd.kind, TreeKind::Target | TreeKind::Diplomacy) {
            return None;
        }
        cd.children.iter().flatten().filter_map(|g| self.tree.node(*g).q(actor)).reduce(f32::max)
    }

    /// The outcome of a chance node: `argmax p(o) - n(o) / (1 + sum n)` (Stochastic MuZero's rule).
    fn select_class(&self, id: NodeId) -> usize {
        let Body::Chance(c) = &self.tree.node(id).body else { return 0 };
        let n: Vec<u32> = c.children.iter().map(|k| k.map_or(0, |k| self.tree.node(k).n)).collect();
        let total: u32 = n.iter().sum();
        if total == 0 {
            // A fresh node: a class drawn by its probability (the deterministic rule would take the likeliest class at every fresh
            // node, and a chain of fresh combat rounds would then never see a hit). Seeded by the node: deterministic.
            let u = crate::gumbel::uniform(&mut SearchRng::at(self.tree.node(id).key, &[0x6368_616e]));
            let mut acc = 0.0;
            for (o, p) in c.p.iter().enumerate() {
                acc += p;
                if u < acc {
                    return o;
                }
            }
            return c.p.len().saturating_sub(1);
        }
        (0..n.len())
            .max_by(|a, b| {
                let sa = c.p[*a] - f64::from(n[*a]) / (1.0 + f64::from(total));
                let sb = c.p[*b] - f64::from(n[*b]) / (1.0 + f64::from(total));
                sa.total_cmp(&sb).then(b.cmp(a))
            })
            .unwrap_or(0)
    }

    /// Give every node on `path` its position (a reused tree re-derives them from the root down, lazily: only when a simulation is about
    /// to expand below them). A node whose re-derived halt is not its own is replaced by a fresh node; the path is cut there.
    fn ensure_positions(&mut self, path: &mut Vec<NodeId>, edges: &mut Vec<Edge>) -> Result<Ensured, ()> {
        for i in 1..path.len() {
            let (parent, id, edge) = (path[i - 1], path[i], edges[i - 1]);
            let node = self.tree.node(id);
            if node.pos.is_some() || matches!(node.body, Body::Terminal(_)) {
                continue;
            }
            let key = node.key;
            self.stats.rederived += 1;
            let Ok((pos, halted, steps)) = self.derive(parent, edge, key) else {
                self.set_slot(parent, edge, None);
                self.kill(parent, edge);
                return Err(());
            };
            if Self::same_halt(self.tree.node(id), &pos, &halted) {
                self.tree.node_mut(id).pos = Some(pos);
                continue;
            }
            self.stats.mismatched += 1;
            let Ok((mut node, v, _)) = self.make_node(pos, halted, key, steps) else {
                self.set_slot(parent, edge, None);
                self.kill(parent, edge);
                return Err(());
            };
            node.waste = self.waste_of(parent, edge, &node);
            let new = self.tree.push(node);
            self.stats.expanded += 1;
            self.set_slot(parent, edge, Some(new));
            path.truncate(i);
            edges.truncate(i - 1);
            path.push(new);
            edges.push(edge);
            return Ok(Ensured::Replaced(v));
        }
        Ok(Ensured::Ready)
    }

    /// The depth of a backed-up simulation's line (the nodes below the root, the leaf's greedy line).
    fn note_depth(&mut self, path: &[NodeId], leaf: LeafLine) {
        let (mut major, mut decision, mut chance, mut steps) = (leaf.major, 0u64, 0u64, leaf.steps);
        let mut horizon = leaf.horizon;
        let mut terminal = leaf.terminal;
        for &id in path.iter().skip(1) {
            let node = self.tree.node(id);
            steps += u64::from(node.steps);
            match &node.body {
                Body::Decision(d) => {
                    decision += 1;
                    major += u64::from(crate::round::is_major(d.kind));
                }
                Body::Chance(_) => chance += 1,
                // A terminal reached again: the game's end, or (round mode, positionless leaf of a later round) the horizon.
                Body::Terminal(_) => {
                    if !leaf.horizon && !leaf.terminal {
                        horizon |= node.horizon;
                        terminal |= !node.horizon;
                    }
                }
            }
        }
        self.stats.depth.push(major, decision, chance, steps);
        self.stats.depth.ended_horizon += u64::from(horizon);
        self.stats.depth.ended_terminal += u64::from(terminal);
    }

    /// `fakeopp_resample`: a fresh sample of a stored leaf's value: its parent's edge played on again with a new random stream
    /// (keyed by the leaf's visit count). `None` (the stored value is used): the parent has no position, or the replay failed or
    /// stopped at a chance node.
    fn resample_leaf(&mut self, parent: NodeId, edge: Edge, id: NodeId) -> Option<Value> {
        if self.tree.node(parent).pos.is_none() {
            return None;
        }
        let node = self.tree.node(id);
        let key = child_key(node.key, node.n as usize, 3);
        let (pos, halted, steps) = self.derive(parent, edge, key).ok()?;
        let (_, v, _) = self.make_node(pos, halted, key, steps).ok()?;
        self.stats.fake.resampled += u64::from(v.is_some());
        v
    }

    /// One simulation, its first action at the root fixed (`None`: selected).
    fn simulate(&mut self, root_action: Option<usize>) -> Sim {
        let mut path = vec![self.tree.root];
        let mut edges: Vec<Edge> = Vec::new();
        let mut cur = self.tree.root;
        let mut forced = root_action;
        let mut leaf = LeafLine::default();
        let value = 'descent: loop {
            let edge = match &self.tree.node(cur).body {
                Body::Terminal(v) => {
                    let mut v = *v;
                    if let Some(f) = self.cfg.fakeopp {
                        // A stored leaf reached again (docs/MCTS_TURN_HORIZON_FIRMING.md).
                        self.stats.fake.rehits += 1;
                        if f.resample && f.halving.is_none() && path.len() >= 2 {
                            let edge = edges[edges.len() - 1];
                            if let Some(nv) = self.resample_leaf(path[path.len() - 2], edge, cur) {
                                v = nv;
                            }
                        }
                    }
                    if self.halving_on() {
                        let pos = self.tree.node(cur).pos.as_ref().map(Position::fork_search);
                        self.note_line(v, pos.as_ref());
                    }
                    break v;
                }
                Body::Decision(d) => {
                    let a = match forced.take() {
                        Some(a) if !d.dead[a] => Some(a),
                        Some(_) => None,
                        None => self.select_decision(cur),
                    };
                    let Some(a) = a else { return Sim::Dropped };
                    Edge::Pick(a)
                }
                Body::Chance(_) => Edge::Class(self.select_class(cur)),
            };
            if let Some(child) = self.slot_of(cur, edge) {
                path.push(child);
                edges.push(edge);
                cur = child;
                continue;
            }
            // An empty slot: expand it, from the position of `cur` (re-derived along the path if a reuse dropped it).
            if self.tree.len() >= self.cfg.max_nodes {
                return Sim::Full;
            }
            if self.tree.node(cur).pos.is_none() {
                match self.ensure_positions(&mut path, &mut edges) {
                    Err(()) => return Sim::Dropped,
                    Ok(Ensured::Ready) => {}
                    Ok(Ensured::Replaced(Some(v))) => break 'descent v,
                    Ok(Ensured::Replaced(None)) => {
                        // A fresh chance node: go on below it.
                        cur = *path.last().unwrap_or(&self.tree.root);
                        continue;
                    }
                }
            }
            let (slot, tag) = match edge {
                Edge::Pick(s) => (s, 1),
                Edge::Class(s) => (s, 2),
            };
            let key = child_key(self.tree.node(cur).key, slot, tag);
            crate::eval::reach_log_parent(self.tree.node(cur).key);
            let made = self.derive(cur, edge, key).map_err(|e| e.to_string()).and_then(|(pos, halted, steps)| self.make_node(pos, halted, key, steps));
            match made {
                Ok((mut node, v, line)) => {
                    node.waste = self.waste_of(cur, edge, &node);
                    let id = self.tree.push(node);
                    self.stats.expanded += 1;
                    self.set_slot(cur, edge, Some(id));
                    path.push(id);
                    edges.push(edge);
                    match v {
                        Some(v) => {
                            leaf = line;
                            break v;
                        }
                        None => cur = id,
                    }
                }
                Err(e) => {
                    if self.first_error.is_none() {
                        let node = self.tree.node(cur);
                        let at = match (&node.body, edge) {
                            (Body::Decision(d), Edge::Pick(s)) => format!("{:?} pick {:?}", tree_kind_of(&d.choice), d.picks.get(s)),
                            _ => "a chance class".to_owned(),
                        };
                        self.first_error = Some(format!("{e} (depth {}, {at})", path.len() - 1));
                    }
                    self.kill(cur, edge);
                    return Sim::Dropped;
                }
            }
        };
        self.stats.max_depth = self.stats.max_depth.max(path.len() as u64 - 1);
        self.note_depth(&path, leaf);
        // Token shaping (`tokv`): the leaf's value gains `tokv` per tactical + strategy token the own seat still holds at the leaf.
        let mut value = value;
        if self.cfg.waste.tokv > 0.0
            && let Some(p) = path.last().and_then(|id| self.tree.node(*id).pos.as_ref())
        {
            value = crate::waste::penalised(&value, self.own, -self.cfg.waste.tokv * crate::waste::own_tokens(p, self.own));
        }
        // The waste penalty: a node's penalty (the edge into it) counts for it and every node above it on the path.
        let mut pen = 0.0f32;
        for &id in path.iter().rev() {
            let node = self.tree.node_mut(id);
            pen += node.waste.pen;
            let v = crate::waste::penalised(&value, self.own, pen);
            node.n += 1;
            for (s, x) in v.iter().enumerate() {
                node.w[s] += f64::from(*x);
            }
        }
        Sim::Backed
    }

    /// The root's candidates' score for the halving and the final pick: `g + logits + sigma(completed q)`.
    fn root_scores(&self, g: &[f32]) -> Vec<f32> {
        let root = self.tree.node(self.tree.root);
        let Some(d) = root.dec() else { return Vec::new() };
        let actor = usize::from(d.actor) % SEATS;
        let (n, q) = self.child_stats(d, actor);
        let prior = softmax(&d.logits);
        let cq = completed_q_floor(&prior, &n, &q, d.v_hat[actor], self.cfg.rescale_q, self.cfg.qfloor);
        let max_n = n.iter().copied().max().unwrap_or(0);
        (0..n.len()).map(|a| g[a] + d.logits[a] + crate::gumbel::sigma(cq[a], max_n, self.cfg.c_visit, self.cfg.c_scale)).collect()
    }

    /// Run `budget` simulations from the root (Gumbel-top-k + sequential halving) and pick the root action. `rng` draws the Gumbel
    /// noise.
    ///
    /// # Errors
    /// A root that is no decision.
    pub fn run(&mut self, budget: usize, rng: &mut SearchRng, full: bool) -> Result<SearchResult, String> {
        let started = Instant::now();
        let root = self.tree.root;
        let (k, logits) = match self.tree.node(root).dec() {
            Some(d) => (d.cands.len(), d.logits.clone()),
            None => return Err("the root is no decision".to_owned()),
        };
        let g: Vec<f32> = (0..k).map(|_| gumbel(rng) * self.cfg.gumbel_scale).collect();
        let m = self.cfg.max_considered.min(k).min(budget.max(1)).max(1);
        let mut order: Vec<usize> = (0..k).collect();
        order.sort_by(|a, b| (g[*b] + logits[*b]).total_cmp(&(g[*a] + logits[*a])).then(a.cmp(b)));
        let mut remaining: Vec<usize> = order.into_iter().take(m).collect();
        let plan = halving_plan(budget, m);
        let mut used = 0usize;
        let mut stop = false;
        let mut sims = 0usize;
        let mut fbs: Vec<FbStat> = vec![FbStat::default(); k];
        let root_actor = self.tree.node(root).dec().map_or(0, |d| d.actor);
        crate::eval::set_own_seat((self.cfg.fb > 0).then_some(root_actor));
        let over = |s: &Self, used: usize| used >= budget || s.cfg.max_time.is_some_and(|t| started.elapsed() >= t) || ti4_engine_search::driver::past_deadline();
        // Turn halving (`fakeopp_halving`): its own schedule over own-turn stages, its own pick.
        let halving = self.cfg.fakeopp.and_then(|f| f.halving);
        let mut halved: Option<Halved> = None;
        if let Some(h) = halving {
            let r = self.run_halving(h, budget, &g, std::mem::take(&mut remaining), started);
            used = r.used;
            sims = r.sims;
            stop = r.full;
            remaining = r.survivors.clone();
            halved = Some(r);
        }
        'phases: for (phase, &(_, per)) in plan.iter().enumerate() {
            if halving.is_some() {
                break;
            }
            for &a in &remaining.clone() {
                for _ in 0..per {
                    if over(self, used) {
                        break 'phases;
                    }
                    used += 1;
                    let _ = crate::eval::take_leaf_vec();
                    match self.simulate(Some(a)) {
                        Sim::Backed => {
                            sims += 1;
                            if self.cfg.fb > 0 {
                                if let Some((seat, c)) = crate::eval::take_leaf_vec().filter(|(seat, _)| *seat == root_actor) {
                                    let _ = seat;
                                    fbs[a].add(&c);
                                }
                            }
                        }
                        Sim::Dropped => {}
                        Sim::Full => {
                            stop = true;
                            break 'phases;
                        }
                    }
                }
            }
            if phase + 1 < plan.len() {
                let s = self.root_scores(&g);
                remaining.sort_by(|a, b| s[*b].total_cmp(&s[*a]).then(a.cmp(b)));
                remaining.truncate(remaining.len().div_ceil(2));
            }
        }
        // The plan's leftover, round-robin over the last phase's actions.
        let mut i = 0usize;
        while halving.is_none() && !stop && !over(self, used) && !remaining.is_empty() {
            let a = remaining[i % remaining.len()];
            i += 1;
            used += 1;
            let _ = crate::eval::take_leaf_vec();
            match self.simulate(Some(a)) {
                Sim::Backed => {
                    sims += 1;
                    if self.cfg.fb > 0 {
                        if let Some((_, c)) = crate::eval::take_leaf_vec().filter(|(seat, _)| *seat == root_actor) {
                            fbs[a].add(&c);
                        }
                    }
                }
                Sim::Dropped => {}
                Sim::Full => stop = true,
            }
        }
        crate::eval::set_own_seat(None);
        if stop {
            self.stats.full += 1;
        } else if used < budget {
            self.stats.timed_out += 1;
        }
        let d = self.tree.node(root).dec().ok_or("the root is no decision")?.clone();
        let s = self.root_scores(&g);
        let alive: Vec<usize> = remaining.iter().copied().filter(|a| !d.dead[*a]).collect();
        let pool = if alive.is_empty() { (0..k).filter(|a| !d.dead[*a]).collect::<Vec<_>>() } else { alive };
        let mut chosen = pool.iter().copied().max_by(|a, b| s[*a].total_cmp(&s[*b]).then(b.cmp(a))).unwrap_or(0);
        if self.cfg.fb > 0 && pool.len() > 1 {
            let second = pool.iter().copied().filter(|a| *a != chosen).max_by(|a, b| s[*a].total_cmp(&s[*b]).then(b.cmp(a)));
            if let Some(b) = second {
                chosen = fallback_pick(&fbs[chosen], &fbs[b], chosen, b, self.cfg.fb, self.cfg.fbz, self.cfg.fbtol, self.cfg.fbstart, self.cfg.fbopp);
            }
        }
        let actor = usize::from(d.actor) % SEATS;
        let (mut n, mut q) = self.child_stats(&d, actor);
        let prior = softmax(&d.logits);
        if let Some(h) = halved {
            // The halving's pick; visits = its lines per candidate, q = each candidate's mean at the last stage it took part in.
            if let Some(c) = h.chosen.filter(|c| !d.dead[*c]) {
                chosen = c;
            }
            n = h.lines;
            q = h.q;
            self.stats.fake.searches += 1;
        } else if self.cfg.fakeopp.is_some() {
            // The fake-opponent search decides by the best mean value over the visited candidates (ties: the higher prior).
            let best = (0..k).filter(|a| n[*a] > 0 && !d.dead[*a]).max_by(|a, b| q[*a].total_cmp(&q[*b]).then(prior[*a].total_cmp(&prior[*b])).then(b.cmp(a)));
            if let Some(best) = best {
                self.stats.fake.differs_from_halving += u64::from(best != chosen);
                chosen = best;
            }
            self.stats.fake.searches += 1;
        }
        let cq = completed_q_floor(&prior, &n, &q, d.v_hat[actor], self.cfg.rescale_q, self.cfg.qfloor);
        let max_n = n.iter().copied().max().unwrap_or(0);
        let policy = improved_policy(&d.logits, &cq, max_n, self.cfg.c_visit, self.cfg.c_scale);
        // `tcscale=`: the recorded target with its own c_scale; the policy above stays the play policy (kavg's pick).
        let (policy, play_policy) = match self.cfg.target_c_scale {
            Some(t) => (improved_policy(&d.logits, &cq, max_n, self.cfg.c_visit, t), Some(policy)),
            None => (policy, None),
        };
        let rn = self.tree.node(root);
        let mut root_value = [0.0f32; SEATS];
        for (s, x) in root_value.iter_mut().enumerate() {
            *x = rn.q(s).unwrap_or(0.25);
        }
        // The root's visit distribution: entropy (nats) and the same over ln(candidates).
        let total: u32 = n.iter().sum();
        if total > 0 {
            let h: f64 = n.iter().filter(|x| **x > 0).map(|x| {
                let p = f64::from(*x) / f64::from(total);
                -p * p.ln()
            }).sum();
            self.stats.root_entropy_mnats += (h * 1e3).round() as u64;
            if k > 1 {
                self.stats.root_entropy_norm_pm += (h / (k as f64).ln() * 1e3).round() as u64;
            }
        }
        self.stats.root_cands += k as u64;
        self.stats.depth_by[usize::from(!crate::round::is_major(d.kind))][usize::from(full)] = self.stats.depth;
        self.stats.searches += 1;
        self.stats.sims += sims as u64;
        self.stats.wall_ns += u64::try_from(started.elapsed().as_nanos()).unwrap_or(u64::MAX);
        if self.cfg.fakeopp.is_some() {
            let f = &mut self.stats.fake;
            f.sims += sims as u64;
            f.wall_ns += u64::try_from(started.elapsed().as_nanos()).unwrap_or(u64::MAX);
            f.evals += self.stats.evals + self.stats.minor_evals;
            f.nodes += self.tree.len() as u64;
            f.eval_ns += self.stats.eval_ns;
            f.engine_ns += self.stats.engine_ns;
            f.delegated += self.stats.delegated;
        }
        Ok(SearchResult {
            second: d.fused.as_ref().and_then(|f| f.second(chosen)),
            fused: d.fused.clone(),
            chosen,
            option: d.cands[chosen],
            pick: d.picks[chosen],
            actor: d.actor,
            kind: d.kind,
            cands: d.cands.clone(),
            policy,
            play_policy,
            prior,
            visits: n.clone(),
            q: (0..n.len()).map(|a| if n[a] > 0 { q[a] } else { f32::NAN }).collect(),
            root_value,
            sims,
            attempted: used,
            budget,
            full,
            stats: self.stats,
        })
    }
}

/// The outcome of a turn-halving search ([`Searcher::run_halving`]).
#[derive(Debug, Clone)]
struct Halved {
    chosen: Option<usize>,
    survivors: Vec<usize>,
    lines: Vec<u32>,
    q: Vec<f32>,
    used: usize,
    sims: usize,
    full: bool,
}

/// One line of a root candidate in turn halving: the seat's value at its last own-turn boundary (or at its end), the position there
/// (`None`: the line ended at the round's or the game's end and keeps its value), and the boundaries it has passed.
struct HLine {
    /// The line's value: at its last boundary, or (`fakeopp_halving_backup=mean`) the mean over its boundaries.
    v: f32,
    /// The sum of the values at its boundaries and their number (the mean backup).
    sum: f32,
    cnt: u32,
    end: Option<Position>,
    depth: u8,
}

impl HLine {
    /// Whether the line counts at stage `s`: it reached boundary `s`, or it ended before.
    fn at(&self, s: u8) -> bool {
        self.depth == s || (self.end.is_none() && self.depth <= s)
    }
}

/// A candidate's mean value over its lines that count at stage `s` (and their number).
fn stage_mean(ls: &[HLine], s: u8) -> Option<(f32, u32)> {
    let (mut sum, mut n) = (0.0f32, 0u32);
    for l in ls.iter().filter(|l| l.at(s)) {
        sum += l.v;
        n += 1;
    }
    (n > 0).then(|| (sum / n as f32, n))
}

/// The candidates kept per stage: `n_s = min(n_{s-1}, max(2, ceil(keep * n_{s-1})))`; a single candidate is not halved.
#[must_use]
pub fn halving_sizes(m: usize, depth: u8, keep: f32) -> Vec<usize> {
    let mut out = vec![m];
    for _ in 1..depth.max(1) {
        let prev = *out.last().unwrap_or(&m);
        if prev <= 1 {
            break;
        }
        let next = ((keep * prev as f32).ceil() as usize).clamp(2, prev);
        out.push(next);
    }
    out
}

impl Searcher<'_> {
    /// Sequential halving across own turns (`fakeopp_halving`, docs/MCTS_TURN_HALVING.md). Stage 0: `budget / stages` simulations
    /// spread evenly over the root candidates `surv` (Gumbel top-m, the normal search's order), each a turn-horizon simulation (the
    /// tree below the candidate covers the rest of the own turn; the line ends at the seat's next action menu, W5f value there). After
    /// every stage the candidates are ranked by `g + logit + sigma(completed q)` with q = the stage's mean value; those more than
    /// `margin` below the best mean are dropped, then the best `keep` share (at least 2) goes on. Stage s: every line of a survivor that
    /// reached boundary s-1 is extended by one own turn (the policy's argmax, fake opponents between), its value read again; the stage's
    /// leftover budget starts new lines (a stage-0 simulation and s extensions). Lines that ended (the round's or the game's end) keep
    /// their value. The pick: the best final-stage score (or mean value with `pick_value`), ties by the prior.
    fn run_halving(&mut self, h: crate::fakeopp::Halving, budget: usize, g: &[f32], mut surv: Vec<usize>, started: Instant) -> Halved {
        let root = self.tree.root;
        let (k, logits, actor, root_key, v_hat) = match self.tree.node(root).dec() {
            Some(d) => (d.cands.len(), d.logits.clone(), usize::from(d.actor) % SEATS, self.tree.node(root).key, d.v_hat[usize::from(d.actor) % SEATS]),
            None => return Halved { chosen: None, survivors: surv, lines: Vec::new(), q: Vec::new(), used: 0, sims: 0, full: false },
        };
        let prior = softmax(&logits);
        let sizes = halving_sizes(surv.len(), h.depth, h.keep);
        let stages = sizes.len();
        let mut lines: Vec<Vec<HLine>> = (0..k).map(|_| Vec::new()).collect();
        let mut q_last = vec![f32::NAN; k];
        let (mut used, mut sims, mut full) = (0usize, 0usize, false);
        let timed_out = |s: &Self| s.cfg.max_time.is_some_and(|t| started.elapsed() >= t) || ti4_engine_search::driver::past_deadline();
        let mut hs = [0u64; 9];
        hs[0] = 1;
        let mut stage0_best = None;
        let mut last_stage = 0u8;
        // Common random numbers (`crn`): the j-th line of every candidate extends with the same streams.
        let line_key = |a: usize, j: usize, s: usize| child_key(child_key(root_key, if h.crn { 0 } else { a }, 11), j, 16 + s as u64);
        for (stage, &size) in sizes.iter().enumerate() {
            let s = u8::try_from(stage).unwrap_or(u8::MAX);
            if stage > 0 {
                // Rank the survivors by the previous stage, drop by the margin, keep `size`.
                let scores = self.halving_scores(&surv, &lines, s - 1, g, &logits, &prior, v_hat);
                let best_mean = surv.iter().filter_map(|a| stage_mean(&lines[*a], s - 1)).map(|x| x.0).fold(f32::MIN, f32::max);
                surv.sort_by(|a, b| scores[*b].total_cmp(&scores[*a]).then(a.cmp(b)));
                if stage == 1 {
                    stage0_best = surv.first().copied();
                }
                if h.margin.is_finite() && !surv.is_empty() {
                    let before = surv.len();
                    let top = surv[0];
                    surv.retain(|a| *a == top || stage_mean(&lines[*a], s - 1).is_some_and(|m| m.0 >= best_mean - h.margin));
                    hs[5] += (before - surv.len()) as u64;
                }
                surv.truncate(size);
                if surv.len() <= 1 {
                    break;
                }
            }
            last_stage = s;
            hs[7] += 1;
            let stage_budget = budget / stages + if stage == 0 { budget % stages } else { 0 };
            let mut spent = 0usize;
            if stage == 0 {
                let per = (stage_budget / surv.len().max(1)).max(1);
                'st0: for &a in &surv.clone() {
                    for _ in 0..per {
                        if used >= budget || timed_out(self) {
                            break 'st0;
                        }
                        used += 1;
                        match self.stage0_line(a, actor) {
                            Ok(Some(l)) => {
                                sims += 1;
                                hs[1] += 1;
                                lines[a].push(l);
                            }
                            Ok(None) => {}
                            Err(()) => {
                                full = true;
                                break 'st0;
                            }
                        }
                    }
                }
            } else {
                // Extend every line that reached the previous boundary.
                'ext: for &a in &surv.clone() {
                    for j in 0..lines[a].len() {
                        if lines[a][j].depth != s - 1 || lines[a][j].end.is_none() {
                            hs[4] += u64::from(lines[a][j].end.is_none() && lines[a][j].depth == s - 1);
                            continue;
                        }
                        if spent >= stage_budget || used >= budget || timed_out(self) {
                            break 'ext;
                        }
                        used += 1;
                        spent += 1;
                        hs[2] += 1;
                        if !self.extend(&mut lines[a][j], actor, line_key(a, j, stage)) {
                            hs[8] += 1;
                        }
                    }
                }
                // The stage's leftover: new lines, round-robin over the survivors (a stage-0 simulation, then s extensions).
                let mut i = 0usize;
                let mut fails = 0usize;
                while spent < stage_budget && used < budget && !timed_out(self) && !full && fails < 2 * surv.len() {
                    let a = surv[i % surv.len()];
                    i += 1;
                    used += 1;
                    spent += 1;
                    let mut l = match self.stage0_line(a, actor) {
                        Ok(Some(l)) => l,
                        Ok(None) => {
                            fails += 1;
                            continue;
                        }
                        Err(()) => {
                            full = true;
                            break;
                        }
                    };
                    sims += 1;
                    hs[3] += 1;
                    let j = lines[a].len();
                    for t in 1..=stage {
                        if l.end.is_none() {
                            break;
                        }
                        used += 1;
                        spent += 1;
                        hs[2] += 1;
                        if !self.extend(&mut l, actor, line_key(a, j, t)) {
                            hs[8] += 1;
                        }
                    }
                    lines[a].push(l);
                }
            }
            for &a in &surv {
                if let Some(m) = stage_mean(&lines[a], s) {
                    q_last[a] = m.0;
                }
            }
            if full {
                break;
            }
        }
        // The pick among the last stage's survivors.
        let scores = self.halving_scores(&surv, &lines, last_stage, g, &logits, &prior, v_hat);
        let chosen = if h.pick_value {
            surv.iter().copied().filter(|a| !q_last[*a].is_nan()).max_by(|a, b| q_last[*a].total_cmp(&q_last[*b]).then(prior[*a].total_cmp(&prior[*b])).then(b.cmp(a)))
        } else {
            surv.iter().copied().max_by(|a, b| scores[*a].total_cmp(&scores[*b]).then(b.cmp(a)))
        };
        let chosen = chosen.or_else(|| surv.first().copied());
        hs[6] += u64::from(stage0_best.is_some() && chosen != stage0_best);
        for (i, x) in hs.iter().enumerate() {
            self.stats.fake.halv[i] += x;
        }
        let n_lines = lines.iter().map(|l| u32::try_from(l.len()).unwrap_or(u32::MAX)).collect();
        Halved { chosen, survivors: surv, lines: n_lines, q: q_last.iter().map(|x| if x.is_nan() { 0.0 } else { *x }).collect(), used, sims, full }
    }

    /// The halving score of the candidates in `surv` at stage `s`: `g + logit + sigma(completed q)` (the others: -inf).
    #[allow(clippy::too_many_arguments)]
    fn halving_scores(&self, surv: &[usize], lines: &[Vec<HLine>], s: u8, g: &[f32], logits: &[f32], prior: &[f32], v_hat: f32) -> Vec<f32> {
        let k = logits.len();
        let mut n = vec![0u32; k];
        let mut q = vec![0.0f32; k];
        for &a in surv {
            if let Some((m, c)) = stage_mean(&lines[a], s) {
                n[a] = c;
                q[a] = m;
            }
        }
        let cq = completed_q_floor(prior, &n, &q, v_hat, self.cfg.rescale_q, self.cfg.qfloor);
        let max_n = n.iter().copied().max().unwrap_or(0);
        (0..k).map(|a| if surv.contains(&a) { g[a] + logits[a] + crate::gumbel::sigma(cq[a], max_n, self.cfg.c_visit, self.cfg.c_scale) } else { f32::NEG_INFINITY }).collect()
    }

    /// A stage-0 line of root candidate `a`: one turn-horizon simulation. `Ok(None)`: dropped; `Err`: the node bound is reached.
    fn stage0_line(&mut self, a: usize, actor: usize) -> Result<Option<HLine>, ()> {
        self.capture = None;
        match self.simulate(Some(a)) {
            Sim::Backed => Ok(self.capture.take().map(|(v, end)| HLine { v: v[actor], sum: v[actor], cnt: 1, end, depth: 0 })),
            Sim::Dropped => Ok(None),
            Sim::Full => Err(()),
        }
    }

    /// Extend a line by one own turn from its boundary: the policy's argmax for the seat's questions, fake opponents, to the seat's
    /// next action menu (or the round's / game's end); its value there. False on an error (the line then ends with its old value).
    fn extend(&mut self, l: &mut HLine, actor: usize, key: u64) -> bool {
        let Some(pos) = l.end.take() else { return true };
        self.capture = None;
        match self.policy_leaf(&pos, key) {
            Ok((v, _)) => {
                let (v, end) = self.capture.take().unwrap_or((v, None));
                l.sum += v[actor];
                l.cnt += 1;
                l.v = if self.cfg.fakeopp.and_then(|f| f.halving).is_some_and(|h| h.mean_backup) { l.sum / l.cnt as f32 } else { v[actor] };
                l.end = end;
                l.depth += 1;
                true
            }
            Err(e) => {
                if self.first_error.is_none() {
                    self.first_error = Some(format!("halving extension: {e}"));
                }
                false
            }
        }
    }
}


/// Per root candidate: the leaf component vectors of the simulations through it (own-seat leaves only): count, sum and sum of squares per component.
#[derive(Debug, Clone, Copy, Default)]
struct FbStat {
    n: u32,
    sum: [f64; crate::eval::LEAF_COMPONENTS],
    sq: [f64; crate::eval::LEAF_COMPONENTS],
}

impl FbStat {
    fn add(&mut self, c: &[f32; crate::eval::LEAF_COMPONENTS]) {
        self.n += 1;
        for (i, x) in c.iter().enumerate() {
            self.sum[i] += f64::from(*x);
            self.sq[i] += f64::from(*x) * f64::from(*x);
        }
    }

    fn mean_var(&self, i: usize) -> (f64, f64) {
        let n = f64::from(self.n.max(1));
        let m = self.sum[i] / n;
        (m, (self.sq[i] / n - m * m).max(0.0))
    }
}

thread_local! {
    /// How often each comparison level decided the root pick of this thread's game: index 0 the leaf value (distinguishable: the usual pick), 1..=10 the
    /// fallback components (-E[T_10] .. -E[T_1]), 11 none decisive (the usual pick), 12 too few samples.
    static FB_COUNTS: std::cell::RefCell<[u64; 13]> = const { std::cell::RefCell::new([0; 13]) };
}

/// Take the fallback counters of this thread.
pub fn take_fb_counts() -> [u64; 13] {
    FB_COUNTS.with(|c| std::mem::take(&mut *c.borrow_mut()))
}

/// The own-seat fallback: `a` is the usual pick, `b` the runner-up. Components in order (leaf value, -E[T_10], -E[T_9], ...); the first that tells the two apart
/// (|gap| >= z x SE + tol) decides: the usual pick when it is the leaf value, else the better of the two by that component. None decisive: the usual pick.
#[allow(clippy::too_many_arguments)]
fn fallback_pick(sa: &FbStat, sb: &FbStat, a: usize, b: usize, levels: u8, z: f32, tol: f32, start: u8, opp: u8) -> usize {
    let bump = |i: usize| FB_COUNTS.with(|c| c.borrow_mut()[i] += 1);
    if sa.n < 2 || sb.n < 2 {
        bump(12);
        return a;
    }
    // The components in order: the leaf value, then the own time levels (opp 0) or the rivals' readings (1 rel, 2 lead, 3 both).
    let order: Vec<usize> = match opp {
        1 => std::iter::once(0).chain(21..=30).collect(),
        2 => vec![0, 31],
        3 => std::iter::once(0).chain([21, 31]).chain(22..=30).collect(),
        _ => (0..=10).collect(),
    };
    for (pos, &i) in order.iter().enumerate().take(usize::from(levels) + 1).skip(usize::from(start)) {
        let ((ma, va), (mb, vb)) = (sa.mean_var(i), sb.mean_var(i));
        let se = (va / f64::from(sa.n) + vb / f64::from(sb.n)).sqrt();
        let gap = ma - mb;
        if gap.abs() >= f64::from(z) * se + f64::from(tol) && gap != 0.0 {
            bump(pos);
            return if (pos == 0 && start == 0) || gap > 0.0 { a } else { b };
        }
    }
    bump(11);
    a
}
