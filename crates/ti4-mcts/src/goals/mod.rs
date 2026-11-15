//! Goal heads (`docs/MCTS_GOALBOTS.md`): "weird bots" for the diversity of the opponent mix. A head is a hand-coded goal (planets under
//! control, units on Mecatol, enemy home systems, ...) in ONE file implementing [`GoalHead`], registered with one line in [`head`].
//!
//! A seat with a goal is `goal(HEAD,gp=0.5,gfrom=2|3,...):INNER` where INNER is ANY existing seat spec (`rule`, `mcts:...` with any net or
//! budget, a greedy seat, another `goal(...)`): the normal seat wrapped in a [`GoalAgent`] (a `SeatAgent`, the same wrapping pattern as `prodplan::ProdAgent`): at a question of a kind the
//! head covers, with probability `gp` (a deterministic draw from game seed, `gseed` and the decision index: a replay is exact) the
//! agent compares the candidates by a LOOKAHEAD and takes the best for the goal; every other question goes to the inner agent unchanged.
//! Without a goal key nothing is wrapped: a build with no goal key plays as before.
//!
//! The lookahead of a candidate (see [`lookahead`]): the position is determinised for the seat (the unseen decks drawn anew, as the
//! search's root), forked, the candidate answered, then played on with the rule bot answering EVERY question (the seat's own moves, the
//! invasion, production, the other seats' replies) and sampled dice, until the action is over: the first question of the kinds Menu,
//! Closing, Draft, Score or Imperial (the next turn, a status step) or the end of the game. There the head's `goal_value` of the seat is
//! read (mean over `gs` samples with common random numbers across the candidates), plus the head's `score_option`.
//! `gw > 0` instead (or also) adds the goal as a bonus to the seat's own value component in the search ([`GoalEvaluator`]): the mixed
//! value of the plan, search base only.

pub mod common;
pub mod home_invasion;
pub mod land_grab;
pub mod starve;
pub mod doom;
pub mod explorer;
pub mod factory;
pub mod frontline_pds;
pub mod leech;
pub mod raider;
pub mod swarm;
pub mod techrush;
pub mod warsun;
pub mod mecatol_camper;

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Instant;

use ti4_engine_core::Seat;
use ti4_engine_core::choice::Choice;
use ti4_engine_core::seen::Seen;
use ti4_engine_search::advance::{Halt, Rules, advance_to_tree_decision, default_tree};
use ti4_engine_search::agent::{Answer, Applied, Decision, RuleBotAgent, SeatAgent};
use ti4_engine_search::chance::SearchRng;
use ti4_engine_search::{Position, determinize};
use ti4_mcts_features::kind::{TreeKind, tree_kind_of};

use crate::canon::candidates;
use crate::eval::{Evaluation, Evaluator};

/// A goal head: one file, one registry line.
pub trait GoalHead: Send + Sync {
    /// The registry name (`goal=NAME`).
    fn name(&self) -> &'static str;

    /// The tree kinds the goal drives (default: the activation of a system).
    fn covers(&self, kind: TreeKind) -> bool {
        kind == TreeKind::Activate
    }

    /// How good `seat`'s position is for the goal (higher is better); read at the end of a lookahead and at the end of the game.
    fn goal_value(&self, seen: &Seen<'_>, seat: Seat) -> f32;

    /// A typical size of `goal_value` (the bonus `gw * goal_value / scale` of the mixed value).
    fn scale(&self) -> f32 {
        10.0
    }

    /// An extra score of option `option` of `choice` (added to the lookahead's goal value; default 0).
    fn score_option(&self, _pos: &Position, _choice: &Choice, _option: usize, _seat: Seat) -> f32 {
        0.0
    }

    /// Head-specific numbers of a seat (the result lines: per round and at the end), e.g. planets controlled.
    fn metrics(&self, _seen: &Seen<'_>, _seat: Seat) -> Vec<(&'static str, f64)> {
        Vec::new()
    }
}

/// The registry: one line per head.
#[must_use]
pub fn head(name: &str) -> Option<Arc<dyn GoalHead>> {
    match name {
        "land_grab" => Some(Arc::new(land_grab::LandGrab)),
        "starve" => Some(Arc::new(starve::Starve)),
        "doom" => Some(Arc::new(doom::Doom)),
        "explorer" => Some(Arc::new(explorer::Explorer)),
        "factory" => Some(Arc::new(factory::Factory)),
        "frontline_pds" => Some(Arc::new(frontline_pds::FrontlinePds)),
        "leech" => Some(Arc::new(leech::Leech)),
        "raider" => Some(Arc::new(raider::Raider)),
        "swarm" => Some(Arc::new(swarm::Swarm)),
        "techrush" => Some(Arc::new(techrush::TechRush)),
        "warsun" => Some(Arc::new(warsun::WarSun)),
        "home_invasion" => Some(Arc::new(home_invasion::HomeInvasion)),
        "mecatol_camper" => Some(Arc::new(mecatol_camper::MecatolCamper)),
        _ => None,
    }
}

/// The registered names.
pub const NAMES: &[&str] = &["land_grab", "starve", "doom", "explorer", "factory", "frontline_pds", "leech", "raider", "swarm", "techrush", "warsun", "home_invasion", "mecatol_camper"];

/// A seat's goal settings.
#[derive(Clone)]
pub struct GoalSpec {
    pub head: Arc<dyn GoalHead>,
    /// The share of the covered questions the goal drives.
    pub gp: f64,
    /// Seed of the deterministic draws and the lookahead's dice.
    pub gseed: u64,
    /// The goal as a bonus to the search's value (0: off; search base only).
    pub gw: f32,
    /// Lookahead samples per candidate (dice, hidden decks).
    pub samples: usize,
    /// Kinds driven, when not the head's default.
    pub kinds: Option<Vec<TreeKind>>,
    /// The first round in which the goal may drive a decision (`gfrom=2` or `gfrom=2|3`: a deterministic per-game draw); 1..=4.
    pub from: Vec<u32>,
    /// The first round in which the goal is off again (`guntil=6` or `guntil=5|6|7`: a per-game draw); 4..=8.
    pub until: Vec<u32>,
    /// The goal is off from the first decision at which some seat has this many victory points (`ghand=8`; 0: never).
    pub hand_vp: i16,
}

impl std::fmt::Debug for GoalSpec {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "GoalSpec({} gp {} gw {} from {:?})", self.head.name(), self.gp, self.gw, self.from)
    }
}

impl GoalSpec {
    fn covers(&self, kind: TreeKind) -> bool {
        self.kinds.as_ref().map_or_else(|| self.head.covers(kind), |k| k.contains(&kind))
    }
}

/// The seat-spec keys of a goal seat, parsed by [`GoalSeat::parse`] (`HEAD` first, then `gp`, `gseed`, `gw`, `gs`, `gk`, `gfrom`, `guntil`, `ghand`).
#[derive(Default)]
pub struct GoalBuilder {
    name: Option<String>,
    gp: Option<f64>,
    gseed: u64,
    gw: f32,
    samples: Option<usize>,
    kinds: Option<Vec<TreeKind>>,
    from: Option<Vec<u32>>,
    until: Option<Vec<u32>>,
    hand_vp: Option<i16>,
}

impl GoalBuilder {
    /// # Errors
    /// An unknown head or key, or a bad value.
    pub fn set(&mut self, k: &str, v: &str) -> Result<(), String> {
        let bad = |e: &dyn std::fmt::Display| format!("{k}={v}: {e}");
        match k {
            "goal" => {
                head(v).ok_or_else(|| format!("goal={v}: unknown head (have {NAMES:?})"))?;
                self.name = Some(v.to_owned());
            }
            "gp" => self.gp = Some(v.parse().map_err(|e| bad(&e))?),
            "gseed" => self.gseed = v.parse().map_err(|e| bad(&e))?,
            "gw" => self.gw = v.parse().map_err(|e| bad(&e))?,
            "gs" => self.samples = Some(v.parse().map_err(|e| bad(&e))?),
            "gfrom" => {
                let mut r = Vec::new();
                for n in v.split('|') {
                    let n: u32 = n.parse().map_err(|e| bad(&e))?;
                    if !(1..=4).contains(&n) {
                        return Err(format!("gfrom={v}: rounds 1 to 4"));
                    }
                    r.push(n);
                }
                self.from = Some(r);
            }
            "guntil" => {
                let mut r = Vec::new();
                for n in v.split('|') {
                    let n: u32 = n.parse().map_err(|e| bad(&e))?;
                    if !(4..=8).contains(&n) {
                        return Err(format!("guntil={v}: rounds 4 to 8"));
                    }
                    r.push(n);
                }
                self.until = Some(r);
            }
            "ghand" => self.hand_vp = Some(v.parse().map_err(|e| bad(&e))?),
            "gk" => {
                let mut ks = Vec::new();
                for n in v.split('+') {
                    ks.push(TreeKind::ALL.iter().copied().find(|k| k.name() == n).ok_or_else(|| format!("gk={v}: unknown kind {n}"))?);
                }
                self.kinds = Some(ks);
            }
            _ => return Err(format!("unknown goal key {k}")),
        }
        Ok(())
    }

    /// The spec, or `None` when no `goal=` was given (the other goal keys then are an error).
    ///
    /// # Errors
    /// Goal keys without `goal=`.
    pub fn finish(self) -> Result<Option<GoalSpec>, String> {
        let Some(name) = self.name else {
            if self.gp.is_some() || self.gw != 0.0 || self.samples.is_some() || self.kinds.is_some() || self.from.is_some() || self.until.is_some() || self.hand_vp.is_some() {
                return Err("goal keys (gp, gw, gs, gk, base) need goal=NAME".to_owned());
            }
            return Ok(None);
        };
        let head = head(&name).ok_or("unknown head")?;
        Ok(Some(GoalSpec { head, gp: self.gp.unwrap_or(0.5), gseed: self.gseed, gw: self.gw, samples: self.samples.unwrap_or(2).max(1), kinds: self.kinds, from: self.from.unwrap_or_else(|| vec![2]), until: self.until.unwrap_or_else(|| vec![6]), hand_vp: self.hand_vp.unwrap_or(8) }))
    }
}

/// A goal wrapper around another seat spec: `goal(HEAD,gp=..,gfrom=..,...):INNER`.
#[derive(Debug, Clone)]
pub struct GoalSeat {
    pub spec: GoalSpec,
    pub inner: crate::seats::SeatSpec,
}

impl GoalSeat {
    /// # Errors
    /// A malformed wrapper, an unknown head or key, or the inner spec's own error.
    pub fn parse(text: &str, inner: impl FnOnce(&str) -> Result<crate::seats::SeatSpec, String>) -> Result<Self, String> {
        let body = text.strip_prefix("goal(").ok_or("goal(HEAD,KEY=VALUE,...):SEAT")?;
        let (params, rest) = body.split_once("):").ok_or_else(|| format!("seat {text}: want goal(HEAD,KEY=VALUE,...):SEAT"))?;
        let mut b = GoalBuilder::default();
        let mut parts = params.split(',').filter(|p| !p.is_empty());
        b.set("goal", parts.next().ok_or_else(|| format!("seat {text}: no head"))?).map_err(|e| format!("seat {text}: {e}"))?;
        for part in parts {
            let (k, v) = part.split_once('=').ok_or_else(|| format!("seat {text}: {part} is not KEY=VALUE"))?;
            b.set(k, v).map_err(|e| format!("seat {text}: {e}"))?;
        }
        let spec = b.finish()?.ok_or("no goal")?;
        Ok(Self { spec, inner: inner(rest)? })
    }
}

/// What a goal seat did in one game.
#[derive(Debug, Clone, Default)]
pub struct GoalReport {
    pub head: String,
    pub seat: u8,
    /// The round the goal started (`gfrom`, drawn per game).
    pub from: u32,
    /// The round the goal ended (`guntil`, drawn per game).
    pub until: u32,
    /// Control was handed back to the base seat: the round (0: never), why (`round` or `vp`), and the goal value and metrics then.
    pub handback_round: u32,
    pub handback_why: &'static str,
    pub handback_value: f32,
    pub handback_metrics: Vec<(String, f64)>,
    /// Questions of a covered kind with 2+ candidates.
    pub covered: u64,
    /// Of those, decided by the goal (the draw below `gp`, a lookahead found a difference).
    pub goal_decisions: u64,
    /// The goal's pick was not the rule bot's answer to the same question.
    pub differs_from_rule: u64,
    /// Drawn for the goal but all candidates tied: the inner agent decided.
    pub ties: u64,
    /// Lookaheads that failed (the inner agent decided).
    pub fails: u64,
    pub error_sample: Option<String>,
    pub secs: f64,
    /// The head's goal value and metrics of the seat at the end of the game.
    pub end_value: f32,
    pub end_metrics: Vec<(String, f64)>,
}

/// Shared with the caller (the driver owns the agent).
pub type SharedReport = Rc<RefCell<GoalReport>>;

/// The seat's agent with the goal wrapped around `inner`.
pub struct GoalAgent {
    spec: GoalSpec,
    game: u64,
    /// The round the goal starts (drawn from the spec's `gfrom` list by the game seed).
    from: u32,
    /// The round the goal ends (drawn from `guntil`).
    until: u32,
    inner: Box<dyn SeatAgent>,
    rule: RuleBotAgent,
    pub report: SharedReport,
}

/// Wrap `inner` (a search seat or the rule bot) with the goal; the second value is the report handle.
#[must_use]
pub fn wrap(spec: &GoalSpec, game: u64, seat: u8, inner: Box<dyn SeatAgent>) -> (Box<dyn SeatAgent>, SharedReport) {
    let from = spec.from[(mix(&[spec.gseed, game, 0x6672_6f6d]) % spec.from.len() as u64) as usize];
    let until = spec.until[(mix(&[spec.gseed, game, 0x756e_7469]) % spec.until.len() as u64) as usize];
    let report = Rc::new(RefCell::new(GoalReport { head: spec.head.name().to_owned(), seat, from, until, ..GoalReport::default() }));
    (Box::new(GoalAgent { spec: spec.clone(), game, from, until, inner, rule: RuleBotAgent::seeing(), report: Rc::clone(&report) }), report)
}

/// Fill in the end-of-game values of a seat's report.
pub fn finish(report: &SharedReport, pos: &Position) {
    let mut r = report.borrow_mut();
    let Some(head) = head(&r.head) else { return };
    let (seen, seat) = (pos.seen_for(Seat(r.seat)), Seat(r.seat));
    r.end_value = head.goal_value(&seen, seat);
    r.end_metrics = head.metrics(&seen, seat).into_iter().map(|(n, v)| (n.to_owned(), v)).collect();
}

fn mix(words: &[u64]) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325_u64;
    for w in words {
        h = (h ^ w).wrapping_mul(0x0100_0000_01b3).rotate_left(29);
        h ^= h >> 31;
    }
    h
}

/// The first question after the action: the next turn, a closing, a draft or a status step.
fn action_over(_pos: &Position, choice: &Choice) -> bool {
    matches!(tree_kind_of(choice), Some(TreeKind::Menu | TreeKind::Closing | TreeKind::Draft | TreeKind::Score | TreeKind::Imperial))
}

fn no_chance_node(_: &ti4_chance::Request) -> bool {
    false
}

/// The lookahead value of answering option `option` of `choice` at `root` for `seat`: the head's goal value where the action is over.
///
/// # Errors
/// A refused answer or a failed position.
pub fn lookahead(head: &dyn GoalHead, root: &Position, choice: &Choice, option: usize, seat: Seat, key: u64) -> Result<f32, String> {
    let pick = choice.pick(option).ok_or("no pick")?;
    let mut p = root.fork_search();
    p.answer(pick).map_err(|e| e.to_string())?;
    let mut delegate = RuleBotAgent { view: true, seed: Some(key), index: None };
    let mut rng = SearchRng::at(key, &[0x676f_616c]);
    let rules = Rules { tree: action_over, chance_node: no_chance_node, skip_single: false, max_answers: 20_000 };
    let (halt, _) = advance_to_tree_decision(&mut p, &mut delegate, &mut rng, &rules).map_err(|e| e.to_string())?;
    let _ = matches!(halt, Halt::End);
    Ok(head.goal_value(&p.seen_for(seat), seat))
}

impl GoalAgent {
    /// The goal's answer (option index) to a covered question, `Ok(None)` when every candidate ties.
    fn goal_pick(&mut self, pos: &Position, choice: &Choice, cands: &[usize]) -> Result<Option<usize>, String> {
        let seat = choice.actor;
        let dec = pos.decisions() as u64;
        let mut rng = SearchRng::at(self.spec.gseed ^ self.game, &[dec, u64::from(seat.0), 0x726f_6f74]);
        let mut root = determinize(pos, seat, &mut rng);
        if root.choice() != Some(choice) {
            root = pos.fork_search();
        }
        root.trim_ledger();
        let mut scores = Vec::with_capacity(cands.len());
        for &c in cands {
            let mut sum = 0.0;
            for s in 0..self.spec.samples {
                // Common random numbers: the same key for every candidate's sample `s`.
                sum += lookahead(self.spec.head.as_ref(), &root, choice, c, seat, mix(&[self.spec.gseed, self.game, dec, s as u64]))?;
            }
            scores.push(sum / self.spec.samples as f32 + self.spec.head.score_option(pos, choice, c, seat));
        }
        let best = scores.iter().copied().fold(f32::MIN, f32::max);
        let worst = scores.iter().copied().fold(f32::MAX, f32::min);
        if best - worst < 1e-4 {
            return Ok(None);
        }
        let top: Vec<usize> = cands.iter().zip(&scores).filter(|(_, s)| **s >= best - 1e-4).map(|(c, _)| *c).collect();
        // Ties among the best: the rule bot's own answer if it is one of them, else the first.
        let rule_opt = self.rule.decide(pos, choice).ok().and_then(|d| pos.resolve(&d.answer)).and_then(|p| (0..choice.opts.len()).find(|i| choice.pick(*i) == Some(p)));
        let pick = rule_opt.filter(|o| top.contains(o)).unwrap_or(top[0]);
        if rule_opt != Some(pick) {
            self.report.borrow_mut().differs_from_rule += 1;
        }
        Ok(Some(pick))
    }
}

impl GoalAgent {
    /// Whether the goal may drive now: inside `[gfrom, guntil)` and no seat at `ghand` points (else control is handed back for good;
    /// the first time is recorded with the goal value then).
    fn active(&mut self, pos: &Position, seat: Seat) -> bool {
        let round = pos.round();
        if round < self.from {
            return false;
        }
        if self.report.borrow().handback_round != 0 {
            return false;
        }
        let why = if round >= self.until {
            "round"
        } else if self.spec.hand_vp > 0 && pos.vp().iter().any(|v| *v >= self.spec.hand_vp) {
            "vp"
        } else {
            return true;
        };
        let seen = pos.seen_for(seat);
        let mut r = self.report.borrow_mut();
        r.handback_round = round;
        r.handback_why = why;
        r.handback_value = self.spec.head.goal_value(&seen, seat);
        r.handback_metrics = self.spec.head.metrics(&seen, seat).into_iter().map(|(n, v)| (n.to_owned(), v)).collect();
        false
    }
}

impl SeatAgent for GoalAgent {
    fn decide(&mut self, pos: &Position, choice: &Choice) -> Result<Decision, String> {
        let active = self.active(pos, choice.actor);
        if let Some(kind) = tree_kind_of(choice)
            && self.spec.covers(kind)
            && active
            && default_tree(pos, choice)
        {
            let cands = candidates(pos, choice, None);
            if cands.len() >= 2 {
                self.report.borrow_mut().covered += 1;
                let draw = (mix(&[self.spec.gseed, self.game, pos.decisions() as u64, u64::from(choice.actor.0), 0x6770]) >> 11) as f64 / (1u64 << 53) as f64;
                if draw < self.spec.gp {
                    let t = Instant::now();
                    let r = self.goal_pick(pos, choice, &cands);
                    let mut rep = self.report.borrow_mut();
                    rep.secs += t.elapsed().as_secs_f64();
                    match r {
                        Ok(Some(o)) => {
                            rep.goal_decisions += 1;
                            drop(rep);
                            let pick = choice.pick(o).ok_or("the goal's option has no pick")?;
                            return Ok(Answer::Pick(pick).into());
                        }
                        Ok(None) => rep.ties += 1,
                        Err(e) => {
                            rep.fails += 1;
                            rep.error_sample.get_or_insert(e);
                        }
                    }
                }
            }
        }
        self.inner.decide(pos, choice)
    }

    fn observe(&mut self, pos: &Position, applied: &Applied) {
        self.inner.observe(pos, applied);
    }
}

/// The search's evaluator with the goal as a bonus to the seat's own value component (`gw`).
pub struct GoalEvaluator {
    pub inner: Box<dyn Evaluator>,
    pub head: Arc<dyn GoalHead>,
    pub gw: f32,
    pub seat: u8,
}

impl Evaluator for GoalEvaluator {
    fn evaluate(&mut self, pos: &Position, choice: &Choice, candidates: &[usize], key: u64) -> Result<Evaluation, String> {
        let mut e = self.inner.evaluate(pos, choice, candidates, key)?;
        // Actor-relative: component k is seat (actor + k) % 4; only our own seat gets the bonus (the opponents are not goal bots).
        let k = (usize::from(self.seat) + crate::value::SEATS - usize::from(choice.actor.0)) % crate::value::SEATS;
        e.value[k] += self.gw * self.head.goal_value(&pos.seen_for(Seat(self.seat)), Seat(self.seat)) / self.head.scale();
        Ok(e)
    }

    fn evaluate_fused(&mut self, pos: &Position, choice: &Choice, fused: &crate::fuse::Fused, key: u64) -> Result<Evaluation, String> {
        let mut e = self.inner.evaluate_fused(pos, choice, fused, key)?;
        let k = (usize::from(self.seat) + crate::value::SEATS - usize::from(choice.actor.0)) % crate::value::SEATS;
        e.value[k] += self.gw * self.head.goal_value(&pos.seen_for(Seat(self.seat)), Seat(self.seat)) / self.head.scale();
        Ok(e)
    }

    fn name(&self) -> String {
        format!("{}+goal:{}", self.inner.name(), self.head.name())
    }
}

/// `eval` wrapped with the goal bonus when the spec has `gw > 0`.
#[must_use]
pub fn wrap_eval(goal: Option<&GoalSpec>, seat: u8, eval: Box<dyn Evaluator>) -> Box<dyn Evaluator> {
    match goal {
        Some(g) if g.gw > 0.0 => Box::new(GoalEvaluator { inner: eval, head: Arc::clone(&g.head), gw: g.gw, seat }),
        _ => eval,
    }
}

// ---------------------------------------------------------------------------------------------------------------------------------
// The monitor: the head's metrics of every seat at the start of each round and at the end (`--goal-monitor NAME`).
// ---------------------------------------------------------------------------------------------------------------------------------

static MONITOR: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

/// Choose the head whose metrics every table game records for all four seats (None: off).
///
/// # Errors
/// An unknown head.
pub fn set_monitor(name: Option<&str>) -> Result<(), String> {
    if let Some(n) = name {
        head(n).ok_or_else(|| format!("--goal-monitor {n}: unknown head"))?;
    }
    *MONITOR.lock().expect("monitor lock") = name.map(str::to_owned);
    Ok(())
}

/// The monitor's head, if set.
#[must_use]
pub fn monitor() -> Option<Arc<dyn GoalHead>> {
    MONITOR.lock().expect("monitor lock").as_deref().and_then(head)
}

/// One sample of the monitor: per seat `(goal value, metrics)`.
pub type Sample = Vec<(f32, Vec<(&'static str, f64)>)>;

/// The monitor's sample of a position.
#[must_use]
pub fn sample(head: &dyn GoalHead, pos: &Position) -> Sample {
    (0..pos.table().seats.len()).map(|s| {
        let seat = Seat(u8::try_from(s).unwrap_or(0));
        let seen = pos.seen_for(seat);
        (head.goal_value(&seen, seat), head.metrics(&seen, seat))
    }).collect()
}

/// The recorder of the monitor: a sample at the first decision of every round.
#[derive(Default)]
pub struct Monitor {
    last_round: u32,
    pub rounds: Vec<(u32, Sample)>,
    /// The sample of the final position.
    pub end: Sample,
}

/// What a table game records of the monitor.
pub type MonitorLog = Monitor;

impl Monitor {
    pub fn note(&mut self, head: &dyn GoalHead, pos: &Position) {
        let r = pos.round();
        if r != self.last_round {
            self.last_round = r;
            self.rounds.push((r, sample(head, pos)));
        }
    }
}

/// The result-line form of a goal seat's counters.
#[must_use]
pub fn report_json(r: &GoalReport) -> serde_json::Value {
    serde_json::json!({
        "head": r.head, "seat": r.seat, "from": r.from, "until": r.until, "handback_round": r.handback_round, "handback_why": r.handback_why, "handback_value": r.handback_value,
        "handback_metrics": r.handback_metrics.iter().map(|(n, v)| (n.clone(), *v)).collect::<std::collections::BTreeMap<_, _>>(), "covered": r.covered, "goal_decisions": r.goal_decisions, "differs_from_rule": r.differs_from_rule,
        "ties": r.ties, "fails": r.fails, "error": r.error_sample, "secs": r.secs, "end_value": r.end_value,
        "end_metrics": r.end_metrics.iter().map(|(n, v)| (n.clone(), *v)).collect::<std::collections::BTreeMap<_, _>>(),
    })
}

fn sample_json(s: &Sample) -> serde_json::Value {
    serde_json::json!(s.iter().map(|(g, m)| {
        let mut o: std::collections::BTreeMap<&str, f64> = m.iter().map(|(n, v)| (*n, *v)).collect();
        o.insert("goal", f64::from(*g));
        o
    }).collect::<Vec<_>>())
}

/// The result-line form of the monitor: `rounds` (`[round, per-seat numbers]` at the first decision of each round) and `end`.
#[must_use]
pub fn monitor_json(m: &Monitor) -> serde_json::Value {
    serde_json::json!({"rounds": m.rounds.iter().map(|(r, s)| serde_json::json!([r, sample_json(s)])).collect::<Vec<_>>(), "end": sample_json(&m.end)})
}
