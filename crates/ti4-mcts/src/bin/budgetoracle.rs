//! The budget headroom oracle (docs/MCTS_BUDGET_STUDY.md). Replays a recorded table game to a decision point of the net seat, plays every
//! option K times with re-seeded chance (the same salts for every option), writes one JSON line per option.
//!
//! ```text
//! budgetoracle scan --seed N --seats "..." --seat S [--bot-version 7]
//!     one line per production window ("prod"), Leadership purchase point ("lead") and first action menu of a round ("round")
//! budgetoracle headroom --arm lead|prod --seed N --seats "..." --seat S --at A[,B] --out FILE [--k 8]
//! ```
use std::cell::RefCell;
use std::io::Write as _;
use std::rc::Rc;

use serde_json::{Value, json};
use ti4_engine_core::choice::Choice;
use ti4_engine_search::agent::{Answer, Applied, Decision, SeatAgent};
use ti4_engine_search::driver::{Limits, Record, play, replay};
use ti4_engine_search::{Node, Position, mcts_spec, start};
use ti4_mcts::budget::{LeadAgent, Plan, PlanAgent, PlanStats, assignments, bundle_for_budget, lead_point, ready_planets, rule_greedy};
use ti4_mcts::prodplan::{ProdAgent, enumerate, quest};
use ti4_mcts::seats::{NetCache, SeatSpec, bot_version_from_args, build_agents, play_table_wrapped, score};

#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;

struct Tape {
    seat: u8,
    inner: Box<dyn SeatAgent>,
    tape: Rc<RefCell<Vec<(u8, Decision)>>>,
}

impl SeatAgent for Tape {
    fn decide(&mut self, pos: &Position, choice: &Choice) -> Result<Decision, String> {
        let _ = pos.rendered();
        let d = self.inner.decide(pos, choice)?;
        self.tape.borrow_mut().push((self.seat, d.clone()));
        Ok(d)
    }
    fn observe(&mut self, pos: &Position, applied: &Applied) {
        self.inner.observe(pos, applied);
    }
}

fn fail(e: impl std::fmt::Display) -> ! {
    eprintln!("{e}");
    std::process::exit(2)
}

fn original(seed: u64, specs: &[SeatSpec], limits: Limits) -> (Vec<(u8, Decision)>, Vec<String>, Vec<i16>) {
    let tape: Rc<RefCell<Vec<(u8, Decision)>>> = Rc::default();
    let t2 = tape.clone();
    let g = play_table_wrapped(seed, specs, limits, move |seat, inner| Box::new(Tape { seat, inner, tape: t2.clone() }) as Box<dyn SeatAgent>).unwrap_or_else(|e| fail(e));
    eprintln!("original: factions {:?} vp {:?} round {} decisions {}", g.factions, g.outcome.vp, g.outcome.round, g.decisions);
    let t = tape.borrow().clone();
    (t, g.factions, g.outcome.vp.clone())
}

fn position_at(seed: u64, tape: &[(u8, Decision)], at: usize) -> Position {
    let mut pos = start(&mcts_spec(seed)).unwrap_or_else(|e| fail(e));
    let recs: Vec<Record> = tape[..at - 1].iter().map(|(s, d)| Record { seat: *s, answer: d.answer.clone() }).collect();
    replay(&mut pos, &recs).unwrap_or_else(|e| fail(e));
    pos
}

fn apply_answer(pos: &mut Position, a: &Answer) -> Result<(), String> {
    match a {
        Answer::Pick(p) => pos.answer(*p),
        Answer::Index(k) => pos.answer_index(*k),
        Answer::Id(id) => pos.answer_id(id),
    }
    .map_err(|e| e.to_string())
}

/// One option of a window: its name, the parameter shown in the output, and how it wraps the seat's agent.
struct OptSpec {
    name: String,
    param: Value,
    /// Tokens (lead) or the bundle (prod); `None` = the unforced rule bot.
    lead: Option<u8>,
    bundle: Option<Vec<String>>,
    plan: Option<Plan>,
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let mode = args.get(1).cloned().unwrap_or_else(|| fail("scan | headroom"));
    let get = |f: &str| args.iter().position(|a| a == f).and_then(|i| args.get(i + 1)).cloned();
    let _ = bot_version_from_args(&args).unwrap_or_else(|e| fail(e));
    let seed: u64 = get("--seed").and_then(|v| v.parse().ok()).unwrap_or_else(|| fail("--seed"));
    let seat: u8 = get("--seat").and_then(|v| v.parse().ok()).unwrap_or_else(|| fail("--seat"));
    let limits = Limits { max_steps: 20_000, max_rounds: get("--max-rounds").and_then(|v| v.parse().ok()).unwrap_or(12) };
    let mut nets = NetCache::default();
    let specs: Vec<SeatSpec> = get("--seats").unwrap_or_else(|| fail("--seats")).split(';').map(|s| SeatSpec::parse(s, &mut nets).unwrap_or_else(|e| fail(e))).collect();
    if ti4_mcts::seats::bot_version() != 0 {
        ti4_mcts::seats::install_tuning();
    }
    let (tape, factions, orig_vp) = original(seed, &specs, limits);
    match mode.as_str() {
        "scan" => scan(seed, seat, &tape, &factions, &orig_vp),
        "trace" => trace(seed, seat, &tape, &factions),
        "headroom" => headroom(&args, seed, seat, &specs, &tape, &factions, &orig_vp, limits),
        _ => fail("scan | headroom"),
    }
}

fn scan(seed: u64, seat: u8, tape: &[(u8, Decision)], factions: &[String], vp: &[i16]) {
    let mut pos = start(&mcts_spec(seed)).unwrap_or_else(|e| fail(e));
    let faction = factions.get(usize::from(seat)).cloned().unwrap_or_default();
    let mut last_round_menu = 0u32;
    for (n, (s, d)) in tape.iter().enumerate() {
        if *s == seat {
            let base = |arm: &str| json!({"arm": arm, "seed": seed, "seat": seat, "at": n + 1, "round": pos.round(), "faction": faction, "vp": vp});
            if let Some(q) = quest(&pos) {
                if q.is_window_start() {
                    let mut v = base("prod");
                    v["slots"] = json!(q.prompt);
                    println!("{v}");
                }
                if q.subtype == "action_menu" && pos.round() != last_round_menu {
                    last_round_menu = pos.round();
                    let mut v = base("round");
                    let rp = ti4_mcts::budget::ready_planets(&pos, seat);
                    v["ready"] = json!(rp.len());
                    v["ready_res"] = json!(rp.iter().map(|x| x.1).sum::<i64>());
                    v["ready_inf"] = json!(rp.iter().map(|x| x.2).sum::<i64>());
                    println!("{v}");
                }
            }
            if let Some((kind, max, avail, goods)) = lead_point(&pos) {
                let mut v = base("lead");
                v["kind"] = json!(kind);
                v["max"] = json!(max);
                v["influence"] = json!(avail);
                v["goods"] = json!(goods);
                println!("{v}");
            }
        }
        if let Err(e) = apply_answer(&mut pos, &d.answer) {
            fail(format!("replay {n}: {e}"));
        }
    }
}

#[allow(clippy::too_many_arguments, clippy::too_many_lines)]
fn headroom(args: &[String], seed: u64, seat: u8, specs: &[SeatSpec], tape: &[(u8, Decision)], factions: &[String], orig_vp: &[i16], limits: Limits) {
    let get = |f: &str| args.iter().position(|a| a == f).and_then(|i| args.get(i + 1)).cloned();
    let arm = get("--arm").unwrap_or_else(|| fail("--arm lead|prod"));
    let ats: Vec<usize> = get("--at").unwrap_or_else(|| fail("--at")).split(',').filter_map(|v| v.parse().ok()).collect();
    let k: u64 = get("--k").and_then(|v| v.parse().ok()).unwrap_or(8);
    let out = get("--out").unwrap_or_else(|| fail("--out"));
    let mut sink_file = std::fs::OpenOptions::new().create(true).append(true).open(&out).unwrap_or_else(|e| fail(format!("{out}: {e}")));
    let faction = factions.get(usize::from(seat)).cloned().unwrap_or_default();
    for at in ats {
        let pos = position_at(seed, tape, at);
        let Node::Decide(c) = pos.node() else { fail("no question at --at") };
        if c.actor.0 != seat {
            fail("the question at --at is not the seat's");
        }
        // Play one option for all salts.
        let play_opt = |o: &OptSpec| -> Vec<Value> {
            let mut salts = Vec::new();
            for salt in 1..=k {
                let mut p = pos.fork();
                p.reseed_chance(salt);
                let realized: Rc<RefCell<Vec<Value>>> = Rc::default();
                let r2 = realized.clone();
                let pstats: Rc<RefCell<PlanStats>> = Rc::default();
                let ps2 = pstats.clone();
                let round_now = pos.round();
                let (mut agents, any) = build_agents(seed, specs, salt, |s, a| {
                    if s != seat {
                        return a;
                    }
                    match arm.as_str() {
                        "plan" => Box::new(PlanAgent::new(s, a, o.plan.clone(), if o.plan.is_none() { Some(round_now) } else { None }, ps2.clone())),
                        "lead" => Box::new(LeadAgent::new(s, a, o.lead, r2.clone())),
                        _ => match &o.bundle {
                            Some(b) => {
                                let mut pa = ProdAgent::new(s, seed, a);
                                pa.force = Some(b.clone());
                                pa.sink = Some(r2.clone());
                                Box::new(pa)
                            }
                            None => {
                                let mut pa = ProdAgent::new(s, seed, a);
                                pa.sink = Some(r2.clone());
                                Box::new(pa)
                            }
                        },
                    }
                });
                let ended = play(&mut p, &mut agents, limits, any, |_, _| {});
                drop(agents);
                let (z, vp) = score(&ended.outcome);
                let first = realized.borrow().first().cloned();
                salts.push(json!({"salt": salt, "vp": vp, "z": z, "round": ended.outcome.round, "finished": ended.outcome.finished, "error": ended.error, "realized": first, "plan": plan_json(&pstats.borrow())}));
            }
            salts
        };
        let mut head = json!({"kind": "window", "arm": arm, "seed": seed, "seat": seat, "faction": faction, "at": at, "round": pos.round(), "orig_vp": orig_vp, "factions": factions, "k": k});
        let mut opts: Vec<OptSpec> = Vec::new();
        // The reference: the unforced rule bot.
        opts.push(OptSpec { name: "rule".into(), param: Value::Null, lead: None, bundle: None, plan: None });
        let mut aliases: Vec<(String, String)> = Vec::new();
        let rule_salts = play_opt(&opts[0]);
        match arm.as_str() {
            "lead" => {
                let (kind, max, avail, goods) = lead_point(&pos).unwrap_or_else(|| fail("not a Leadership point"));
                let rule_n = rule_salts.first().and_then(|s| s["realized"]["tokens"].as_i64()).unwrap_or(0);
                head["lead"] = json!({"kind": kind, "max": max, "influence": avail, "goods": goods, "rule_tokens": rule_n});
                let mut ns: Vec<i64> = (0..=max.min(7)).collect();
                if max > 7 {
                    ns.push(max);
                }
                for n in ns {
                    let name = if n == max && max > 7 { "unl".to_owned() } else { format!("t{}", 3 * n) };
                    if n == rule_n {
                        aliases.push((name, "rule".into()));
                        continue;
                    }
                    opts.push(OptSpec { name, param: json!({"tokens": n, "influence": 3 * n}), lead: Some(u8::try_from(n).unwrap_or(u8::MAX)), bundle: None, plan: None });
                }
            }
            "plan" => {
                let ready = ready_planets(&pos, seat);
                if std::env::var_os("TI4_PLANDEBUG").is_some() {
                    let seen = pos.seen_for(ti4_engine_core::Seat(seat));
                    eprintln!("controlled {:?} ready {:?} node {:?}", seen.controlled_planets(ti4_engine_core::Seat(seat)).as_slice().iter().map(|(_, p)| (format!("{p:?}"), seen.planet_is_ready(*p))).collect::<Vec<_>>(), ready.len(), quest(&pos).map(|q| q.subtype));
                }
                let used = &rule_salts.first().map(|s| s["plan"]["used"].clone()).unwrap_or(Value::Null);
                let names = |k: &str| -> Vec<String> { used[k].as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_owned)).collect()).unwrap_or_default() };
                let imp = [names("Production"), names("Research"), names("Leadership")];
                let by_name = |l: &[String]| -> Vec<_> { ready.iter().filter(|(p, _, _)| l.contains(&format!("{p:?}"))).map(|(p, _, _)| *p).collect() };
                let implicit = [by_name(&imp[0]), by_name(&imp[1]), by_name(&imp[2])];
                let cap: usize = get("--max-cands").and_then(|v| v.parse().ok()).unwrap_or(40);
                let (cands, st) = assignments(&ready, pos.round(), Some(implicit), cap, seed ^ at as u64);
                let tg = ti4_mcts::budget::trade_goods_of(&pos, seat);
                head["plan"] = json!({"planets": ready.iter().map(|(p, r, i)| json!({"p": format!("{p:?}"), "res": r, "inf": i})).collect::<Vec<_>>(), "tg": tg, "rule_used": used,
                    "assignments": st.all, "triples": st.triples, "kept_reps": st.kept_reps, "kept_variants": st.kept_variants, "cands": cands.len()});
                for c in cands {
                    let fmt = |l: &[ti4_engine_core::generated::Planet]| l.iter().map(|p| format!("{p:?}")).collect::<Vec<_>>();
                    opts.push(OptSpec { name: c.name.clone(), param: json!({"kind": c.kind, "P": fmt(&c.plan.production), "R": fmt(&c.plan.research), "L": fmt(&c.plan.leadership), "triple": [c.triple.0, c.triple.1, c.triple.2], "given_up": c.given_up}), lead: None, bundle: None, plan: Some(c.plan) });
                }
            }
            _ => {
                let (leaves, costs) = enumerate(&pos, seat, 3000);
                let greedy = rule_greedy(&pos, seat);
                let rule_spent: i64 = greedy.iter().map(|g| costs.iter().find(|(a, _)| a == g).map_or(0, |(_, c)| *c)).sum();
                let mut rule_sorted = greedy.clone();
                rule_sorted.sort();
                head["prod"] = json!({"leaves": leaves.len(), "rule": rule_sorted, "rule_spent": rule_spent, "slots": quest(&pos).map(|q| q.prompt)});
                let mut seen: Vec<(Vec<String>, String)> = vec![(rule_sorted.clone(), "rule".to_owned())];
                let mut budgets: Vec<Option<i64>> = (0..=20).map(Some).collect();
                budgets.push(None);
                for b in budgets {
                    let name = b.map_or_else(|| "unl".to_owned(), |b| format!("b{b}"));
                    let bundle = bundle_for_budget(&leaves, &costs, &greedy, b);
                    if let Some((_, nm)) = seen.iter().find(|(s, _)| *s == bundle) {
                        aliases.push((name, nm.clone()));
                        continue;
                    }
                    let spent: i64 = bundle.iter().map(|g| costs.iter().find(|(a, _)| a == g).map_or(0, |(_, c)| *c)).sum();
                    seen.push((bundle.clone(), name.clone()));
                    opts.push(OptSpec { name, param: json!({"budget": b, "bundle": bundle, "spent": spent}), lead: None, bundle: Some(bundle), plan: None });
                }
            }
        }
        writeln!(sink_file, "{head}").ok();
        for (i, o) in opts.iter().enumerate() {
            let salts = if i == 0 { rule_salts.clone() } else { play_opt(o) };
            let n = salts.len().max(1) as f64;
            let mean = |key: &str| salts.iter().map(|s| s[key].get(usize::from(seat)).and_then(Value::as_f64).unwrap_or(0.0)).sum::<f64>() / n;
            writeln!(sink_file, "{}", json!({"kind": "cand", "arm": arm, "seed": seed, "at": at, "name": o.name, "param": o.param, "salts": salts, "mean_vp": mean("vp"), "mean_z": mean("z")})).ok();
        }
        for (a, b) in aliases {
            writeln!(sink_file, "{}", json!({"kind": "alias", "arm": arm, "seed": seed, "at": at, "name": a, "same_as": b})).ok();
        }
        writeln!(sink_file, "{}", json!({"kind": "done", "seed": seed, "at": at})).ok();
    }
}

/// Per round: how the seat's money and planets change between its decisions in the action phase (docs/MCTS_BUDGET_STUDY.md, re-plan
/// triggers). One JSON line per round.
fn trace(seed: u64, seat: u8, tape: &[(u8, Decision)], factions: &[String]) {
    use ti4_engine_core::Seat;
    use ti4_engine_core::query::economy::Spend;
    let mut pos = start(&mcts_spec(seed)).unwrap_or_else(|e| fail(e));
    let faction = factions.get(usize::from(seat)).cloned().unwrap_or_default();
    #[derive(Default, Clone)]
    struct Snap {
        round: u32,
        planets: Vec<String>,
        exhausted: Vec<String>,
        tg: i64,
        res: i64,
        inf: i64,
    }
    #[derive(Default)]
    struct R {
        start_res: Option<i64>,
        start_inf: Option<i64>,
        first_window_res: Option<i64>,
        windows: u32,
        lead: u32,
        lost: u32,
        gained: u32,
        readied: u32,
        ready_events: u32,
        tg_up: u32,
        tg_down: u32,
        decisions: u32,
        res_before_each_window: Vec<i64>,
    }
    let mut rounds: std::collections::BTreeMap<u32, R> = std::collections::BTreeMap::new();
    let mut prev: Option<Snap> = None;
    let mut last_round = 0;
    for (n, (s, d)) in tape.iter().enumerate() {
        if *s == seat && matches!(pos.node(), Node::Decide(_)) {
            let v = rjson_phase(&pos);
            if v.as_deref() == Some("action") {
                let round = pos.round();
                let seen = pos.seen_for(Seat(seat));
                let ctrl = seen.controlled_planets(Seat(seat));
                let snap = Snap {
                    round,
                    planets: ctrl.as_slice().iter().map(|(_, p)| format!("{p:?}")).collect(),
                    exhausted: ctrl.as_slice().iter().filter(|(_, p)| !seen.planet_is_ready(*p)).map(|(_, p)| format!("{p:?}")).collect(),
                    tg: seen.seat(Seat(seat)).map_or(0, |v| i64::from(v.trade_goods)),
                    res: seen.available_spend(Seat(seat), Spend::Resources),
                    inf: seen.available_spend(Seat(seat), Spend::Influence),
                };
                let r = rounds.entry(round).or_default();
                r.decisions += 1;
                if round != last_round {
                    last_round = round;
                    r.start_res = Some(snap.res);
                    r.start_inf = Some(snap.inf);
                }
                if let Some(q) = quest(&pos) {
                    if q.is_window_start() {
                        r.windows += 1;
                        r.res_before_each_window.push(snap.res);
                        if r.first_window_res.is_none() {
                            r.first_window_res = Some(snap.res);
                        }
                    }
                }
                if let Some(q) = quest(&pos) {
                    if q.subtype.starts_with("pay") && std::env::var_os("TI4_PAYDEBUG").is_some() {
                        eprintln!("PAY {} | {} | {:?}", q.subtype, q.prompt, ti4_mcts::budget::rjson(&pos).pointer("/details").map(|d| d.to_string().chars().take(160).collect::<String>()));
                    }
                }
                if lead_point(&pos).is_some() {
                    r.lead += 1;
                }
                if let Some(p) = &prev {
                    if p.round == round {
                        r.lost += p.planets.iter().filter(|x| !snap.planets.contains(x)).count() as u32;
                        r.gained += snap.planets.iter().filter(|x| !p.planets.contains(x)).count() as u32;
                        let ready: u32 = p.exhausted.iter().filter(|x| snap.planets.contains(x) && !snap.exhausted.contains(x)).count() as u32;
                        r.readied += ready;
                        r.ready_events += u32::from(ready > 0);
                        r.tg_up += u32::from(snap.tg > p.tg);
                        r.tg_down += u32::from(snap.tg < p.tg);
                    }
                }
                prev = Some(snap);
            }
        }
        if let Err(e) = apply_answer(&mut pos, &d.answer) {
            fail(format!("replay {n}: {e}"));
        }
    }
    for (round, r) in rounds {
        println!("{}", json!({"seed": seed, "faction": faction, "round": round, "start_res": r.start_res, "start_inf": r.start_inf, "first_window_res": r.first_window_res, "windows": r.windows, "lead_points": r.lead,
            "lost": r.lost, "gained": r.gained, "readied": r.readied, "ready_events": r.ready_events, "tg_up": r.tg_up, "tg_down": r.tg_down, "decisions": r.decisions, "res_before_windows": r.res_before_each_window}));
    }
}

fn rjson_phase(pos: &Position) -> Option<String> {
    ti4_mcts::budget::rjson(pos).pointer("/context/phase").and_then(Value::as_str).map(str::to_owned)
}

fn plan_json(s: &PlanStats) -> Value {
    json!({"paid": s.paid, "violations": s.violations, "windows": s.windows, "purchases": s.purchases, "used": s.used})
}
