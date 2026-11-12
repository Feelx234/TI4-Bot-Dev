//! The production headroom oracle (stage 0, `docs/MCTS_PRODUCTION_STAGE0.md`): replay a recorded table to a production window of one
//! seat, play several purchase bundles in it and continue each 16 to 32 times with re-seeded chance (the SAME salts for every bundle),
//! score the position right after the window with value nets, and write the afterstates as training records.
//!
//! ```text
//! prodoracle scan --seed N --seats "SPEC;SPEC;SPEC;SPEC" --seat S [--max-rounds 12] [--bot-version 7]
//!     one JSON line per production window of seat S in the recorded game: {seed, at, round, system, slots, factions, vp}
//! prodoracle headroom --seed N --seats "..." --seat S --at A[,B,..] --out FILE.jsonl [--k 24] [--shard DIR] [--nets W1.t4w,W2.t4w]
//!                 [--max-cands 10] [--max-rounds 12] [--bot-version 7] [--cont rule|same]
//! ```
//!
//! `--at` is the 1-based decision number of the window's first question in the recorded game (the `scan` output). `--cont same`
//! (default) continues with the original seat specs; `--cont rule` replaces every MCTS seat by the rule bot (a cheaper continuation).
//! `headroom` writes to FILE.jsonl one `window` line and one `cand` line per bundle; `--shard DIR` writes the afterstate records (features
//! of this build, the mean continuation outcome as target) as one shard per call. The tool also replays any recorded table: the
//! original game's VP is printed on stderr for the comparison with the table results.
use std::cell::RefCell;
use std::io::Write as _;
use std::rc::Rc;

use serde_json::{Value, json};
use ti4_engine_core::choice::Choice;
use ti4_engine_search::agent::{Applied, Decision, SeatAgent};
use ti4_engine_search::driver::{Limits, Record, replay};
use ti4_engine_search::{Node, Position, mcts_spec, start};
use ti4_mcts::eval::{Evaluator, NetEvaluator};
use ti4_mcts::prodplan::{ProdAgent, candidates, enumerate, quest, rule_bundle};
use ti4_mcts::seats::{NetCache, SeatSpec, bot_version_from_args, build_agents, play_table_wrapped, score};
use ti4_mcts_features::encode::{self, Encoder};
use ti4_mcts_features::shard::{Meta, Record as ShardRecord, ShardWriter};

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

/// The original game: its tape and result.
fn original(seed: u64, specs: &[SeatSpec], limits: Limits) -> (Vec<(u8, Decision)>, Vec<String>, Vec<i16>) {
    let tape: Rc<RefCell<Vec<(u8, Decision)>>> = Rc::default();
    let t2 = tape.clone();
    let g = play_table_wrapped(seed, specs, limits, move |seat, inner| Box::new(Tape { seat, inner, tape: t2.clone() }) as Box<dyn SeatAgent>).unwrap_or_else(|e| fail(e));
    let vp = g.outcome.vp.clone();
    eprintln!("original: factions {:?} vp {vp:?} round {} decisions {}", g.factions, g.outcome.round, g.decisions);
    let t = tape.borrow().clone();
    (t, g.factions, vp)
}

fn position_at(seed: u64, tape: &[(u8, Decision)], at: usize) -> Position {
    let mut pos = start(&mcts_spec(seed)).unwrap_or_else(|e| fail(e));
    let recs: Vec<Record> = tape[..at - 1].iter().map(|(s, d)| Record { seat: *s, answer: d.answer.clone() }).collect();
    replay(&mut pos, &recs).unwrap_or_else(|e| fail(e));
    pos
}

/// Play `pos` to the end with `agents`; on the first moment after the seat's window is over, call `after` with the position.
fn run(pos: &mut Position, agents: &mut [Box<dyn SeatAgent>], seat: u8, observe: bool, limits: Limits, mut after: impl FnMut(&Position)) -> Option<String> {
    let mut in_window = true;
    loop {
        if pos.steps() >= limits.max_steps || pos.round() > limits.max_rounds {
            return None;
        }
        match pos.node() {
            Node::End => return None,
            Node::Failed(why) => return Some(why.to_owned()),
            Node::Chance(r) => return Some(format!("chance request in play: {r:?}")),
            Node::Decide(choice) => {
                let actor = choice.actor.0;
                let choice = choice.clone();
                let Some(agent) = agents.get_mut(usize::from(actor)) else { return Some(format!("no agent for seat {actor}")) };
                let d = match agent.decide(pos, &choice) {
                    Ok(d) => d,
                    Err(e) => return Some(e),
                };
                let answer = d.answer.clone();
                let pick = if observe { pos.resolve(&answer) } else { None };
                if let Err(e) = pos.apply(d) {
                    return Some(format!("seat {actor}: {e}"));
                }
                if observe {
                    let applied = Applied::Decision { seat: actor, answer, choice: Box::new(choice), pick };
                    for a in agents.iter_mut() {
                        a.observe(pos, &applied);
                    }
                    for (request, faces) in pos.rolled().to_vec() {
                        let applied = Applied::Chance { request, faces };
                        for a in agents.iter_mut() {
                            a.observe(pos, &applied);
                        }
                    }
                }
                if in_window && actor == seat {
                    let still = match pos.node() {
                        Node::Decide(c) if c.actor.0 == seat => quest(pos).is_some_and(|q| q.is_window_part() && !q.is_window_start()),
                        _ => false,
                    };
                    if !still {
                        in_window = false;
                        after(pos);
                    }
                }
            }
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let mode = args.get(1).cloned().unwrap_or_else(|| fail("scan | headroom"));
    let get = |f: &str| args.iter().position(|a| a == f).and_then(|i| args.get(i + 1)).cloned();
    let _ = bot_version_from_args(&args).unwrap_or_else(|e| fail(e));
    let seed: u64 = get("--seed").and_then(|v| v.parse().ok()).unwrap_or_else(|| fail("--seed"));
    let seat: u8 = get("--seat").and_then(|v| v.parse().ok()).unwrap_or_else(|| fail("--seat"));
    let max_rounds = get("--max-rounds").and_then(|v| v.parse().ok()).unwrap_or(12);
    let limits = Limits { max_steps: 20_000, max_rounds };
    let mut nets = NetCache::default();
    let specs: Vec<SeatSpec> = get("--seats").unwrap_or_else(|| fail("--seats")).split(';').map(|s| SeatSpec::parse(s, &mut nets).unwrap_or_else(|e| fail(e))).collect();
    ti4_mcts::seats::prod_flags_from_args(&args, None).unwrap_or_else(|e| fail(e));
    if ti4_mcts::seats::bot_version() != 0 {
        ti4_mcts::seats::install_tuning();
    }
    let (tape, factions, vp) = original(seed, &specs, limits);
    match mode.as_str() {
        "scan" => {
            // Replay once, noting every window start of the seat.
            let mut pos = start(&mcts_spec(seed)).unwrap_or_else(|e| fail(e));
            let mut prev_part = false;
            for (n, (s, d)) in tape.iter().enumerate() {
                if *s == seat
                    && let Some(q) = quest(&pos)
                {
                    if q.is_window_start() {
                        println!("{}", json!({"seed": seed, "seat": seat, "at": n + 1, "round": pos.round(), "system": q.system(), "slots": q.prompt, "factions": factions, "vp": vp, "faction": factions.get(usize::from(seat))}));
                    }
                    prev_part = q.is_window_part();
                }
                let _ = prev_part;
                let r = match &d.answer {
                    ti4_engine_search::agent::Answer::Pick(p) => pos.answer(*p),
                    ti4_engine_search::agent::Answer::Index(k) => pos.answer_index(*k),
                    ti4_engine_search::agent::Answer::Id(id) => pos.answer_id(id),
                };
                if let Err(e) = r {
                    fail(format!("replay {n}: {e}"));
                }
            }
        }
        "dump" => {
            let mut pos = start(&mcts_spec(seed)).unwrap_or_else(|e| fail(e));
            for (n, (s, d)) in tape.iter().enumerate() {
                if *s == seat && let Some(q) = quest(&pos) && (q.subtype.contains("buy") || q.prompt.starts_with("buy ")) {
                    println!("AT {} round {} subtype {} prompt {} answer {:?}", n + 1, pos.round(), q.subtype, q.prompt, d.answer);
                    println!("{}", serde_json::to_string(&pos.rendered()).unwrap_or_default());
                }
                let r = match &d.answer {
                    ti4_engine_search::agent::Answer::Pick(p) => pos.answer(*p),
                    ti4_engine_search::agent::Answer::Index(k) => pos.answer_index(*k),
                    ti4_engine_search::agent::Answer::Id(id) => pos.answer_id(id),
                };
                if let Err(e) = r {
                    fail(format!("replay {n}: {e}"));
                }
            }
        }
        "headroom" => headroom(&args, seed, seat, &specs, &tape, &factions, &vp, limits, &mut nets),
        _ => fail("scan | headroom"),
    }
}

#[allow(clippy::too_many_arguments, clippy::too_many_lines)]
fn headroom(args: &[String], seed: u64, seat: u8, specs: &[SeatSpec], tape: &[(u8, Decision)], factions: &[String], orig_vp: &[i16], limits: Limits, nets: &mut NetCache) {
    let get = |f: &str| args.iter().position(|a| a == f).and_then(|i| args.get(i + 1)).cloned();
    let ats: Vec<usize> = get("--at").unwrap_or_else(|| fail("--at")).split(',').filter_map(|v| v.parse().ok()).collect();
    let k: u64 = get("--k").and_then(|v| v.parse().ok()).unwrap_or(24);
    let max_cands: usize = get("--max-cands").and_then(|v| v.parse().ok()).unwrap_or(10);
    let out = get("--out").unwrap_or_else(|| fail("--out"));
    let cont_rule = get("--cont").as_deref() == Some("rule");
    let value_nets: Vec<(String, NetEvaluator)> = get("--nets")
        .map(|v| v.split(',').filter(|s| !s.is_empty()).map(|p| (p.to_owned(), NetEvaluator::new(nets.get(p).unwrap_or_else(|e| fail(e))))).collect())
        .unwrap_or_default();
    let mut value_nets = value_nets;
    let cont_specs: Vec<SeatSpec> = if cont_rule { specs.iter().map(|_| SeatSpec::Rule).collect() } else { specs.to_vec() };
    let mut sink_file = std::fs::OpenOptions::new().create(true).append(true).open(&out).unwrap_or_else(|e| fail(format!("{out}: {e}")));
    let mut writer = ShardWriter::new();
    let mut enc = Encoder::default();
    for at in ats {
        let pos = position_at(seed, tape, at);
        let q = quest(&pos).unwrap_or_else(|| fail("no question at --at"));
        if !q.is_window_start() || !matches!(pos.node(), Node::Decide(c) if c.actor.0 == seat) {
            fail(format!("decision {at} is not a production window start of seat {seat}: {:?}", q.prompt));
        }
        let (leaves, costs) = enumerate(&pos, seat, 3000);
        let rule = rule_bundle(&pos, seat);
        let mut cands = candidates(&leaves, &costs, &rule);
        cands.truncate(max_cands);
        let faction = factions.get(usize::from(seat)).cloned().unwrap_or_default();
        let head = json!({"kind": "window", "seed": seed, "seat": seat, "faction": faction, "at": at, "round": pos.round(), "system": q.system(), "slots": q.prompt,
            "leaves": leaves.len(), "rule": rule, "cands": cands.iter().map(|c| json!({"name": c.name, "seq": c.seq, "spent": c.spent})).collect::<Vec<_>>(),
            "orig_vp": orig_vp, "factions": factions, "k": k, "cont": if cont_rule { "rule" } else { "same" }});
        writeln!(sink_file, "{head}").ok();
        let mut cand_rows: Vec<(Option<ShardRecord>, [f32; 4], [f32; 4])> = Vec::new();
        for (ci, c) in cands.iter().enumerate() {
            let mut salts = Vec::new();
            let mut afterstate: Option<(Value, Option<ShardRecord>)> = None;
            let (mut zsum, mut vsum) = ([0f32; 4], [0f32; 4]);
            for salt in 1..=k {
                let mut p = pos.fork();
                p.reseed_chance(salt);
                let sink: Rc<RefCell<Vec<Value>>> = Rc::default();
                let s2 = sink.clone();
                let seq = c.seq.clone();
                let (mut agents, any) = build_agents(seed, &cont_specs, salt, |s, a| {
                    if s == seat {
                        let mut pa = ProdAgent::new(s, seed, a);
                        pa.force = Some(seq.clone());
                        pa.sink = Some(s2.clone());
                        Box::new(pa)
                    } else {
                        a
                    }
                });
                let mut probe: Option<(Value, Option<ShardRecord>)> = None;
                let err = run(&mut p, &mut agents, seat, any, limits, |after| {
                    if salt != 1 || probe.is_some() {
                        return;
                    }
                    let mut vals = serde_json::Map::new();
                    let mut rec = None;
                    if let (Some(seen), Node::Decide(choice)) = (after.seen(), after.node()) {
                        let choice = choice.clone();
                        for (name, ev) in &mut value_nets {
                            if let Ok(e) = ev.evaluate(after, &choice, &[0], 0) {
                                let rel = (usize::from(seat) + 4 - usize::from(choice.actor.0) % 4) % 4;
                                vals.insert(name.clone(), json!({"win": e.value.get(rel).copied(), "rel": e.value}));
                            }
                        }
                        let e = enc.encode(&seen, &choice);
                        let mut r = [0u8; 4];
                        for (i, s) in encode::relative_seats(&seen, choice.actor).iter().take(4).enumerate() {
                            r[i] = s.0;
                        }
                        let meta = Meta { game: seed, seed, round: after.round(), actor: choice.actor.0, faction: e.seat_fac.first().copied().unwrap_or(-1), ask_kind: e.ask_kind,
                            tree_kind: -1, smart: true, picked: u16::try_from(ci).unwrap_or(0), decision: u32::try_from(at).unwrap_or(0), net: 0, sims: 0, rel: r, played: u16::try_from(ci).unwrap_or(0), noise: false };
                        let pi = vec![0.0; e.k()];
                        rec = Some(ShardRecord { enc: e, pi, meta });
                    }
                    probe = Some((Value::Object(vals), rec));
                });
                drop(agents);
                if salt == 1 {
                    afterstate = probe;
                }
                let o = p.outcome();
                let (z, vp) = score(&o);
                for i in 0..4 {
                    zsum[i] += z.get(i).copied().unwrap_or(0.0);
                    vsum[i] += vp.get(i).copied().unwrap_or(0.0);
                }
                let realized = sink.borrow().first().and_then(|r| r.get("chosen").cloned());
                salts.push(json!({"salt": salt, "vp": vp, "z": z, "round": o.round, "finished": o.finished, "error": err, "realized": realized}));
            }
            let n = k as f32;
            let (zm, vm) = (zsum.map(|x| x / n), vsum.map(|x| x / n));
            let (vals, rec) = afterstate.unzip();
            let line = json!({"kind": "cand", "seed": seed, "at": at, "ci": ci, "name": c.name, "seq": c.seq, "spent": c.spent, "salts": salts,
                "mean_vp": vm, "mean_z": zm, "values": vals});
            writeln!(sink_file, "{line}").ok();
            cand_rows.push((rec.flatten(), zm, vm));
        }
        for (rec, zm, vm) in cand_rows {
            if let Some(r) = rec {
                if writer.names.is_none() {
                    if let Some(seen) = pos.seen() {
                        if let Node::Decide(ch) = pos.node() {
                            writer.names = Some(encode::column_names(&seen, ch));
                        }
                    }
                }
                writer.push_finished(r, &zm, &vm, Some(&zm));
            }
        }
        writeln!(sink_file, "{}", json!({"kind": "done", "seed": seed, "at": at})).ok();
    }
    if let Some(dir) = get("--shard") {
        if !writer.is_empty() {
            let name = format!("{dir}/o{seed}-{}", get("--at").unwrap_or_default().replace(',', "_"));
            writer.write(std::path::Path::new(&name)).unwrap_or_else(|e| fail(e));
        }
    }
}
