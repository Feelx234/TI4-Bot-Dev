//! Budget oracle pieces (docs/MCTS_BUDGET_STUDY.md): a production budget turned into a bundle, and a seat wrapper that plays a forced
//! number of Leadership tokens. Both act through the answer layer; the engine and the rule bot are unchanged.

use std::cell::RefCell;
use std::rc::Rc;

use serde_json::{Value, json};
use ti4_engine_core::choice::production::{self, Ask as PAsk, Opt as POpt};
use ti4_engine_core::choice::{Ask, Choice, Opt, Pick};
use ti4_engine_search::agent::{Answer, Decision, RuleBotAgent, SeatAgent};
use ti4_engine_search::{Node, Position};

use crate::prodplan::{Leaf, advance_pub, parse_label, quest};

/// The rendered question as JSON (`Null` when nothing is asked).
#[must_use]
pub fn rjson(pos: &Position) -> Value {
    pos.rendered().and_then(|r| serde_json::to_value(r).ok()).unwrap_or(Value::Null)
}

/// What kind of Leadership purchase point the question is, with its limits: `(kind, max tokens, influence available, trade goods)`;
/// kind is `"secondary"` (the yes/no question before the purchase), `"primary"` (a purchase question that may buy nothing).
#[must_use]
pub fn lead_point(pos: &Position) -> Option<(&'static str, i64, i64, i64)> {
    let v = rjson(pos);
    let sub = v.pointer("/context/subtype").and_then(Value::as_str)?;
    if sub != "buy_token_with_influence" {
        return None;
    }
    let ids: Vec<&str> = v.get("options")?.as_array()?.iter().filter_map(|o| o.get("id").and_then(Value::as_str)).collect();
    let purchase = v.pointer("/details/purchase");
    let avail = purchase.and_then(|p| p.get("influence_available")).and_then(Value::as_i64).unwrap_or(0);
    let goods = purchase.and_then(|p| p.get("trade_goods")).and_then(Value::as_i64).unwrap_or(0);
    if ids.contains(&"yes") && ids.contains(&"no") {
        let max = purchase.and_then(|p| p.get("max")).and_then(Value::as_i64).unwrap_or(0);
        return Some(("secondary", max, avail, goods));
    }
    let buy = v.pointer("/multi_pick/buy")?.as_array()?;
    let (min, max) = (buy.first()?.as_i64()?, buy.get(1)?.as_i64()?);
    if min == 0 { Some(("primary", max, avail, goods)) } else { None }
}

/// Plays `want` tokens at the first Leadership purchase point the seat meets (the forked point), everything else passes to `inner`.
/// `want == None` only records. `realized` receives one line per purchase point the seat met (tokens bought by the answer given).
pub struct LeadAgent {
    pub seat: u8,
    inner: Box<dyn SeatAgent>,
    pub want: Option<u8>,
    done: bool,
    pub realized: Rc<RefCell<Vec<Value>>>,
}

impl LeadAgent {
    #[must_use]
    pub fn new(seat: u8, inner: Box<dyn SeatAgent>, want: Option<u8>, realized: Rc<RefCell<Vec<Value>>>) -> Self {
        Self { seat, inner, want, done: false, realized }
    }

    fn note(&self, pos: &Position, tokens: i64, forced: bool) {
        self.realized.borrow_mut().push(json!({"round": pos.round(), "tokens": tokens, "forced": forced}));
    }
}

impl SeatAgent for LeadAgent {
    fn decide(&mut self, pos: &Position, choice: &Choice) -> Result<Decision, String> {
        if choice.actor.0 != self.seat {
            return self.inner.decide(pos, choice);
        }
        let q = quest(pos).unwrap_or_default();
        if q.subtype != "buy_token_with_influence" {
            return self.inner.decide(pos, choice);
        }
        let is_yesno = q.ids.iter().any(|i| i == "yes") && q.ids.iter().any(|i| i == "no");
        let forced = self.want.filter(|_| !self.done);
        if is_yesno {
            if let Some(n) = forced {
                let id = if n == 0 { "no" } else { "yes" };
                if n == 0 {
                    self.done = true;
                }
                self.note(pos, i64::from(n.min(1)), true);
                return Ok(Decision { answer: Answer::Id(id.to_owned()), memory: None });
            }
            let d = self.inner.decide(pos, choice)?;
            let yes_pick = q.ids.iter().position(|i| i == "yes").and_then(|i| choice.pick(i));
            let yes = pos.resolve(&d.answer).is_some() && pos.resolve(&d.answer) == yes_pick;
            self.note(pos, i64::from(yes), false);
            return Ok(d);
        }
        // The purchase question itself.
        let Ask::Production(PAsk::Purchase(ask)) = choice.ask else { return self.inner.decide(pos, choice) };
        let atoms: Vec<POpt> = choice.opts.iter().filter_map(|o| if let Opt::Production(p) = o { Some(*p) } else { None }).collect();
        if let Some(n) = forced {
            self.done = true;
            let n = n.clamp(ask.min, ask.max);
            if n == 0 {
                self.note(pos, 0, true);
                let pick = choice.decline_index().and_then(|i| choice.pick(i)).ok_or("no decline")?;
                return Ok(Decision { answer: Answer::Pick(pick), memory: None });
            }
            // Lead atom: the rule bot's own first atom (its place among the atoms), then the canonical fill.
            let lead = RuleBotAgent::seeing().decide(pos, choice).ok().and_then(|d| match d.answer {
                Answer::Id(id) => q.ids.iter().position(|x| *x == id),
                Answer::Index(i) => Some(i),
                Answer::Pick(_) => None,
            });
            let first = lead.map_or(0, |i| choice.opts.iter().take(i).filter(|o| matches!(o, Opt::Production(_))).count());
            let set = production::purchase_set(&ask, &atoms, n, first).or_else(|| production::purchase_set(&ask, &atoms, n, 0));
            return match set {
                Some(set) => {
                    self.note(pos, i64::from(n), true);
                    Ok(Decision { answer: Answer::Pick(Pick::Opt(Opt::Production(POpt::Set(set)))), memory: None })
                }
                None => Err(format!("no payable set for {n} tokens")),
            };
        }
        let d = self.inner.decide(pos, choice)?;
        let n = match pos.resolve(&d.answer) {
            Some(Pick::Opt(Opt::Production(POpt::Set(s)))) => i64::from(s.buy),
            _ => 0,
        };
        self.note(pos, n, false);
        Ok(d)
    }

    fn observe(&mut self, pos: &Position, applied: &ti4_engine_search::agent::Applied) {
        self.inner.observe(pos, applied);
    }
}

/// The rule bot's own production picks in the window at `pos`, in the order it makes them (not sorted).
#[must_use]
pub fn rule_greedy(pos: &Position, seat: u8) -> Vec<String> {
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
        if p.apply(d).is_err() || !advance_pub(&mut p, seat) {
            break;
        }
    }
    seq
}

fn cost_of(costs: &[(String, i64)], k: &str) -> i64 {
    costs.iter().find(|(a, _)| a == k).map_or(0, |(_, c)| *c)
}

fn contains_multiset(big: &[String], small: &[String]) -> bool {
    let mut b = big.to_vec();
    for s in small {
        match b.iter().position(|x| x == s) {
            Some(i) => {
                b.swap_remove(i);
            }
            None => return false,
        }
    }
    true
}

/// The bundle for a resource budget `b` (`None` = unlimited; trade goods count as resources: the budget bounds the SUM OF UNIT PRICES of
/// the window, the payment sources stay the rule bot's). Below the rule bot's own spend: the rule bot's picks in its own order, each kept
/// when it still fits the remaining budget (the rule bot's optimiser clipped). At or above it: the legal bundle that contains the rule
/// bundle, costs at most `b` and spends the most (then most units). Returned sorted.
#[must_use]
pub fn bundle_for_budget(leaves: &[Leaf], costs: &[(String, i64)], greedy: &[String], b: Option<i64>) -> Vec<String> {
    let rule_spent: i64 = greedy.iter().map(|k| cost_of(costs, k)).sum();
    let mut out: Vec<String> = Vec::new();
    match b {
        Some(b) if b <= rule_spent => {
            let mut rem = b;
            for k in greedy {
                let c = cost_of(costs, k);
                if c <= rem {
                    out.push(k.clone());
                    rem -= c;
                }
            }
        }
        _ => {
            let lim = b.unwrap_or(i64::MAX);
            let units = |l: &Leaf| l.seq.iter().map(|k| crate::prodplan::classify(k).0).sum::<i64>();
            let best = leaves.iter().filter(|l| l.spent <= lim && contains_multiset(&l.seq, greedy)).max_by_key(|l| (l.spent, units(l)));
            out = best.map_or_else(|| greedy.to_vec(), |l| l.seq.clone());
        }
    }
    out.sort();
    out
}

// ---------------------------------------------------------------------------------------------------------------------------------
// Planet assignment (arm 3) and plans
// ---------------------------------------------------------------------------------------------------------------------------------

use std::collections::BTreeMap;
use ti4_engine_core::Seat;
use ti4_engine_core::generated::Planet;
use ti4_engine_core::query::economy::Spend;

/// What a payment is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Purpose {
    Production,
    Research,
    Leadership,
    Other,
}

/// A round plan: which planets each purpose may exhaust (trade goods are shared by all purposes), and optional spending caps.
#[derive(Debug, Clone, Default)]
pub struct Plan {
    pub round: u32,
    pub production: Vec<Planet>,
    pub research: Vec<Planet>,
    pub leadership: Vec<Planet>,
    /// Cap on the unit prices of one production window (`None`: the pool of the production planets plus trade goods).
    pub cap_production: Option<i64>,
    /// Leadership tokens to buy (`None`: pool influence / 3).
    pub tokens: Option<u8>,
}

/// What one playout did with the plan (read after the game).
#[derive(Debug, Clone, Default)]
pub struct PlanStats {
    /// Worth paid per purpose (production resources, research resources, Leadership influence), whole round.
    pub paid: BTreeMap<String, i64>,
    /// Payments the restricted pool could not make (answered by the rule bot, unrestricted).
    pub violations: u32,
    pub windows: u32,
    pub purchases: u32,
    /// Planets exhausted per purpose in the plan's round (the rule bot's implicit assignment when no plan is set).
    pub used: BTreeMap<String, Vec<String>>,
}

pub struct PlanAgent {
    pub seat: u8,
    inner: Box<dyn SeatAgent>,
    pub plan: Option<Plan>,
    /// Record the planets used per purpose in this round (set with `record_round`).
    pub record_round: Option<u32>,
    last: Purpose,
    script: Option<Vec<String>>,
    pub stats: Rc<RefCell<PlanStats>>,
}

impl PlanAgent {
    #[must_use]
    pub fn new(seat: u8, inner: Box<dyn SeatAgent>, plan: Option<Plan>, record_round: Option<u32>, stats: Rc<RefCell<PlanStats>>) -> Self {
        Self { seat, inner, plan, record_round, last: Purpose::Other, script: None, stats }
    }
}

/// The seat's controlled planets that are ready, with (resources, influence).
#[must_use]
pub fn ready_planets(pos: &Position, seat: u8) -> Vec<(Planet, i64, i64)> {
    let seen = pos.seen_for(Seat(seat));
    seen.controlled_planets(Seat(seat))
        .as_slice()
        .iter()
        .filter(|(_, p)| seen.planet_is_ready(*p))
        .map(|(_, p)| (*p, seen.planet_value(*p, Spend::Resources), seen.planet_value(*p, Spend::Influence)))
        .collect()
}

/// Trade goods the seat holds.
#[must_use]
pub fn trade_goods_of(pos: &Position, seat: u8) -> i64 {
    trade_goods(pos, seat)
}

fn trade_goods(pos: &Position, seat: u8) -> i64 {
    pos.seen_for(Seat(seat)).seat(Seat(seat)).map_or(0, |v| i64::from(v.trade_goods))
}

fn purpose_of(q: &crate::prodplan::Q) -> Option<Purpose> {
    if q.subtype.starts_with("pay") {
        None
    } else if q.subtype == "buy_token_with_influence" {
        Some(Purpose::Leadership)
    } else if q.is_window_part() {
        Some(Purpose::Production)
    } else if q.subtype.starts_with("research") {
        Some(Purpose::Research)
    } else {
        Some(Purpose::Other)
    }
}

/// The pay set that pays `owed` from `allowed` planets (and trade goods) only, lead atom `lead` (index into `opts`) when allowed, else the
/// smallest atom that covers the bill (else the largest). Bits are those of the question's own option list.
fn restricted_set(ask: &production::PayAsk, opts: &[POpt], allowed: &[Planet], lead: Option<usize>, buy: Option<(&production::PurchaseAsk, u8)>) -> Option<production::PaySet> {
    let keep: Vec<usize> = (0..opts.len()).filter(|&i| match opts[i] {
        POpt::Exhaust { planet, .. } => allowed.contains(&planet),
        POpt::TradeGood { .. } | POpt::Commodity { .. } => true,
        _ => false,
    }).collect();
    let sub: Vec<POpt> = keep.iter().map(|&i| opts[i]).collect();
    let owed = buy.map_or(ask.owed, |(a, n)| i64::from(a.each) * i64::from(n));
    let worth = |o: &POpt| match o {
        POpt::Exhaust { shown, .. } | POpt::TradeGood { shown } | POpt::Commodity { shown } => i64::from(shown.worth),
        _ => 0,
    };
    let first_sub = lead.and_then(|l| keep.iter().position(|&i| i == l)).or_else(|| {
        let per_bill = |o: &POpt| if matches!(o, POpt::TradeGood { .. }) { 1000 } else { 0 };
        let fits: Option<usize> = (0..sub.len()).filter(|&j| worth(&sub[j]) >= owed).min_by_key(|&j| (per_bill(&sub[j]), worth(&sub[j])));
        fits.or_else(|| (0..sub.len()).max_by_key(|&j| (worth(&sub[j]), std::cmp::Reverse(per_bill(&sub[j])))))
    })?;
    let local = match buy {
        Some((a, n)) => production::purchase_set(a, &sub, n, first_sub)?,
        None => production::set_from(ask, &sub, first_sub)?,
    };
    // Remap the face bits from the restricted list to the question's.
    let sub_faces: Vec<usize> = (0..sub.len()).filter(|&j| matches!(sub[j], POpt::Exhaust { .. })).collect();
    let full_faces: Vec<usize> = (0..opts.len()).filter(|&i| matches!(opts[i], POpt::Exhaust { .. })).collect();
    let mut faces = 0u32;
    for (bit, &j) in sub_faces.iter().enumerate() {
        if local.faces >> bit & 1 == 1 {
            let orig = keep[j];
            let fb = full_faces.iter().position(|&i| i == orig)?;
            faces |= 1 << fb;
        }
    }
    Some(production::PaySet { faces, ..local })
}

impl PlanAgent {
    fn used_planets(choice: &Choice, set: production::PaySet) -> Vec<Planet> {
        let atoms: Vec<POpt> = choice.opts.iter().filter_map(|o| if let Opt::Production(p) = o { Some(*p) } else { None }).collect();
        set.exhausted(&atoms).filter_map(|o| if let POpt::Exhaust { planet, .. } = o { Some(*planet) } else { None }).collect()
    }

    fn note_payment(&mut self, pos: &Position, choice: &Choice, set: production::PaySet, purpose: Purpose, worth_each: i64) {
        let Some(r) = self.record_round.or(self.plan.as_ref().map(|p| p.round)) else { return };
        if pos.round() != r {
            return;
        }
        let key = format!("{purpose:?}");
        let used: Vec<String> = Self::used_planets(choice, set).iter().map(|p| format!("{p:?}")).collect();
        let mut st = self.stats.borrow_mut();
        st.used.entry(key.clone()).or_default().extend(used);
        *st.paid.entry(key).or_insert(0) += worth_each;
    }
}

impl SeatAgent for PlanAgent {
    #[allow(clippy::too_many_lines)]
    fn decide(&mut self, pos: &Position, choice: &Choice) -> Result<Decision, String> {
        if choice.actor.0 != self.seat {
            return self.inner.decide(pos, choice);
        }
        let q = quest(pos).unwrap_or_default();
        let active_round = self.plan.as_ref().map(|p| p.round).or(self.record_round);
        let in_round = active_round.is_some_and(|r| r == pos.round()) && ti4_mcts_phase(pos) == Some("action".to_owned());
        if let Some(p) = purpose_of(&q) {
            self.last = p;
        }
        if !in_round {
            return self.inner.decide(pos, choice);
        }
        // Payment questions.
        if let Ask::Production(PAsk::Pay(ask)) = choice.ask {
            let purpose = self.last;
            let atoms: Vec<POpt> = choice.opts.iter().filter_map(|o| if let Opt::Production(p) = o { Some(*p) } else { None }).collect();
            let d = self.inner.decide(pos, choice)?;
            let pool: Option<Vec<Planet>> = self.plan.as_ref().and_then(|p| match purpose {
                Purpose::Production => Some(p.production.clone()),
                Purpose::Research => Some(p.research.clone()),
                _ => None,
            });
            if let Some(pool) = pool {
                let lead = match &d.answer {
                    Answer::Id(id) => q.ids.iter().position(|x| x == id),
                    Answer::Index(i) => Some(*i),
                    Answer::Pick(_) => None,
                };
                let lead_atom = lead.map(|i| choice.opts.iter().take(i).filter(|o| matches!(o, Opt::Production(_))).count());
                if let Some(set) = restricted_set(&ask, &atoms, &pool, lead_atom, None)
                    && production::set_worth(&ask, &atoms, set).is_some()
                {
                    if std::env::var_os("TI4_PLANDEBUG").is_some() {
                        eprintln!("restricted pay r{} {:?} owed {} set {:?} pool {:?} script {:?}", pos.round(), purpose, ask.owed, set, pool, self.script);
                    }
                    self.note_payment(pos, choice, set, purpose, ask.owed);
                    return Ok(Decision { answer: Answer::Pick(Pick::Opt(Opt::Production(POpt::Set(set)))), memory: d.memory });
                }
                self.stats.borrow_mut().violations += 1;
            }
            if let Some(Pick::Opt(Opt::Production(POpt::Set(set)))) = pos.resolve(&d.answer) {
                self.note_payment(pos, choice, set, purpose, ask.owed);
            }
            return Ok(d);
        }
        // Leadership.
        if q.subtype == "buy_token_with_influence" {
            let leadership_pool = self.plan.as_ref().map(|p| p.leadership.clone());
            let Some(pool) = leadership_pool else {
                let d = self.inner.decide(pos, choice)?;
                if let Ask::Production(PAsk::Purchase(_)) = choice.ask
                    && let Some(Pick::Opt(Opt::Production(POpt::Set(set)))) = pos.resolve(&d.answer)
                {
                    self.note_payment(pos, choice, set, Purpose::Leadership, 3 * i64::from(set.buy));
                }
                return Ok(d);
            };
            let plan_tokens = self.plan.as_ref().and_then(|p| p.tokens);
            let ready = ready_planets(pos, self.seat);
            let infl: i64 = ready.iter().filter(|(p, _, _)| pool.contains(p)).map(|(_, _, i)| *i).sum::<i64>() + trade_goods(pos, self.seat);
            let n_pool = u8::try_from(plan_tokens.map_or(infl / 3, i64::from).clamp(0, 20)).unwrap_or(0);
            let is_yesno = q.ids.iter().any(|i| i == "yes") && q.ids.iter().any(|i| i == "no");
            if is_yesno {
                self.stats.borrow_mut().purchases += 1;
                return Ok(Decision { answer: Answer::Id((if n_pool == 0 { "no" } else { "yes" }).to_owned()), memory: None });
            }
            let Ask::Production(PAsk::Purchase(ask)) = choice.ask else { return self.inner.decide(pos, choice) };
            let atoms: Vec<POpt> = choice.opts.iter().filter_map(|o| if let Opt::Production(p) = o { Some(*p) } else { None }).collect();
            let n = n_pool.clamp(ask.min, ask.max);
            if n == 0 {
                let pick = choice.decline_index().and_then(|i| choice.pick(i)).ok_or("no decline")?;
                return Ok(Decision { answer: Answer::Pick(pick), memory: None });
            }
            // Pay from the pool; fewer tokens when the pool's atoms cannot make `n`.
            for k in (ask.min.max(1)..=n).rev() {
                if let Some(set) = restricted_set(&ask.pay, &atoms, &pool, None, Some((&ask, k))) {
                    self.stats.borrow_mut().purchases += 1;
                    self.note_payment(pos, choice, set, Purpose::Leadership, 3 * i64::from(k));
                    return Ok(Decision { answer: Answer::Pick(Pick::Opt(Opt::Production(POpt::Set(set)))), memory: None });
                }
            }
            self.stats.borrow_mut().violations += 1;
            return self.inner.decide(pos, choice);
        }
        // Production windows: the bundle the pool affords (arm 1's clipping with the pool as budget).
        if self.plan.is_some() && q.is_window_start() {
            let plan = self.plan.clone().unwrap_or_default();
            let ready = ready_planets(pos, self.seat);
            let pool: i64 = ready.iter().filter(|(p, _, _)| plan.production.contains(p)).map(|(_, r, _)| *r).sum::<i64>() + trade_goods(pos, self.seat);
            let cap = plan.cap_production.map_or(pool, |c| c.min(pool));
            let (leaves, costs) = crate::prodplan::enumerate(pos, self.seat, 3000);
            let greedy = rule_greedy(pos, self.seat);
            let rule_spent: i64 = greedy.iter().map(|k| cost_of(&costs, k)).sum();
            // A pure assignment only RESTRICTS the rule bot's build (it never buys more than the rule bot would); an explicit level may extend it.
            self.script = Some(if plan.cap_production.is_none() && pool >= rule_spent { greedy.clone() } else { bundle_for_budget(&leaves, &costs, &greedy, Some(cap)) });
            if std::env::var_os("TI4_PLANDEBUG").is_some() {
                eprintln!("window r{} pool {pool} cap {cap} greedy {greedy:?} script {:?}", pos.round(), self.script);
            }
            self.stats.borrow_mut().windows += 1;
        }
        if q.is_produce() && let Some(script) = &mut self.script {
            let mut pick = None;
            while !script.is_empty() {
                let want = script.remove(0);
                if let Some(i) = q.labels.iter().position(|l| parse_label(l).is_some_and(|(k, _)| k == want)) {
                    pick = Some(i);
                    break;
                }
            }
            let i = pick.or_else(|| q.labels.iter().position(|l| l.contains("nothing further"))).ok_or("no decline option")?;
            return Ok(Decision { answer: Answer::Index(i), memory: None });
        }
        self.inner.decide(pos, choice)
    }

    fn observe(&mut self, pos: &Position, applied: &ti4_engine_search::agent::Applied) {
        self.inner.observe(pos, applied);
    }
}

fn ti4_mcts_phase(pos: &Position) -> Option<String> {
    rjson(pos).pointer("/context/phase").and_then(Value::as_str).map(str::to_owned)
}

/// One candidate plan of the planet-assignment arm.
#[derive(Debug, Clone)]
pub struct Cand {
    pub name: String,
    pub kind: &'static str,
    pub plan: Plan,
    /// (resources of the production planets, resources of the research planets, influence of the Leadership planets).
    pub triple: (i64, i64, i64),
    /// Value of the other face of the earmarked planets (what the plan gives up).
    pub given_up: i64,
}

/// Counts of the enumeration (how many assignments, distinct money triples, distinct planet sets kept).
#[derive(Debug, Clone, Default)]
pub struct AssignStats {
    pub planets: usize,
    pub all: usize,
    pub triples: usize,
    pub kept_reps: usize,
    pub kept_variants: usize,
}

fn mix64(mut x: u64) -> u64 {
    x ^= x >> 33;
    x = x.wrapping_mul(0xff51_afd7_ed55_8ccd);
    x ^= x >> 33;
    x = x.wrapping_mul(0xc4ce_b9fe_1a85_ec53);
    x ^ (x >> 33)
}

/// Enumerate the assignments of `ready` planets to {production, research, Leadership, reserve} (a planet only to a purpose whose face it
/// has), group them by money triple (the PACKER keeps, per triple, the assignment that gives up the least of the other face), and keep at
/// most `cap` candidates: the implicit assignment of the rule bot (`implicit`: its used planets), the representatives (evenly spread over
/// the triples), then other assignments of kept triples.
#[must_use]
pub fn assignments(ready: &[(Planet, i64, i64)], round: u32, implicit: Option<[Vec<Planet>; 3]>, cap: usize, seed: u64) -> (Vec<Cand>, AssignStats) {
    let n = ready.len().min(9);
    let ready = &ready[..n];
    let choices: Vec<Vec<u8>> = ready.iter().map(|(_, r, i)| { let mut c = vec![3u8]; if *r > 0 { c.extend([0, 1]); } if *i > 0 { c.push(2); } c }).collect();
    let mut idx = vec![0usize; n];
    let mut all: Vec<Vec<u8>> = Vec::new();
    loop {
        all.push((0..n).map(|j| choices[j][idx[j]]).collect());
        let mut j = 0;
        while j < n {
            idx[j] += 1;
            if idx[j] < choices[j].len() { break; }
            idx[j] = 0;
            j += 1;
        }
        if j == n || all.len() >= 300_000 { break; }
    }
    let eval = |a: &[u8]| -> ((i64, i64, i64), i64) {
        let (mut p, mut r, mut l, mut g) = (0, 0, 0, 0);
        for (j, &c) in a.iter().enumerate() {
            let (_, res, inf) = ready[j];
            match c { 0 => { p += res; g += inf; } 1 => { r += res; g += inf; } 2 => { l += inf; g += res; } _ => {} }
        }
        ((p, r, l), g)
    };
    let mut by_triple: BTreeMap<(i64, i64, i64), Vec<usize>> = BTreeMap::new();
    for (k, a) in all.iter().enumerate() {
        by_triple.entry(eval(a).0).or_default().push(k);
    }
    let mut reps: Vec<usize> = by_triple.values().map(|v| *v.iter().min_by_key(|&&k| (eval(&all[k]).1, all[k].iter().filter(|&&c| c != 3).count(), k)).unwrap_or(&v[0])).collect();
    let mut stats = AssignStats { planets: n, all: all.len(), triples: reps.len(), ..AssignStats::default() };
    let mk = |a: &[u8], name: String, kind: &'static str| -> Cand {
        let pick = |c: u8| ready.iter().zip(a).filter(|&(_, &x)| x == c).map(|((p, _, _), _)| *p).collect::<Vec<_>>();
        let (triple, given_up) = eval(a);
        Cand { name, kind, plan: Plan { round, production: pick(0), research: pick(1), leadership: pick(2), cap_production: None, tokens: None }, triple, given_up }
    };
    let mut out: Vec<Cand> = Vec::new();
    let mut taken: Vec<usize> = Vec::new();
    if let Some([ip, ir, il]) = implicit {
        let a: Vec<u8> = ready.iter().map(|(p, _, _)| if ip.contains(p) { 0 } else if ir.contains(p) { 1 } else if il.contains(p) { 2 } else { 3 }).collect();
        if let Some(k) = all.iter().position(|x| *x == a) { taken.push(k); }
        out.push(mk(&a, "implicit".into(), "implicit"));
    }
    reps.retain(|k| !taken.contains(k));
    // Ten places stay free for variants (the packer's loss is measured against them) when there are more triples than places.
    let var_room = if reps.len() + out.len() > cap { 10 } else { 0 };
    let room = cap.saturating_sub(out.len() + var_room);
    let chosen: Vec<usize> = if reps.len() <= room {
        reps.clone()
    } else {
        // Evenly spread over the sorted triples; the extremes stay.
        reps.sort_by_key(|&k| eval(&all[k]).0);
        (0..room).map(|i| reps[i * (reps.len() - 1) / (room - 1).max(1)]).collect::<std::collections::BTreeSet<_>>().into_iter().collect()
    };
    stats.kept_reps = chosen.len();
    for (i, &k) in chosen.iter().enumerate() {
        out.push(mk(&all[k], format!("r{i}"), "rep"));
        taken.push(k);
    }
    // Variants: other assignments of the kept triples (what the packer does not pick).
    let kept_triples: Vec<(i64, i64, i64)> = out.iter().map(|c| c.triple).collect();
    let mut others: Vec<usize> = (0..all.len()).filter(|k| !taken.contains(k) && kept_triples.contains(&eval(&all[*k]).0)).collect();
    others.sort_by_key(|&k| mix64(seed ^ (k as u64)));
    for (i, &k) in others.iter().take(cap.saturating_sub(out.len())).enumerate() {
        out.push(mk(&all[k], format!("v{i}"), "var"));
        stats.kept_variants += 1;
    }
    (out, stats)
}
