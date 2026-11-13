//! Production windows as plans (stage 0 of `docs/MCTS_PRODUCTION_STAGE0.md`): finding a window, enumerating its legal purchase bundles,
//! choosing candidate bundles, and a seat wrapper that plays a chosen bundle, explores (`--prod-explore`) and logs (`--prod-log`).
//!
//! A WINDOW is a run of one seat's `produce_unit` questions (prompt `produce in <system> (<n> left>)`, the first one has
//! `outstanding[0].paid == 0`) with the payment and placement questions between them. A BUNDLE is the list of unit picks (`"2x fighter"`,
//! `"1x dreadnought"`, as the option label reads without its price) answered in the window; the payments and the placements stay with
//! the agent that plays the seat (the rule bot's answers, as in every game so far).
//!
//! Play with the wrapper OFF (no `--prod-explore`, no `--prod-log`) is unchanged: the wrapper is not installed.

use std::io::Write as _;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};

use serde_json::{Value, json};
use ti4_engine_core::Seat;
use ti4_engine_core::choice::Choice;
use ti4_engine_search::agent::{Answer, Applied, Decision, RuleBotAgent, SeatAgent};
use ti4_engine_search::{Node, Position};

/// A question as the wire shows it (what the window logic needs).
#[derive(Debug, Clone, Default)]
pub struct Q {
    pub subtype: String,
    pub prompt: String,
    pub paid: i64,
    pub labels: Vec<String>,
    pub ids: Vec<String>,
}

/// The pending question of `pos`, rendered.
#[must_use]
pub fn quest(pos: &Position) -> Option<Q> {
    let v = serde_json::to_value(pos.rendered()?).ok()?;
    let ctx = v.get("context");
    let subtype = ctx.and_then(|c| c.get("subtype")).and_then(Value::as_str).unwrap_or("").to_owned();
    let paid = ctx.and_then(|c| c.get("outstanding")).and_then(Value::as_array).and_then(|a| a.first()).and_then(|o| o.get("paid")).and_then(Value::as_i64).unwrap_or(0);
    let opts = v.get("options").and_then(Value::as_array).cloned().unwrap_or_default();
    let labels = opts.iter().map(|o| o.get("label").and_then(Value::as_str).or_else(|| o.get("id").and_then(Value::as_str)).unwrap_or("").to_owned()).collect();
    let ids = opts.iter().map(|o| o.get("id").and_then(Value::as_str).unwrap_or("").to_owned()).collect();
    Some(Q { subtype, prompt: v.get("prompt").and_then(Value::as_str).unwrap_or("").to_owned(), paid, labels, ids })
}

impl Q {
    /// A `produce_unit` question.
    #[must_use]
    pub fn is_produce(&self) -> bool {
        self.subtype == "produce_unit"
    }

    /// The first question of a window.
    #[must_use]
    pub fn is_window_start(&self) -> bool {
        self.is_produce() && self.paid == 0
    }

    /// A payment or placement question inside a window.
    #[must_use]
    pub fn is_window_part(&self) -> bool {
        self.subtype.starts_with("pay_") || self.subtype.starts_with("place_") || self.subtype.starts_with("produce_") || self.subtype.starts_with("deploy_")
    }

    /// The system of `produce in <system> (<n> left)`.
    #[must_use]
    pub fn system(&self) -> String {
        self.prompt.strip_prefix("produce in ").and_then(|s| s.split(' ').next()).unwrap_or("").to_owned()
    }
}

/// `"produce 2x fighter for 1"` -> (`"2x fighter"`, 1); `None` for "nothing further" and other labels.
#[must_use]
pub fn parse_label(label: &str) -> Option<(String, i64)> {
    let rest = label.strip_prefix("produce ")?;
    let (key, cost) = rest.rsplit_once(" for ")?;
    Some((key.to_owned(), cost.trim().parse().ok()?))
}

/// The unit class of a pick key (`"2x sol_infantry"`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Class {
    Fighter,
    Ground,
    Capital,
    Mid,
    Other,
}

/// (count, unit name, class) of a pick key.
#[must_use]
pub fn classify(key: &str) -> (i64, &str, Class) {
    let (n, unit) = key.split_once("x ").map_or((1, key), |(n, u)| (n.parse().unwrap_or(1), u));
    let class = if unit.ends_with("fighter") {
        Class::Fighter
    } else if unit.ends_with("infantry") || unit.contains("mech") {
        Class::Ground
    } else if unit.contains("dreadnought") || unit.contains("carrier") || unit.contains("flagship") || unit.contains("war_sun") || unit.contains("warsun") {
        Class::Capital
    } else if unit.contains("cruiser") || unit.contains("destroyer") {
        Class::Mid
    } else {
        Class::Other
    };
    (n, unit, class)
}

/// One legal bundle of a window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Leaf {
    /// The picks in canonical (sorted) order.
    pub seq: Vec<String>,
    pub spent: i64,
}

impl Leaf {
    fn count(&self, c: Class) -> i64 {
        self.seq.iter().map(|k| classify(k)).filter(|(_, _, k)| *k == c).map(|(n, _, _)| n).sum()
    }
    fn units(&self) -> i64 {
        self.seq.iter().map(|k| classify(k).0).sum()
    }
    fn class_cost(&self, c: Class, pos_costs: &[(String, i64)]) -> i64 {
        self.seq.iter().filter(|k| classify(k).2 == c).map(|k| pos_costs.iter().find(|(a, _)| a == k).map_or(0, |(_, x)| *x)).sum()
    }
    fn key(&self) -> Vec<String> {
        let mut s = self.seq.clone();
        s.sort();
        s
    }
}

/// Answer one question with the rule bot (a window's payments, placements and other seats' questions inside the enumeration).
fn rule_answer(pos: &mut Position) -> bool {
    let Some(Node::Decide(choice)) = Some(pos.node()) else { return false };
    let choice = choice.clone();
    match RuleBotAgent::seeing().decide(pos, &choice) {
        Ok(d) => pos.apply(d).is_ok(),
        Err(_) => false,
    }
}

/// Answer questions with the rule bot until the next question is a `produce_unit` of `seat` (true) or the window is over (false).
fn advance(pos: &mut Position, seat: u8) -> bool {
    for _ in 0..400 {
        let Node::Decide(choice) = pos.node() else { return false };
        let actor = choice.actor.0;
        let Some(q) = quest(pos) else { return false };
        if actor == seat && q.is_produce() {
            return !q.is_window_start();
        }
        if actor == seat && !q.is_window_part() {
            return false;
        }
        if !rule_answer(pos) {
            return false;
        }
    }
    false
}

/// [`advance`] for the budget study.
pub fn advance_pub(pos: &mut Position, seat: u8) -> bool {
    advance(pos, seat)
}

/// All legal bundles of the window that starts at `pos` (a `produce_unit` question of `seat` with nothing bought yet), at most `cap`.
/// Bundles are multisets (picks in sorted order); the payments and placements are the rule bot's.
#[must_use]
pub fn enumerate(pos: &Position, seat: u8, cap: usize) -> (Vec<Leaf>, Vec<(String, i64)>) {
    let mut out = Vec::new();
    let mut costs: Vec<(String, i64)> = Vec::new();
    dfs(pos.fork(), seat, Vec::new(), 0, &String::new(), cap, &mut out, &mut costs);
    (out, costs)
}

#[allow(clippy::too_many_arguments)]
fn dfs(p: Position, seat: u8, seq: Vec<String>, spent: i64, last: &str, cap: usize, out: &mut Vec<Leaf>, costs: &mut Vec<(String, i64)>) {
    if out.len() >= cap {
        return;
    }
    let Some(q) = quest(&p) else { return };
    out.push(Leaf { seq: seq.clone(), spent });
    for (i, label) in q.labels.iter().enumerate() {
        let Some((key, cost)) = parse_label(label) else { continue };
        if !costs.iter().any(|(k, _)| *k == key) {
            costs.push((key.clone(), cost));
        }
        if key.as_str() < last {
            continue;
        }
        let mut c = p.fork();
        if c.answer_index(i).is_err() {
            continue;
        }
        let mut s2 = seq.clone();
        s2.push(key.clone());
        if advance(&mut c, seat) {
            dfs(c, seat, s2, spent + cost, &key, cap, out, costs);
        } else {
            out.push(Leaf { seq: s2, spent: spent + cost });
        }
    }
}

/// The picks the rule bot makes in the window that starts at `pos` (a fork is played).
#[must_use]
pub fn rule_bundle(pos: &Position, seat: u8) -> Vec<String> {
    let mut p = pos.fork();
    let mut seq = Vec::new();
    for _ in 0..60 {
        let Some(q) = quest(&p) else { break };
        let Node::Decide(choice) = p.node() else { break };
        let choice = choice.clone();
        if choice.actor.0 != seat || !q.is_produce() {
            break;
        }
        let Ok(d) = RuleBotAgent::seeing().decide(&p, &choice) else { break };
        let idx = match &d.answer {
            Answer::Id(id) => q.ids.iter().position(|x| x == id),
            Answer::Index(i) => Some(*i),
            Answer::Pick(_) => None,
        };
        if let Some((key, _)) = idx.and_then(|i| q.labels.get(i)).and_then(|l| parse_label(l)) {
            seq.push(key);
        }
        if p.apply(d).is_err() || !advance(&mut p, seat) {
            break;
        }
    }
    seq.sort();
    seq
}

/// A named candidate bundle.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate {
    pub name: String,
    pub seq: Vec<String>,
    pub spent: i64,
}

/// The candidate bundles of a window: the rule bot's own first, then up to nine others drawn from the legal ones (distinct as multisets).
#[must_use]
pub fn candidates(leaves: &[Leaf], costs: &[(String, i64)], rule: &[String]) -> Vec<Candidate> {
    let rule_leaf = Leaf { seq: rule.to_vec(), spent: rule.iter().map(|k| costs.iter().find(|(a, _)| a == k).map_or(0, |(_, c)| *c)).sum() };
    let mut out: Vec<Candidate> = vec![Candidate { name: "rule".into(), seq: rule_leaf.seq.clone(), spent: rule_leaf.spent }];
    let mut push = |name: &str, l: Option<&Leaf>| {
        if let Some(l) = l {
            let mut seq = l.seq.clone();
            seq.sort();
            if !out.iter().any(|c| { let mut a = c.seq.clone(); a.sort(); a == seq }) {
                out.push(Candidate { name: name.into(), seq, spent: l.spent });
            }
        }
    };
    let best = |f: &dyn Fn(&Leaf) -> (i64, i64)| leaves.iter().max_by_key(|l| f(l));
    push("save", leaves.iter().find(|l| l.seq.is_empty()));
    push("all-ground", best(&|l| (l.count(Class::Ground), l.spent)).filter(|l| l.count(Class::Ground) > 0));
    push("fighters", best(&|l| (l.count(Class::Fighter), l.spent)).filter(|l| l.count(Class::Fighter) > 0));
    push("capital", best(&|l| (l.class_cost(Class::Capital, costs), l.spent)).filter(|l| l.class_cost(Class::Capital, costs) > 0));
    push("mid-ships", best(&|l| (l.count(Class::Mid), l.spent)).filter(|l| l.count(Class::Mid) > 0));
    push("max-spend", best(&|l| (l.spent, -l.units())));
    push("max-units", best(&|l| (l.units(), -l.spent)));
    // Cheaper / more than the rule bot's own build.
    let cheaper = leaves.iter().filter(|l| l.spent > 0 && l.spent * 10 <= rule_leaf.spent * 6).max_by_key(|l| (l.spent, l.units()));
    push("cheaper", cheaper);
    let more = leaves.iter().filter(|l| l.spent > rule_leaf.spent).min_by_key(|l| (l.spent, -l.units()));
    push("more", more);
    out
}

/// The maximal bundles of a window: legal bundles to which no unit can be added (no other legal bundle holds at least the same units and
/// more), so the slots, the money and the supply of the window are used as far as the window allows.
#[must_use]
pub fn maximal(leaves: &[Leaf]) -> Vec<Leaf> {
    let mut names: Vec<String> = Vec::new();
    let vec_of = |l: &Leaf, names: &mut Vec<String>| -> Vec<i64> {
        let mut v = vec![0i64; names.len()];
        for k in &l.seq {
            let (n, u, _) = classify(k);
            let i = names.iter().position(|x| x == u).unwrap_or_else(|| {
                names.push(u.to_owned());
                v.push(0);
                names.len() - 1
            });
            if i >= v.len() {
                v.resize(i + 1, 0);
            }
            v[i] += n;
        }
        v
    };
    let mut vs: Vec<Vec<i64>> = leaves.iter().map(|l| vec_of(l, &mut names)).collect();
    for v in &mut vs {
        v.resize(names.len(), 0);
    }
    leaves
        .iter()
        .enumerate()
        .filter(|(i, _)| !vs.iter().enumerate().any(|(j, w)| j != *i && w != &vs[*i] && w.iter().zip(&vs[*i]).all(|(a, b)| a >= b)))
        .map(|(_, l)| l.clone())
        .collect()
}

/// The candidates of an EXPLORED window (diversity lane): the rule bundle first, then only MAXIMAL non-empty bundles ([`maximal`]): the named
/// shapes of [`candidates`] (all-ground, fighters, capital, mid-ships, max-spend, max-units, cheaper, more) computed over the maximal bundles, plus up
/// to six more maximal bundles drawn by hash (another unit mix). Never the empty bundle (the activation or token is spent; a seat without
/// spendable resources has only the empty leaf, so nothing is explored) and never a lone small bundle that leaves slots and money unused.
#[must_use]
pub fn explore_candidates(leaves: &[Leaf], costs: &[(String, i64)], rule: &[String], salt: u64) -> Vec<Candidate> {
    let max_leaves: Vec<Leaf> = maximal(leaves).into_iter().filter(|l| !l.seq.is_empty()).collect();
    let mut out: Vec<Candidate> = candidates(&max_leaves, costs, rule).into_iter().enumerate().filter(|(i, c)| *i == 0 || !c.seq.is_empty()).map(|(_, c)| c).collect();
    for i in 0..6u64 {
        if max_leaves.is_empty() {
            break;
        }
        let l = &max_leaves[(mix(salt, 1000 + i) % max_leaves.len() as u64) as usize];
        let mut seq = l.seq.clone();
        seq.sort();
        if !out.iter().any(|c| {
            let mut a = c.seq.clone();
            a.sort();
            a == seq
        }) {
            out.push(Candidate { name: "mix".into(), seq, spent: l.spent });
        }
    }
    out
}

// ---------------------------------------------------------------------------------------------------------------------------------
// The seat wrapper
// ---------------------------------------------------------------------------------------------------------------------------------

/// `--prod-explore EPS --prod-k K`: with probability `eps` at a window the seat plays one of the first `k` candidate bundles
/// (uniformly; the rule bot's own bundle is the first) instead of the rule bot's own.
#[derive(Debug, Clone, Copy)]
pub struct Explore {
    pub eps: f64,
    pub k: usize,
}

static EXPLORE_EPS_BITS: AtomicU64 = AtomicU64::new(0);
static EXPLORE_K: AtomicU64 = AtomicU64::new(0);
static LOG: OnceLock<Mutex<std::fs::File>> = OnceLock::new();

/// Install the process-wide exploration setting (eps 0: off).
pub fn set_explore(eps: f64, k: usize) {
    EXPLORE_EPS_BITS.store(eps.to_bits(), Ordering::SeqCst);
    EXPLORE_K.store(k as u64, Ordering::SeqCst);
}

/// The exploration setting, `None` when off.
#[must_use]
pub fn explore() -> Option<Explore> {
    let eps = f64::from_bits(EXPLORE_EPS_BITS.load(Ordering::SeqCst));
    (eps > 0.0).then(|| Explore { eps, k: usize::try_from(EXPLORE_K.load(Ordering::SeqCst)).unwrap_or(8).max(1) })
}

/// Append the per-window production log to `path` (one JSON line per window; created if absent).
///
/// # Errors
/// I/O.
pub fn set_log(path: &std::path::Path) -> std::io::Result<()> {
    let f = std::fs::OpenOptions::new().create(true).append(true).open(path)?;
    let _ = LOG.set(Mutex::new(f));
    Ok(())
}

/// Whether the wrapper is needed at all.
#[must_use]
pub fn wanted() -> bool {
    explore().is_some() || LOG.get().is_some() || crate::seats::knobs_set() || ti4_rule_bot::tuning::get().prod_dock_activation
}

pub(crate) fn mix(a: u64, b: u64) -> u64 {
    let mut x = a ^ b.wrapping_mul(0x9e37_79b9_7f4a_7c15);
    x ^= x >> 31;
    x = x.wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x ^ (x >> 29)
}

#[derive(Default)]
struct Win {
    active: bool,
    script: Option<Vec<String>>,
    chosen: Vec<String>,
    log: Option<Value>,
    explored: bool,
}

/// The wrapper: plays a window's bundle from a script (the oracle's forced bundle, or an exploration draw), logs the windows, and
/// otherwise passes everything to the inner agent.
pub struct ProdAgent {
    pub seat: u8,
    pub game: u64,
    inner: Box<dyn SeatAgent>,
    win: Win,
    /// The bundle of the first window this agent meets (the oracle).
    pub force: Option<Vec<String>>,
    /// Window records also go here (the oracle reads the realized bundle).
    pub sink: Option<std::rc::Rc<std::cell::RefCell<Vec<Value>>>>,
    dock_pending: bool,
    /// The afterstate chooser (`prod=budget`, `lead=pay`).
    pub chooser: Option<crate::choose::Chooser>,
    /// A secondary's "yes" was chosen with this many tokens: the purchase question that follows buys them.
    lead_pending: Option<u8>,
    last_tg: i64,
    pub choose_log: bool,
    /// Per-seat production exploration (the table line's `xp`), instead of the process-wide `--prod-explore`.
    pub xp: Option<Explore>,
    /// Diversity tally: the spend of every window (cost of the units picked), logged once at drop.
    pub tally: Option<Vec<(u32, i64)>>,
    win_cost: i64,
    round_now: u32,
}

impl ProdAgent {
    #[must_use]
    pub fn new(seat: u8, game: u64, inner: Box<dyn SeatAgent>) -> Self {
        Self { seat, game, inner, win: Win::default(), force: None, sink: None, dock_pending: false, chooser: None, lead_pending: None, last_tg: 0, choose_log: true, xp: None, tally: None, win_cost: 0, round_now: 0 }
    }

    /// Wrap with the chooser (a no-op when neither flag is set).
    #[must_use]
    pub fn with_chooser(mut self, spec: crate::choose::ChooseSpec, seat_net: Option<std::sync::Arc<ti4_mcts_net::Net>>) -> Self {
        if spec.prod || spec.lead || spec.lead_product || spec.lead_plain {
            self.chooser = Some(crate::choose::Chooser::new(spec, seat_net));
        }
        self
    }

    /// The exploration in force: the seat's own, else the process-wide one.
    fn ex(&self) -> Option<Explore> {
        self.xp.or_else(explore)
    }

    fn emit(&self, rec: &Value) {
        if let Some(f) = LOG.get() {
            let _ = writeln!(f.lock().expect("log lock"), "{rec}");
        }
    }

    fn seat_facts(pos: &Position, seat: u8) -> Value {
        let seen = pos.seen_for(Seat(seat));
        seen.seat(Seat(seat)).map_or(Value::Null, |v| json!({"tg": v.trade_goods, "commodities": v.commodities, "tactic": v.tactic_tokens, "vp": v.victory_points}))
    }

    fn finish(&mut self, pos: &Position) {
        if !self.win.active {
            return;
        }
        self.win.active = false;
        if let Some(t) = &mut self.tally {
            t.push((self.round_now, self.win_cost));
        }
        if let Some(mut rec) = self.win.log.take() {
            let spent: i64 = self.win.chosen.iter().filter_map(|k| rec["costs"].get(k).and_then(Value::as_i64)).sum();
            rec["chosen"] = json!(self.win.chosen);
            rec["explored"] = json!(self.win.explored);
            rec["spent"] = json!(spent);
            rec["after"] = Self::seat_facts(pos, self.seat);
            if let Some(f) = LOG.get() {
                let _ = writeln!(f.lock().expect("log lock"), "{rec}");
            }
            if self.xp.is_some() && self.win.explored {
                crate::diversity::log(json!({"kind": "prod", "seat": self.seat, "round": rec["round"], "decision": rec["decision"], "rule": rec["rule"], "chosen": rec["chosen"], "spent": rec["spent"], "slots": rec["slots"]}));
            }
            if let Some(sink) = &self.sink {
                sink.borrow_mut().push(rec);
            }
        }
    }

    fn start(&mut self, pos: &Position, q: &Q) {
        self.win = Win { active: true, ..Win::default() };
        self.win_cost = 0;
        self.round_now = pos.round();
        if self.force.is_none() && self.ex().is_none()
            && let Some(ch) = self.chooser.as_mut().filter(|c| c.wants_prod())
        {
            let facts = Self::seat_facts(pos, self.seat);
            let mut rec = json!({"kind": "prod", "game": self.game, "seat": self.seat, "round": pos.round(), "system": q.system(), "decision": pos.decisions(), "slots": q.prompt, "before": facts});
            if let Some((script, log)) = ch.choose_prod(pos, self.seat) {
                rec["choose"] = log;
                if script.is_some() {
                    self.win.script = script;
                    self.win.explored = true;
                }
            }
            self.win.log = Some(rec);
            return;
        }
        // A per-seat exploration enumerates the window only when its draw hits (the global one always does, for its log).
        let hit = self.ex().map(|e| {
            let h = mix(mix(self.game, pos.decisions() as u64), u64::from(self.seat));
            #[allow(clippy::cast_precision_loss)]
            let u = (h >> 11) as f64 / (1u64 << 53) as f64;
            u < e.eps
        });
        let want = self.force.is_some() || (self.xp.is_none() && explore().is_some()) || hit == Some(true) || LOG.get().is_some() || self.sink.is_some();
        if !want {
            return;
        }
        if self.force.is_some() && self.sink.is_some() && LOG.get().is_none() && self.ex().is_none() {
            // The oracle's playouts: the script is known, no candidates needed.
            self.win.script = self.force.take();
            self.win.explored = true;
            self.win.log = Some(json!({"game": self.game, "seat": self.seat, "round": pos.round(), "system": q.system(), "decision": pos.decisions(), "costs": {}}));
            return;
        }
        let (leaves, costs) = enumerate(pos, self.seat, 3000);
        let rule = rule_bundle(pos, self.seat);
        let cands = if self.xp.is_some() { explore_candidates(&leaves, &costs, &rule, mix(mix(self.game, pos.decisions() as u64), u64::from(self.seat))) } else { candidates(&leaves, &costs, &rule) };
        if let Some(f) = self.force.take() {
            self.win.script = Some(f);
            self.win.explored = true;
        } else if let Some(e) = self.ex() {
            let h = mix(mix(self.game, pos.decisions() as u64), u64::from(self.seat));
            #[allow(clippy::cast_precision_loss)]
            let u = (h >> 11) as f64 / (1u64 << 53) as f64;
            if u < e.eps && cands.len() > 1 {
                let k = e.k.min(cands.len());
                let pick = (mix(h, 7) % (k as u64)) as usize;
                self.win.script = Some(cands[pick].seq.clone());
                self.win.explored = pick != 0;
            }
        }
        let cost_map: serde_json::Map<String, Value> = costs.iter().map(|(k, c)| (k.clone(), json!(c))).collect();
        self.win.log = Some(json!({
            "game": self.game, "seat": self.seat, "round": pos.round(), "system": q.system(), "decision": pos.decisions(),
            "slots": q.prompt, "leaves": leaves.len(), "rule": rule, "costs": cost_map,
            "candidates": cands.iter().map(|c| json!({"name": c.name, "seq": c.seq, "spent": c.spent})).collect::<Vec<_>>(),
            "before": Self::seat_facts(pos, self.seat),
        }));
    }
}

impl ProdAgent {
    /// Leadership purchase points (`lead=pay`): the chooser picks the number of tokens; `None` leaves the answer to the rule bot.
    fn lead_override(&mut self, pos: &Position, choice: &Choice, q: &Q) -> Option<Decision> {
        let is_yesno = q.ids.iter().any(|i| i == "yes") && q.ids.iter().any(|i| i == "no");
        let spec = self.chooser.as_ref()?.spec.clone();
        if !is_yesno {
            if let Some(n) = self.lead_pending.take() {
                return crate::choose::lead_decision(pos, choice, q, n).ok().map(|(d, _)| d);
            }
            if spec.lead_product || spec.lead_plain {
                let n = if spec.lead_product {
                    crate::choose::product_tokens(pos)?
                } else {
                    let (_, max, avail, _) = crate::choose::lead_max(pos).unwrap_or(("", 0, 0, 0));
                    let (min, mx) = match choice.ask {
                        ti4_engine_core::choice::Ask::Production(ti4_engine_core::choice::production::Ask::Purchase(a)) => (i64::from(a.min), i64::from(a.max)),
                        _ => (0, max),
                    };
                    let cap = if spec.plain_n == 0 { mx } else { mx.min(i64::from(spec.plain_n)) };
                    let affordable = ((avail - spec.plain_keep).max(0) / 3).min(cap);
                    affordable.max(min) as u8
                };
                self.chooser.as_mut()?.stats.lead_points += 1;
                self.emit(&json!({"kind_": "lead", "game": self.game, "seat": self.seat, "round": pos.round(), "pick": n, "mode": if spec.lead_product { "product" } else { "plain" }}));
                return crate::choose::lead_decision(pos, choice, q, n).ok().map(|(d, _)| d);
            }
            if crate::budget::lead_point(pos).is_none() {
                return None;
            }
        }
        if spec.lead_product {
            return None; // the yes/no keeps the rule bot's own answer; the purchase question that follows takes the product's count
        }
        if spec.lead_plain {
            let (_, max, avail, _) = crate::choose::lead_max(pos).unwrap_or(("", 0, 0, 0));
            let cap = if spec.plain_n == 0 { max } else { max.min(i64::from(spec.plain_n)) };
            let n = (((avail - spec.plain_keep).max(0) / 3).min(cap)) as u8;
            if n >= 1 {
                self.lead_pending = Some(n);
                return crate::choose::lead_decision(pos, choice, q, 1).ok().map(|(d, _)| d);
            }
            return None;
        }
        // The rule bot's own answer in tokens.
        let rd = RuleBotAgent::seeing().decide(pos, choice).ok()?;
        let rule_tokens: u8 = if is_yesno {
            let yes = q.ids.iter().position(|i| i == "yes").and_then(|i| choice.pick(i));
            u8::from(pos.resolve(&rd.answer).is_some() && pos.resolve(&rd.answer) == yes)
        } else {
            match pos.resolve(&rd.answer) {
                Some(ti4_engine_core::choice::Pick::Opt(ti4_engine_core::choice::Opt::Production(ti4_engine_core::choice::production::Opt::Set(s)))) => s.buy,
                _ => 0,
            }
        };
        let (n, mut log) = self.chooser.as_mut()?.choose_lead(pos, self.seat, rule_tokens)?;
        log["game"] = json!(self.game);
        log["seat"] = json!(self.seat);
        log["round"] = json!(pos.round());
        log["decision"] = json!(pos.decisions());
        log["before"] = Self::seat_facts(pos, self.seat);
        log["kind_"] = json!("lead");
        self.emit(&log);
        if n == rule_tokens {
            return None;
        }
        let (d, _) = crate::choose::lead_decision(pos, choice, q, n).ok()?;
        if is_yesno && n >= 1 {
            self.lead_pending = Some(n);
        }
        Some(d)
    }

    /// Knob D: at the seat's action menu, when the answer is not a tactical action and the seat holds a tactic token, spare resources and
    /// a dock system without its command token, activate that dock system for production instead (once more per round: the system then
    /// holds the seat's token). At the activation question that follows the dock system is taken.
    fn dock_override(&mut self, pos: &Position, choice: &Choice, q: &Q, d: Decision) -> Decision {
        let is_menu = q.subtype == "action_menu";
        let is_activation = q.subtype == "activate_system";
        if !is_menu && !is_activation {
            return d;
        }
        let Some(seen) = pos.seen() else { return d };
        let t = pos.table();
        let view = ti4_rule_bot_typed::seen_view::SeenView::new(&seen, &t.owners, t.content, t.sources, Some(&t.galaxy));
        let me = ti4_model::id::PlayerId::new(t.seats.get(usize::from(self.seat)).map_or("", String::as_str));
        let docks = ti4_rule_bot::dock_activation_ready(&view, &me);
        if std::env::var_os("TI4_DOCK_DEBUG").is_some() && is_menu {
            eprintln!("dock: seat {} round {} docks {:?} chosen {:?}", self.seat, pos.round(), docks, d.answer);
        }
        if docks.is_empty() {
            self.dock_pending = false;
            return d;
        }
        let chosen = match &d.answer {
            Answer::Id(id) => q.ids.iter().position(|x| x == id),
            Answer::Index(i) => Some(*i),
            Answer::Pick(p) => (0..choice.opts.len()).find(|i| choice.pick(*i).as_ref() == Some(p)),
        };
        if is_menu {
            let tactical = q.labels.iter().position(|x| x.starts_with("take a tactical"));
            let passive = |c: usize| q.labels.get(c).is_some_and(|x| x.to_lowercase().contains("pass") || x.starts_with("take the strategic"));
            if let Some(t) = tactical
                && chosen != Some(t)
                && chosen.is_some_and(passive)
            {
                self.dock_pending = true;
                return Decision { answer: Answer::Index(t), memory: d.memory };
            }
        } else if self.dock_pending {
            self.dock_pending = false;
            if let Some(i) = q.ids.iter().position(|x| docks.iter().any(|s| s.as_str() == x)) {
                return Decision { answer: Answer::Index(i), memory: d.memory };
            }
        }
        d
    }
}

impl SeatAgent for ProdAgent {
    fn decide(&mut self, pos: &Position, choice: &Choice) -> Result<Decision, String> {
        let q = quest(pos).unwrap_or_default();
        if q.is_window_start() || (self.win.active && !q.is_window_part()) {
            self.finish(pos);
        }
        if q.is_window_start() {
            self.start(pos, &q);
        }
        if self.win.active && q.is_produce() {
            if let Some(script) = &mut self.win.script {
                let mut pick = None;
                while !script.is_empty() {
                    let want = script.remove(0);
                    if let Some(i) = q.labels.iter().position(|l| parse_label(l).is_some_and(|(k, _)| k == want)) {
                        self.win_cost += parse_label(&q.labels[i]).map_or(0, |(_, c)| c);
                        pick = Some(i);
                        self.win.chosen.push(want);
                        break;
                    }
                }
                let i = pick.or_else(|| q.labels.iter().position(|l| l.contains("nothing further"))).ok_or("no decline option")?;
                return Ok(Decision { answer: Answer::Index(i), memory: None });
            }
        }
        if choice.actor.0 == self.seat {
            let seen = pos.seen_for(Seat(self.seat));
            self.last_tg = seen.seat(Seat(self.seat)).map_or(self.last_tg, |v| i64::from(v.trade_goods));
        }
        if choice.actor.0 == self.seat && q.subtype == "buy_token_with_influence" && self.chooser.as_ref().is_some_and(crate::choose::Chooser::leads) {
            if let Some(d) = self.lead_override(pos, choice, &q) {
                return Ok(d);
            }
        }
        let gated = ti4_rule_bot::tuning::gated();
        if gated {
            ti4_rule_bot::tuning::set_gate(Some(true));
        }
        let d = self.inner.decide(pos, choice);
        if gated {
            ti4_rule_bot::tuning::set_gate(Some(false));
        }
        let mut d = d?;
        if ti4_rule_bot::tuning::get().prod_dock_activation {
            d = self.dock_override(pos, choice, &q, d);
        }
        if self.win.active && q.is_produce() {
            let idx = match &d.answer {
                Answer::Id(id) => q.ids.iter().position(|x| x == id),
                Answer::Index(i) => Some(*i),
                Answer::Pick(_) => None,
            };
            if let Some((key, c)) = idx.and_then(|i| q.labels.get(i)).and_then(|l| parse_label(l)) {
                self.win_cost += c;
                self.win.chosen.push(key);
            }
        }
        Ok(d)
    }

    fn observe(&mut self, pos: &Position, applied: &Applied) {
        self.inner.observe(pos, applied);
    }
}

impl Drop for ProdAgent {
    fn drop(&mut self) {
        if let Some(t) = self.tally.take() {
            crate::diversity::log(json!({"kind": "prod_tally", "seat": self.seat, "windows": t}));
        }
        {
            let st = self.chooser.as_ref().map(|c| c.stats.clone()).unwrap_or_default();
            self.emit(&json!({"kind": "end", "game": self.game, "seat": self.seat, "tg_last": self.last_tg, "prod_windows": st.prod_windows, "prod_deviated": st.prod_deviated,
                "prod_options": st.prod_options, "lead_points": st.lead_points, "lead_deviated": st.lead_deviated, "lead_options": st.lead_options}));
        }
        if self.win.active
            && let Some(mut rec) = self.win.log.take()
        {
            rec["chosen"] = json!(self.win.chosen);
            rec["explored"] = json!(self.win.explored);
            rec["open"] = json!(true);
            if let Some(f) = LOG.get() {
                let _ = writeln!(f.lock().expect("log lock"), "{rec}");
            }
        }
    }
}
