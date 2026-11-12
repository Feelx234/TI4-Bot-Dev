//! The afterstate chooser of `docs/MCTS_BUDGET_BUILD.md`: tree-style decisions at the net seat's production windows (`prod=budget`) and
//! Leadership purchase points (`lead=pay`), decided by a value net on the position right after the option (1-ply afterstate), with a
//! margin over the rule bot's own choice. The decision is made at the question (inside [`crate::prodplan::ProdAgent`]); payments, placements
//! and the allocation of bought tokens stay with the rule bot. No engine or feature change (feature version 3 as is).

use std::sync::Arc;

use serde_json::{Value, json};
use ti4_engine_core::choice::production::{self, Ask as PAsk, Opt as POpt};
use ti4_engine_core::choice::{Ask, Choice, Opt, Pick};
use ti4_engine_search::agent::{Answer, Decision, RuleBotAgent, SeatAgent};
use ti4_engine_search::{Node, Position};
use ti4_mcts_net::Net;

use crate::eval::NetEvaluator;
use crate::prodplan::{Class, Leaf, advance_pub, classify, enumerate, parse_label, quest, rule_bundle, Q};

/// Seat-spec settings of the chooser.
#[derive(Clone)]
pub struct ChooseSpec {
    pub prod: bool,
    pub lead: bool,
    /// The value net of the production chooser (default: the seat's own net).
    pub prod_net: Option<Arc<Net>>,
    pub lead_net: Option<Arc<Net>>,
    /// Deviate from the rule's option only when the score gain exceeds this (score = win probability + `vp_w` * VP / 10).
    pub prod_margin: f32,
    pub lead_margin: f32,
    pub prod_vp_w: f32,
    pub lead_vp_w: f32,
    /// Linear option-feature weights (score += w . (f - f_rule)); empty: none.
    pub prod_w: Vec<f32>,
    pub lead_w: Vec<f32>,
    /// Second evaluation mode: forked playouts (the rule bot at every seat, chance re-seeded) of `playout` salts to the end of
    /// `horizon` rounds from the afterstate, scored with the net at the end (0: the value head on the afterstate).
    pub playout: u32,
    pub horizon: u32,
    /// Plain Leadership behaviours without a head: `product` (the product bot's `multi_answer` count), `plain` (up to `plain_n` tokens, 0 = all
    /// affordable, keeping `plain_keep` influence).
    pub lead_product: bool,
    pub lead_plain: bool,
    pub plain_n: u8,
    pub plain_keep: i64,
}

impl std::fmt::Debug for ChooseSpec {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "ChooseSpec(prod={}, lead={}, pm={}, lm={})", self.prod, self.lead, self.prod_margin, self.lead_margin)
    }
}

impl Default for ChooseSpec {
    fn default() -> Self {
        Self { prod: false, lead: false, prod_net: None, lead_net: None, prod_margin: 0.0, lead_margin: 0.0, prod_vp_w: 0.0, lead_vp_w: 0.0, prod_w: Vec::new(), lead_w: Vec::new(), playout: 0, horizon: 1, lead_product: false, lead_plain: false, plain_n: 0, plain_keep: 0 }
    }
}

/// Unit hit points and expected hits per round (crude table; only a proxy for the option features).
fn unit_stats(unit: &str) -> (f32, f32) {
    if unit.contains("war_sun") || unit.contains("warsun") {
        (2.0, 2.4)
    } else if unit.contains("dreadnought") {
        (2.0, 0.6)
    } else if unit.contains("flagship") {
        (2.0, 1.0)
    } else if unit.contains("carrier") {
        (1.0, 0.2)
    } else if unit.contains("cruiser") {
        (1.0, 0.4)
    } else if unit.contains("destroyer") || unit.ends_with("fighter") {
        (1.0, 0.2)
    } else if unit.contains("mech") {
        (2.0, 0.5)
    } else {
        (1.0, 0.3)
    }
}

/// Number of option feature columns of the production kind.
pub const PROD_FEATS: usize = 16;

/// The option features of a production bundle (relative to the rule bundle where named `d_`): spent, units, ground, fighters, mid ships,
/// capital ships, capital money, hit points, expected hits, then deltas to the rule bundle (spent, units, ground, ships, capital, hp,
/// hits), the lowest budget level that gives the bundle, whether it is "save". Computed from the bundle and the unit prices only.
#[must_use]
pub fn prod_features(seq: &[String], rule: &[String], costs: &[(String, i64)], min_budget: f32) -> Vec<f32> {
    let agg = |s: &[String]| {
        let (mut spent, mut units, mut g, mut f, mut m, mut c, mut cc, mut hp, mut hits) = (0f32, 0f32, 0f32, 0f32, 0f32, 0f32, 0f32, 0f32, 0f32);
        for k in s {
            let (n, unit, class) = classify(k);
            let cost = costs.iter().find(|(a, _)| a == k).map_or(0, |(_, c)| *c) as f32;
            let n = n as f32;
            spent += cost;
            units += n;
            let (h, x) = unit_stats(unit);
            hp += h * n;
            hits += x * n;
            match class {
                Class::Ground => g += n,
                Class::Fighter => f += n,
                Class::Mid => m += n,
                Class::Capital => {
                    c += n;
                    cc += cost;
                }
                Class::Other => {}
            }
        }
        [spent, units, g, f, m, c, cc, hp, hits]
    };
    let a = agg(seq);
    let r = agg(rule);
    vec![
        a[0] / 10.0, a[1] / 5.0, a[2] / 5.0, a[3] / 5.0, a[4] / 3.0, a[5] / 2.0, a[6] / 10.0, a[7] / 6.0, a[8] / 3.0,
        (a[0] - r[0]) / 10.0, (a[1] - r[1]) / 5.0, (a[2] - r[2]) / 5.0, ((a[3] + a[4] + a[5]) - (r[3] + r[4] + r[5])) / 5.0, (a[5] - r[5]) / 2.0, (a[7] - r[7]) / 6.0,
        min_budget / 20.0,
    ]
}

/// One option of a production window.
#[derive(Debug, Clone)]
pub struct ProdOpt {
    pub seq: Vec<String>,
    /// The lowest budget level that gives this bundle (`21` = unlimited only).
    pub min_budget: i64,
    pub spent: i64,
    pub is_rule: bool,
}

/// The distinct bundles of the budgets b = 0..=20 and unlimited at the window that starts at `pos` (the rule bundle always among them),
/// the unit prices and the number of legal bundles.
#[must_use]
pub fn prod_options(pos: &Position, seat: u8) -> (Vec<ProdOpt>, Vec<(String, i64)>, usize) {
    let (leaves, costs): (Vec<Leaf>, _) = enumerate(pos, seat, 3000);
    let greedy = crate::budget::rule_greedy(pos, seat);
    let rule = rule_bundle(pos, seat);
    let spent_of = |s: &[String]| s.iter().map(|k| costs.iter().find(|(a, _)| a == k).map_or(0, |(_, c)| *c)).sum::<i64>();
    let mut out: Vec<ProdOpt> = Vec::new();
    let mut add = |seq: Vec<String>, b: i64, out: &mut Vec<ProdOpt>| {
        if !out.iter().any(|o| o.seq == seq) {
            let spent = spent_of(&seq);
            out.push(ProdOpt { seq, min_budget: b, spent, is_rule: false });
        }
    };
    for b in 0..=20 {
        add(crate::budget::bundle_for_budget(&leaves, &costs, &greedy, Some(b)), b, &mut out);
    }
    add(crate::budget::bundle_for_budget(&leaves, &costs, &greedy, None), 21, &mut out);
    add(rule.clone(), 21, &mut out);
    for o in &mut out {
        o.is_rule = o.seq == rule;
    }
    (out, costs, leaves.len())
}

/// The position right after the window if `bundle` is bought (picks in sorted order, payments and placements by the rule bot): the first
/// question after the window.
#[must_use]
pub fn prod_afterstate(pos: &Position, seat: u8, bundle: &[String]) -> Option<Position> {
    let mut p = pos.fork();
    let mut picks: Vec<String> = bundle.to_vec();
    picks.sort();
    let mut it = picks.into_iter();
    loop {
        let q = quest(&p)?;
        if !q.is_produce() {
            return Some(p);
        }
        let idx = it
            .next()
            .and_then(|want| q.labels.iter().position(|l| parse_label(l).is_some_and(|(k, _)| k == want)))
            .or_else(|| q.labels.iter().position(|l| l.contains("nothing further")))?;
        p.answer_index(idx).ok()?;
        if !advance_pub(&mut p, seat) {
            return Some(p);
        }
    }
}

/// The answer that buys `n` tokens at a Leadership question of `seat` (the yes/no of a secondary, or the purchase question; for the
/// yes/no `n >= 1` is "yes" and the purchase question follows). The lead atom is the rule bot's own first atom, then the canonical fill.
///
/// # Errors
/// No payable set for `n` tokens, or not a Leadership question.
pub fn lead_decision(pos: &Position, choice: &Choice, q: &Q, n: u8) -> Result<(Decision, i64), String> {
    let is_yesno = q.ids.iter().any(|i| i == "yes") && q.ids.iter().any(|i| i == "no");
    if is_yesno {
        let id = if n == 0 { "no" } else { "yes" };
        return Ok((Decision { answer: Answer::Id(id.to_owned()), memory: None }, i64::from(n.min(1))));
    }
    let Ask::Production(PAsk::Purchase(ask)) = choice.ask else { return Err("not a purchase question".into()) };
    let atoms: Vec<POpt> = choice.opts.iter().filter_map(|o| if let Opt::Production(p) = o { Some(*p) } else { None }).collect();
    let n = n.clamp(ask.min, ask.max);
    if n == 0 {
        let pick = choice.decline_index().and_then(|i| choice.pick(i)).ok_or("no decline")?;
        return Ok((Decision { answer: Answer::Pick(pick), memory: None }, 0));
    }
    let lead = RuleBotAgent::seeing().decide(pos, choice).ok().and_then(|d| match d.answer {
        Answer::Id(id) => q.ids.iter().position(|x| *x == id),
        Answer::Index(i) => Some(i),
        Answer::Pick(_) => None,
    });
    let first = lead.map_or(0, |i| choice.opts.iter().take(i).filter(|o| matches!(o, Opt::Production(_))).count());
    let set = production::purchase_set(&ask, &atoms, n, first).or_else(|| production::purchase_set(&ask, &atoms, n, 0)).ok_or_else(|| format!("no payable set for {n} tokens"))?;
    Ok((Decision { answer: Answer::Pick(Pick::Opt(Opt::Production(POpt::Set(set)))), memory: None }, i64::from(n)))
}

/// What a Leadership point offers: `(max tokens, kind)` from the rendered question (see [`crate::budget::lead_point`]).
#[must_use]
pub fn lead_max(pos: &Position) -> Option<(&'static str, i64, i64, i64)> {
    crate::budget::lead_point(pos)
}

/// The position after buying `n` tokens at the Leadership question of `pos` (yes then purchase for a secondary), with the bought tokens
/// allocated by the rule bot (the `gain_command_token` questions of the seat answered), and the tokens bought.
#[must_use]
pub fn lead_afterstate(pos: &Position, seat: u8, n: u8) -> Option<(Position, i64)> {
    let mut p = pos.fork();
    let mut bought = 0;
    let mut done_buy = false;
    for _ in 0..40 {
        let Node::Decide(choice) = p.node() else { return Some((p, bought)) };
        let choice = choice.clone();
        let q = quest(&p)?;
        if choice.actor.0 == seat && q.subtype == "buy_token_with_influence" && !done_buy {
            let (d, b) = lead_decision(&p, &choice, &q, n).ok()?;
            let is_yesno = q.ids.iter().any(|i| i == "yes") && q.ids.iter().any(|i| i == "no");
            bought = bought.max(b);
            if !is_yesno || n == 0 {
                done_buy = true;
            }
            p.apply(d).ok()?;
        } else if done_buy && choice.actor.0 == seat && q.subtype == "gain_command_token" {
            let d = RuleBotAgent::seeing().decide(&p, &choice).ok()?;
            p.apply(d).ok()?;
        } else {
            return Some((p, bought));
        }
    }
    None
}

/// Mean (win probability, VP) of `seat` after `k` forked playouts of the rule bot (all seats, chance re-seeded by salt) from `after` to the
/// end of `rounds` rounds (or the end of the game), the net scoring the position reached.
pub fn playout_value(ev: &mut NetEvaluator, after: &Position, seat: u8, k: u32, rounds: u32) -> Option<(f32, f32)> {
    let stop_round = after.round() + rounds;
    let (mut p_sum, mut v_sum, mut n) = (0.0, 0.0, 0.0);
    for salt in 1..=u64::from(k) {
        let mut p = after.fork();
        p.reseed_chance(salt);
        let mut agent = RuleBotAgent::seeing();
        let mut steps = 0;
        loop {
            steps += 1;
            if steps > 4000 || p.round() >= stop_round {
                break;
            }
            let Node::Decide(choice) = p.node() else { break };
            let choice = choice.clone();
            let Ok(d) = agent.decide(&p, &choice) else { return None };
            if p.apply(d).is_err() {
                return None;
            }
        }
        match p.node() {
            Node::End => {
                let o = p.outcome();
                let (z, vp) = crate::seats::score(&o);
                p_sum += z.get(usize::from(seat)).copied().unwrap_or(0.0);
                v_sum += vp.get(usize::from(seat)).copied().unwrap_or(0.0);
            }
            Node::Decide(_) => {
                let (pw, vp) = ev.seat_value(&p, seat).ok()?;
                p_sum += pw;
                v_sum += vp;
            }
            _ => return None,
        }
        n += 1.0;
    }
    (n > 0.0).then(|| (p_sum / n, v_sum / n))
}

/// Number of option feature columns of the Leadership kind.
pub const LEAD_FEATS: usize = 12;

fn seat_facts(pos: &Position, seat: u8) -> (f32, f32, f32, f32, f32, f32) {
    let seen = pos.seen_for(ti4_engine_core::Seat(seat));
    let (tg, tac, fl, st) = seen.seat(ti4_engine_core::Seat(seat)).map_or((0, 0, 0, 0), |v| (v.trade_goods, v.tactic_tokens, v.fleet_tokens, v.strategic_tokens));
    let ready = crate::budget::ready_planets(pos, seat);
    let inf: i64 = ready.iter().map(|(_, _, i)| *i).sum();
    let res: i64 = ready.iter().map(|(_, r, _)| *r).sum();
    (tg as f32, tac as f32, fl as f32, st as f32, inf as f32, res as f32)
}

/// The option features of a Leadership purchase (`before` the point, `after` the afterstate): tokens bought, influence spent (3 per token),
/// trade goods, tactic / fleet / strategy tokens after, the three token deltas, ready influence and resources after, round, passes so far
/// is left to the net (the afterstate encodes it).
#[must_use]
pub fn lead_features(before: &Position, after: &Position, seat: u8, bought: i64, max: i64) -> Vec<f32> {
    let b = seat_facts(before, seat);
    let a = seat_facts(after, seat);
    vec![
        bought as f32 / 7.0, (bought * 3) as f32 / 21.0, a.0 / 10.0, a.1 / 6.0, a.2 / 6.0, a.3 / 4.0, (a.1 - b.1) / 6.0, (a.2 - b.2) / 6.0, (a.3 - b.3) / 4.0,
        a.4 / 10.0, a.5 / 10.0, max as f32 / 7.0,
    ]
}

/// Per-game counters of the chooser.
#[derive(Debug, Clone, Default)]
pub struct ChooseStats {
    pub prod_windows: u64,
    pub prod_chosen: u64,
    pub prod_deviated: u64,
    pub prod_options: u64,
    pub lead_points: u64,
    pub lead_deviated: u64,
    pub lead_options: u64,
}

/// The value nets and settings of one seat's chooser.
pub struct Chooser {
    pub spec: ChooseSpec,
    prod_ev: Option<NetEvaluator>,
    lead_ev: Option<NetEvaluator>,
    pub stats: ChooseStats,
}

impl Chooser {
    #[must_use]
    pub fn new(spec: ChooseSpec, seat_net: Option<Arc<Net>>) -> Self {
        let prod_ev = spec.prod.then(|| spec.prod_net.clone().or_else(|| seat_net.clone())).flatten().map(NetEvaluator::new);
        let lead_ev = spec.lead.then(|| spec.lead_net.clone().or(seat_net)).flatten().map(NetEvaluator::new);
        Self { spec, prod_ev, lead_ev, stats: ChooseStats::default() }
    }

    #[must_use]
    pub fn wants_prod(&self) -> bool {
        self.prod_ev.is_some()
    }

    #[must_use]
    pub fn wants_lead(&self) -> bool {
        self.lead_ev.is_some()
    }

    /// Any Leadership override (a head, the product bot's count, or the plain rule).
    #[must_use]
    pub fn leads(&self) -> bool {
        self.lead_ev.is_some() || self.spec.lead_product || self.spec.lead_plain
    }

    /// Choose a production bundle at the window start `pos`: `(bundle to play, log fields)`; `None` for the rule bot's own answers.
    pub fn choose_prod(&mut self, pos: &Position, seat: u8) -> Option<(Option<Vec<String>>, Value)> {
        let (opts, costs, leaves) = prod_options(pos, seat);
        let rule = opts.iter().find(|o| o.is_rule)?.clone();
        let ev = self.prod_ev.as_mut()?;
        let mut rows = Vec::new();
        let (mut best, mut best_s) = (None::<usize>, f32::MIN);
        let mut rule_s = 0.0;
        let w = self.spec.prod_w.clone();
        for (i, o) in opts.iter().enumerate() {
            let Some(after) = prod_afterstate(pos, seat, &o.seq) else { continue };
            let val = if self.spec.playout > 0 { playout_value(ev, &after, seat, self.spec.playout, self.spec.horizon) } else { ev.seat_value(&after, seat).ok() };
            let Some((p, vp)) = val else { continue };
            let f = prod_features(&o.seq, &rule.seq, &costs, o.min_budget as f32);
            let lin: f32 = w.iter().zip(&f).map(|(a, b)| a * b).sum();
            let s = p + self.spec.prod_vp_w * vp / 10.0 + lin;
            if o.is_rule {
                rule_s = s;
            }
            rows.push((i, s, p, vp));
            if s > best_s {
                best_s = s;
                best = Some(i);
            }
        }
        self.stats.prod_windows += 1;
        self.stats.prod_options += rows.len() as u64;
        let best = best?;
        let pick = if best_s > rule_s + self.spec.prod_margin { best } else { opts.iter().position(|o| o.is_rule)? };
        let dev = !opts[pick].is_rule;
        if dev {
            self.stats.prod_deviated += 1;
        }
        self.stats.prod_chosen += 1;
        let log = json!({"options": rows.iter().map(|(i, s, p, vp)| json!({"seq": opts[*i].seq, "b": opts[*i].min_budget, "spent": opts[*i].spent, "score": s, "p": p, "vp": vp})).collect::<Vec<_>>(),
            "pick": opts[pick].seq, "pick_b": opts[pick].min_budget, "deviated": dev, "rule_spent": rule.spent, "legal": leaves});
        Some((dev.then(|| opts[pick].seq.clone()), log))
    }

    /// Choose the number of tokens at the Leadership question at `pos`; `None` when the options are not scorable (rule bot answers).
    pub fn choose_lead(&mut self, pos: &Position, seat: u8, rule_tokens: u8) -> Option<(u8, Value)> {
        let (kind, max, _avail, _goods) = lead_max(pos)?;
        let top = max.clamp(0, 7);
        let ev = self.lead_ev.as_mut()?;
        let mut ns: Vec<u8> = (0..=top).map(|n| u8::try_from(n).unwrap_or(0)).collect();
        if max > 7 {
            ns.push(u8::try_from(max.min(250)).unwrap_or(7));
        }
        if !ns.contains(&rule_tokens) {
            ns.push(rule_tokens);
        }
        let mut rows = Vec::new();
        let mut rule_s = None;
        let (mut best, mut best_s) = (None, f32::MIN);
        let w = self.spec.lead_w.clone();
        for &n in &ns {
            let Some((after, bought)) = lead_afterstate(pos, seat, n) else { continue };
            let val = if self.spec.playout > 0 { playout_value(ev, &after, seat, self.spec.playout, self.spec.horizon) } else { ev.seat_value(&after, seat).ok() };
            let Some((p, vp)) = val else { continue };
            let f = lead_features(pos, &after, seat, bought, max);
            let lin: f32 = w.iter().zip(&f).map(|(a, b)| a * b).sum();
            let s = p + self.spec.lead_vp_w * vp / 10.0 + lin;
            if n == rule_tokens {
                rule_s = Some(s);
            }
            rows.push((n, bought, s, p, vp, f));
            if s > best_s {
                best_s = s;
                best = Some(n);
            }
        }
        let rule_s = rule_s?;
        self.stats.lead_points += 1;
        self.stats.lead_options += rows.len() as u64;
        let pick = if best_s > rule_s + self.spec.lead_margin { best? } else { rule_tokens };
        if pick != rule_tokens {
            self.stats.lead_deviated += 1;
        }
        let log = json!({"kind": kind, "max": max, "rule": rule_tokens, "pick": pick,
            "options": rows.iter().map(|(n, b, s, p, vp, f)| json!({"n": n, "bought": b, "score": s, "p": p, "vp": vp, "f": f})).collect::<Vec<_>>()});
        Some((pick, log))
    }
}

/// The tokens the product's bot buys at the purchase question of `pos` (`ti4_rule_bot::multi_answer`, the path the product uses; the MCTS stack
/// answers with one atom instead).
#[must_use]
pub fn product_tokens(pos: &Position) -> Option<u8> {
    let rendered = pos.rendered()?;
    let t = pos.table();
    let seen = pos.seen()?;
    let view = ti4_rule_bot_typed::seen_view::SeenView::new(&seen, &t.owners, t.content, t.sources, Some(&t.galaxy));
    let id = ti4_rule_bot::multi_answer(&rendered, &view)?;
    id.split('+').find_map(|p| p.strip_prefix("buy:")?.parse().ok())
}
