//! The greedy bot (`docs/MCTS_GREEDY_VALUE.md`): at a tree question it applies every candidate option, plays on to the next tree question
//! (the rule bot answering the small asks, dice sampled from a stream seeded by the game: the same walk as the search's expansion), runs the
//! greedy net on that afterstate for all four seats, and picks the option whose expected gain beats the rivals' by the most.
//!
//! The expected gain of a seat in an afterstate = what it already gained on the way there (`vp_after - vp_now`, e.g. a scored objective)
//! plus the net's expected gain from the afterstate to the end of the round. Criterion: `mine - mean(rivals)` (default) or `mine - max(rivals)`.

use std::sync::Arc;

use ti4_engine_core::choice::Choice;
use ti4_engine_search::advance::{Halt, Rules, advance_to_tree_decision};
use ti4_engine_search::agent::RuleBotAgent;
use ti4_engine_search::chance::SearchRng;
use ti4_engine_search::{Position, determinize};
use ti4_mcts_features::encode::{self, Encoded, Encoder};
use ti4_mcts_features::npy;
use ti4_mcts_net::{GAIN_CLASSES, Net, Scratch, softmax};

use crate::canon::{MoveKey, candidates};
use crate::value::SEATS;

/// How the four expected gains become one score for the deciding seat.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Criterion {
    /// `mine - mean(rivals)`.
    Mean,
    /// `mine - max(rivals)`.
    Max,
    /// `mine` alone (ablation).
    Own,
    /// `mine - sum(rivals)` (three times the `Mean` score).
    Sum,
    /// A win-probability-like unit: the softmax over the four seats' expected gains at temperature `ctemp`, the seat's own share.
    Soft,
    /// `total - max(rivals' totals)` with total = standing at the root + gain (the current standings count).
    TotMax,
}

/// The settings of the greedy seat (the `greedy=PATH` key of an `mcts:` seat spec).
#[derive(Clone)]
pub struct GreedySpec {
    pub net: Arc<Net>,
    /// The first round the greedy net decides; earlier rounds are the seat's own behaviour (its search, or the rule bot with `early_rule`).
    pub from_round: u32,
    pub early_rule: bool,
    pub criterion: Criterion,
    /// The expected-gain value of the top class (5 or more).
    pub top_value: f32,
    /// At most this many candidates are evaluated (the first ones in option order after the filter; 0: all).
    pub max_cands: usize,
    /// Hook for a later hybrid (not used by default): a win net whose win probability (mine minus the rivals' mean, times `win_weight`
    /// in gain points) is added to the score. `win_weight` 0: off.
    pub win_net: Option<Arc<Net>>,
    pub win_weight: f32,
    /// Dice of an afterstate that stands before a roll are sampled `dice` times and the nets' outputs averaged (1: one sample).
    pub dice: usize,
    pub seed: u64,
    /// Diagnostics: at every greedy decision also ask the rule bot and the seat's own search (slow; counts the agreements).
    pub diag: bool,
    /// `leaf=greedy`: the major questions are searched with the greedy net as the leaf value (the round-deep search), see [`GreedyLeaf`]; the
    /// 1-ply chooser answers only the rest (the single steps of a movement).
    pub leaf_search: bool,
    /// Value added to the winner of a game that ends inside the search's round (the realised gain does not see the win).
    pub end_bonus: f32,
    /// Temperature (gain points) of [`Criterion::Soft`].
    pub ctemp: f32,
    /// Hybrid leaf (stage 2, `winw > 0`): both terms are divided by their typical spread before they are mixed.
    pub wscale: f32,
    pub gscale: f32,
    /// Use this net's own win head for the hybrid (one forward pass gives gain and win), instead of the seat's `net=` evaluator's.
    pub joint_win: bool,
    /// The horizon in rounds of the leaf (`hrounds=`): head 2 (next round) is added where the next round is still inside it.
    pub hrounds: u32,
}

impl std::fmt::Debug for GreedySpec {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "GreedySpec(from {}, {:?}, top {})", self.from_round, self.criterion, self.top_value)
    }
}

/// Counters of a greedy seat.
#[derive(Debug, Clone, Copy, Default)]
pub struct GreedyStats {
    pub decisions: u64,
    pub afterstates: u64,
    pub terminal: u64,
    pub failed: u64,
    pub secs: f64,
    /// Diagnostics (`diag=1`): decisions with 2+ candidates compared with the rule bot's pick and with the seat's search's pick.
    pub diag_n: u64,
    pub diag_rule: u64,
    pub diag_search: u64,
    pub diag_rule_search: u64,
    /// Hybrid leaf moments (GreedyLeaf): evaluations, sums of squares of the centred win term and of the centred gain term.
    pub leaf_n: f64,
    pub leaf_w2: f64,
    pub leaf_g2: f64,
}

/// The chooser (state: encoder buffers).
pub struct Greedy {
    pub spec: GreedySpec,
    enc: Encoder,
    buf: Encoded,
    scratch: Scratch,
    scratch_win: Scratch,
    pub stats: GreedyStats,
    /// The last forward pass's win probabilities and next-round expected gains (absolute seats), when the net has those heads.
    pub last_win: Option<[f32; SEATS]>,
    pub last_gain2: Option<[f32; SEATS]>,
    /// The last decision's scores (diagnostics: candidate option, score).
    pub last_scores: Vec<(usize, f32)>,
}

impl Greedy {
    #[must_use]
    pub fn new(spec: GreedySpec) -> Self {
        let enc = Encoder::with_version(spec.net.dims.feature_version).with_kinds(spec.net.dims.kinds);
        Self { spec, enc, buf: Encoded::default(), scratch: Scratch::default(), scratch_win: Scratch::default(), stats: GreedyStats::default(), last_win: None, last_gain2: None, last_scores: Vec::new() }
    }

    /// Expected gain per class distribution.
    #[must_use]
    pub fn expectation(&self, logits: &[f32]) -> f32 {
        let p = softmax(logits);
        let mut e = 0.0;
        for (k, pk) in p.iter().enumerate() {
            let v = if k + 1 == GAIN_CLASSES { self.spec.top_value } else { k as f32 };
            e += pk * v;
        }
        e
    }

    /// The net's expected further gain per absolute seat at the tree question `choice` of `pos` (and the win probability of the net if a
    /// win hook is set).
    pub(crate) fn evaluate(&mut self, pos: &Position, choice: &Choice) -> Option<([f32; SEATS], Option<[f32; SEATS]>)> {
        let seen = pos.seen()?;
        self.enc.encode_into(&seen, choice, &mut self.buf);
        let e = &mut self.buf;
        for v in e.sys.iter_mut().chain(e.seat.iter_mut()).chain(e.obj.iter_mut()).chain(e.glob.iter_mut()).chain(e.opt.iter_mut()) {
            *v = npy::f16_round(*v);
        }
        let out = self.spec.net.forward_value(&self.buf, &mut self.scratch);
        if out.gain.len() < SEATS * GAIN_CLASSES {
            return None;
        }
        let rel = encode::relative_seats(&seen, choice.actor);
        let mut abs = [0.0f32; SEATS];
        for (k, seat) in rel.iter().take(SEATS).enumerate() {
            abs[usize::from(seat.0) % SEATS] = self.expectation(&out.gain[k * GAIN_CLASSES..(k + 1) * GAIN_CLASSES]);
        }
        self.last_win = None;
        self.last_gain2 = None;
        if self.spec.joint_win && out.win.len() >= SEATS {
            let p = out.win_probs();
            let mut a = [0.0f32; SEATS];
            for (k, seat) in rel.iter().take(SEATS).enumerate() {
                a[usize::from(seat.0) % SEATS] = p.get(k).copied().unwrap_or(0.0);
            }
            self.last_win = Some(a);
        }
        if out.gain2.len() >= SEATS * GAIN_CLASSES {
            let mut a = [0.0f32; SEATS];
            for (k, seat) in rel.iter().take(SEATS).enumerate() {
                a[usize::from(seat.0) % SEATS] = self.expectation(&out.gain2[k * GAIN_CLASSES..(k + 1) * GAIN_CLASSES]);
            }
            self.last_gain2 = Some(a);
        }
        let win = self.spec.win_net.as_ref().filter(|_| self.spec.win_weight != 0.0).map(|w| {
            let o = w.forward_value(&self.buf, &mut self.scratch_win);
            let p = o.win_probs();
            let mut a = [0.0f32; SEATS];
            for (k, seat) in rel.iter().take(SEATS).enumerate() {
                a[usize::from(seat.0) % SEATS] = p.get(k).copied().unwrap_or(0.0);
            }
            a
        });
        Some((abs, win))
    }

    fn score(&self, gains: &[f32; SEATS], base: &[f32; SEATS], me: usize) -> f32 {
        let rivals = (0..SEATS).filter(|s| *s != me).map(|s| gains[s]);
        match self.spec.criterion {
            Criterion::Mean => gains[me] - rivals.sum::<f32>() / (SEATS - 1) as f32,
            Criterion::Max => gains[me] - rivals.fold(f32::NEG_INFINITY, f32::max),
            Criterion::Own => gains[me],
            Criterion::Sum => gains[me] - rivals.sum::<f32>(),
            Criterion::TotMax => (base[me] + gains[me]) - (0..SEATS).filter(|s| *s != me).map(|s| base[s] + gains[s]).fold(f32::NEG_INFINITY, f32::max),
            Criterion::Soft => {
                let t = self.spec.ctemp.max(1e-3);
                let m = gains.iter().copied().fold(f32::NEG_INFINITY, f32::max);
                let z: f32 = gains.iter().map(|g| ((g - m) / t).exp()).sum();
                ((gains[me] - m) / t).exp() / z
            }
        }
    }

    /// The best candidate (an option index) of the tree question `choice` at the real position `pos`; `None` if nothing could be evaluated.
    pub fn choose(&mut self, pos: &Position, choice: &Choice, lm: Option<(u8, MoveKey)>) -> Option<usize> {
        let started = std::time::Instant::now();
        let mut cands = candidates(pos, choice, lm);
        if cands.len() <= 1 {
            return cands.pop();
        }
        if self.spec.max_cands > 0 && cands.len() > self.spec.max_cands {
            cands.truncate(self.spec.max_cands);
        }
        let me = usize::from(choice.actor.0) % SEATS;
        let decisions = pos.decisions() as u64;
        let mut rng = SearchRng::at(self.spec.seed, &[decisions, me as u64, 0x6772_6479]);
        // The root: the hidden decks reshuffled as the seat sees them (the search's determinisation), so no rival's secret is read.
        let mut root = determinize(pos, choice.actor, &mut rng);
        if root.choice() != Some(choice) {
            root = pos.fork_search();
        }
        root.trim_ledger();
        let vp_now = root.vp();
        let mut base = [0.0f32; SEATS];
        for (s, b) in base.iter_mut().enumerate() {
            *b = f32::from(vp_now.get(s).copied().unwrap_or(0));
        }
        self.last_scores.clear();
        let mut best: Option<(usize, f32)> = None;
        for (ci, &c) in cands.iter().enumerate() {
            let Some(pick) = choice.pick(c) else { continue };
            let key = self.spec.seed ^ decisions.wrapping_mul(0x2545_f491_4f6c_dd1d) ^ ((ci as u64 + 1) << 40);
            let mut sums = [0.0f32; SEATS];
            let mut wsums = [0.0f32; SEATS];
            let mut used = 0usize;
            let mut have_win = false;
            let samples = self.spec.dice.max(1);
            for sample in 0..samples {
                let mut p = root.fork_search();
                if p.answer(pick).is_err() {
                    self.stats.failed += 1;
                    continue;
                }
                let mut delegate = RuleBotAgent { view: true, seed: Some(key), index: None };
                let mut drng = SearchRng::at(key, &[0x7365_676d, sample as u64]);
                let rules = Rules::default();
                let halt = loop {
                    match advance_to_tree_decision(&mut p, &mut delegate, &mut drng, &rules) {
                        Ok((Halt::Chance(req), _)) => {
                            let faces = drng.sample(&req);
                            if p.answer_chance(faces).is_err() {
                                break None;
                            }
                        }
                        Ok((h, _)) => break Some(h),
                        Err(_) => break None,
                    }
                };
                let vp_after = p.vp();
                let mut delta = [0.0f32; SEATS];
                for (s, d) in delta.iter_mut().enumerate() {
                    *d = f32::from(vp_after.get(s).copied().unwrap_or(0) - vp_now.get(s).copied().unwrap_or(0));
                }
                let further = match halt {
                    Some(Halt::Tree) => p.choice().cloned().and_then(|ch| self.evaluate(&p, &ch)),
                    Some(Halt::End) => {
                        self.stats.terminal += 1;
                        Some(([0.0; SEATS], None))
                    }
                    _ => None,
                };
                let Some((g, w)) = further else {
                    self.stats.failed += 1;
                    continue;
                };
                self.stats.afterstates += 1;
                for s in 0..SEATS {
                    sums[s] += delta[s] + g[s];
                }
                if let Some(w) = w {
                    have_win = true;
                    for s in 0..SEATS {
                        wsums[s] += w[s];
                    }
                }
                used += 1;
            }
            if used == 0 {
                continue;
            }
            let n = used as f32;
            let gains = sums.map(|v| v / n);
            let mut sc = self.score(&gains, &base, me);
            if have_win {
                let w = wsums.map(|v| v / n);
                sc += self.spec.win_weight * (w[me] - (0..SEATS).filter(|s| *s != me).map(|s| w[s]).sum::<f32>() / (SEATS - 1) as f32);
            }
            self.last_scores.push((c, sc));
            // Ties keep the lowest option index (strictly greater to replace).
            if best.is_none_or(|(_, b)| sc > b) {
                best = Some((c, sc));
            }
        }
        self.stats.decisions += 1;
        self.stats.secs += started.elapsed().as_secs_f64();
        best.map(|(c, _)| c)
    }
}

impl Greedy {
    /// The per-seat score vector (absolute seats) of a gain vector: each seat's own gain minus the mean (or max) of the other three; `own`: the gain.
    #[must_use]
    pub fn differential(&self, gains: &[f32; SEATS], base: &[f32; SEATS]) -> [f32; SEATS] {
        let mut v = [0.0; SEATS];
        for (s, x) in v.iter_mut().enumerate() {
            *x = self.score(gains, base, s);
        }
        v
    }
}

/// The greedy net as the leaf value of the Gumbel search (stage 2, `leaf=greedy`; use with `mode=round`, whose horizon is the end of the round).
///
/// Value of a position, absolute per seat: the gain differential (`Greedy::differential`) of `realised + remaining`, `realised = vp_now - vp_root`
/// (the points the line already scored) and `remaining` the greedy net's expected gain from the position to the end of the root's round. At a
/// position past the root's round (the horizon) and at a game end only `realised` counts (plus `end_bonus` to a winner). Priors: the policy
/// head of the seat's own `net=` evaluator when it has one, else uniform logits (the greedy net's own policy head is a stale copy of the
/// trunk's and is never used).
pub struct GreedyLeaf {
    pub greedy: Greedy,
    pub policy: Option<Box<dyn crate::eval::Evaluator>>,
    root_vp: Vec<i16>,
    root_round: u32,
}

impl GreedyLeaf {
    #[must_use]
    pub fn new(spec: GreedySpec, policy: Option<Box<dyn crate::eval::Evaluator>>) -> Self {
        Self { greedy: Greedy::new(spec), policy, root_vp: Vec::new(), root_round: 0 }
    }

    /// The leaf value (absolute): the gain differential alone, or with `winw` the hybrid
    /// `winw * (p_win - 1/4) / wscale + (1 - winw) * (differential - centre) / gscale` (both terms centred and divided by their typical spread:
    /// `wscale` for the win probabilities of the seat's net, `gscale` for the gain score; the centre of a softmax score is 1/4, of the others 0).
    fn mix(&mut self, gains: &[f32; SEATS], win: Option<&[f32; SEATS]>) -> [f32; SEATS] {
        let mut base = [0.0f32; SEATS];
        for (s, b) in base.iter_mut().enumerate() {
            *b = f32::from(self.root_vp.get(s).copied().unwrap_or(0));
        }
        let d = self.greedy.differential(gains, &base);
        let Some(w) = win else { return d };
        let a = self.greedy.spec.win_weight;
        let centre = if self.greedy.spec.criterion == Criterion::Soft { 0.25 } else { 0.0 };
        let (ws, gs) = (self.greedy.spec.wscale.max(1e-6), self.greedy.spec.gscale.max(1e-6));
        let mut v = [0.0f32; SEATS];
        for s in 0..SEATS {
            let (wt, gt) = (w[s] - 0.25, d[s] - centre);
            self.greedy.stats.leaf_n += 1.0;
            self.greedy.stats.leaf_w2 += f64::from(wt * wt);
            self.greedy.stats.leaf_g2 += f64::from(gt * gt);
            v[s] = a * wt / ws + (1.0 - a) * gt / gs;
        }
        v
    }

    fn realised(&self, pos: &Position) -> [f32; SEATS] {
        let vp = pos.vp();
        let mut g = [0.0f32; SEATS];
        for (s, x) in g.iter_mut().enumerate() {
            *x = f32::from(vp.get(s).copied().unwrap_or(0) - self.root_vp.get(s).copied().unwrap_or(0));
        }
        g
    }
}

impl crate::eval::Evaluator for GreedyLeaf {
    fn evaluate(&mut self, pos: &Position, choice: &Choice, candidates: &[usize], key: u64) -> Result<crate::eval::Evaluation, String> {
        let hybrid = self.greedy.spec.win_weight > 0.0;
        let joint = self.greedy.spec.joint_win;
        let actor = usize::from(choice.actor.0) % SEATS;
        let (logits, mut win) = match self.policy.as_mut() {
            Some(p) if hybrid && !joint => {
                // One forward pass of the seat's net gives the priors and the win head.
                let e = p.evaluate(pos, choice, candidates, key)?;
                (e.logits, Some(crate::value::to_absolute(&e.value, actor)))
            }
            Some(p) => (p.policy(pos, choice, candidates, key)?, None),
            None => (vec![0.0; candidates.len()], None),
        };
        let mut gains = self.realised(pos);
        let left = i64::from(self.greedy.spec.hrounds.max(1)) - i64::from(pos.round()) + i64::from(self.root_round);
        if left >= 1
            && let Some((rest, _)) = self.greedy.evaluate(pos, choice)
        {
            for s in 0..SEATS {
                gains[s] += rest[s];
            }
            if left >= 2
                && let Some(g2) = self.greedy.last_gain2
            {
                for s in 0..SEATS {
                    gains[s] += g2[s];
                }
            }
            if hybrid && joint {
                win = self.greedy.last_win;
            }
        } else if hybrid && joint {
            // Past the horizon: the win head still reads the position (one pass, no gain used).
            if self.greedy.evaluate(pos, choice).is_some() {
                win = self.greedy.last_win;
            }
        }
        let abs = self.mix(&gains, win.as_ref());
        Ok(crate::eval::Evaluation { logits, value: crate::value::to_relative(&abs, actor) })
    }

    fn begin_search(&mut self, root: &Position) {
        self.root_vp = root.vp();
        self.root_round = root.round();
    }

    fn terminal_value(&mut self, pos: &Position) -> Option<crate::value::Value> {
        let mut gains = self.realised(pos);
        if let Some(w) = pos.outcome().winner.filter(|w| *w < SEATS) {
            gains[w] += self.greedy.spec.end_bonus;
        }
        let win = self.greedy.spec.win_weight > 0.0;
        let outcome = crate::value::outcome_value(&pos.outcome());
        Some(self.mix(&gains, win.then_some(&outcome)))
    }

    fn policy(&mut self, pos: &Position, choice: &Choice, candidates: &[usize], key: u64) -> Result<Vec<f32>, String> {
        match self.policy.as_mut() {
            Some(p) => p.policy(pos, choice, candidates, key),
            None => Ok(vec![0.0; candidates.len()]),
        }
    }

    fn name(&self) -> String {
        "greedy-leaf".to_owned()
    }
}
