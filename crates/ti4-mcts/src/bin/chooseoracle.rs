//! Afterstate dump for the chooser data (`docs/MCTS_BUDGET_BUILD.md`): replay a recorded table to the decision points of the net seat and write,
//! for every option of the point, the position right after the option as a v3 record (a shard) plus one JSON line with the option, its
//! option features and the value nets' scores. Labels are joined later from the oracle outputs (seed, at, bundle / tokens).
//!
//! ```text
//! chooseoracle prod --seed N --seats "..." --seat S --at A[,B] --out FILE.jsonl --shard DIR [--nets W.t4w,..]
//! chooseoracle lead --seed N --seats "..." --seat S --at A[,B] --out FILE.jsonl --shard DIR [--nets W.t4w,..]
//! ```
use std::cell::RefCell;
use std::io::Write as _;
use std::rc::Rc;

use serde_json::json;
use ti4_engine_core::choice::Choice;
use ti4_engine_search::agent::{Applied, Decision, SeatAgent};
use ti4_engine_search::driver::{Limits, Record, replay};
use ti4_engine_search::{Node, Position, mcts_spec, start};
use ti4_mcts::choose::{lead_afterstate, lead_features, lead_max, prod_afterstate, prod_features, prod_options};
use ti4_mcts::eval::NetEvaluator;
use ti4_mcts::prodplan::{candidates, enumerate, quest, rule_bundle};
use ti4_mcts::seats::{NetCache, SeatSpec, bot_version_from_args, play_table_wrapped};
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


fn record(enc: &mut Encoder, after: &Position, idx: u16, at: usize, seed: u64) -> Option<ShardRecord> {
    let seen = after.seen()?;
    let Node::Decide(choice) = after.node() else { return None };
    let e = enc.encode(&seen, choice);
    let mut r = [0u8; 4];
    for (i, s) in encode::relative_seats(&seen, choice.actor).iter().take(4).enumerate() {
        r[i] = s.0;
    }
    let meta = Meta { game: seed, seed, round: after.round(), actor: choice.actor.0, faction: e.seat_fac.first().copied().unwrap_or(-1), ask_kind: e.ask_kind, tree_kind: -1, smart: true,
        picked: idx, decision: u32::try_from(at).unwrap_or(0), net: 0, sims: 0, rel: r, played: idx, noise: false };
    let pi = vec![0.0; e.k()];
    Some(ShardRecord { enc: e, pi, meta })
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let mode = args.get(1).cloned().unwrap_or_else(|| fail("prod | lead"));
    let get = |f: &str| args.iter().position(|a| a == f).and_then(|i| args.get(i + 1)).cloned();
    let _ = bot_version_from_args(&args).unwrap_or_else(|e| fail(e));
    let seed: u64 = get("--seed").and_then(|v| v.parse().ok()).unwrap_or_else(|| fail("--seed"));
    let seat: u8 = get("--seat").and_then(|v| v.parse().ok()).unwrap_or_else(|| fail("--seat"));
    let limits = Limits { max_steps: 20_000, max_rounds: 12 };
    let mut nets = NetCache::default();
    let specs: Vec<SeatSpec> = get("--seats").unwrap_or_else(|| fail("--seats")).split(';').map(|s| SeatSpec::parse(s, &mut nets).unwrap_or_else(|e| fail(e))).collect();
    ti4_mcts::seats::prod_flags_from_args(&args, None).unwrap_or_else(|e| fail(e));
    if ti4_mcts::seats::bot_version() != 0 {
        ti4_mcts::seats::install_tuning();
    }
    let (tape, factions, _vp) = original(seed, &specs, limits);
    let ats: Vec<usize> = get("--at").unwrap_or_else(|| fail("--at")).split(',').filter_map(|v| v.parse().ok()).collect();
    let out = get("--out").unwrap_or_else(|| fail("--out"));
    let mut vnets: Vec<(String, NetEvaluator)> = get("--nets").map(|v| v.split(',').filter(|s| !s.is_empty()).map(|p| (p.to_owned(), NetEvaluator::new(nets.get(p).unwrap_or_else(|e| fail(e))))).collect()).unwrap_or_default();
    let mut file = std::fs::OpenOptions::new().create(true).append(true).open(&out).unwrap_or_else(|e| fail(format!("{out}: {e}")));
    let mut writer = ShardWriter::new();
    let mut enc = Encoder::default();
    let mut idx: u16 = 0;
    for at in ats {
        let pos = position_at(seed, &tape, at);
        let faction = factions.get(usize::from(seat)).cloned().unwrap_or_default();
        let mut push = |writer: &mut ShardWriter, after: &Position, line: serde_json::Value, vnets: &mut Vec<(String, NetEvaluator)>, file: &mut std::fs::File| {
            let mut line = line;
            let mut vals = serde_json::Map::new();
            for (name, ev) in vnets.iter_mut() {
                if let Ok((p, vp)) = ev.seat_value(after, seat) {
                    vals.insert(name.clone(), json!({"p": p, "vp": vp}));
                }
            }
            if let Some(k) = get("--po").and_then(|v| v.parse::<u32>().ok()) {
                let rounds: u32 = get("--horizon").and_then(|v| v.parse().ok()).unwrap_or(1);
                if let Some((_, ev)) = vnets.first_mut() {
                    let t = std::time::Instant::now();
                    if let Some((p, vp)) = ti4_mcts::choose::playout_value(ev, after, seat, k, rounds) {
                        line["po"] = json!({"p": p, "vp": vp, "k": k, "rounds": rounds, "secs": t.elapsed().as_secs_f64()});
                    }
                }
            }
            line["values"] = serde_json::Value::Object(vals);
            if let Some(r) = record(&mut enc, after, idx, at, seed) {
                if writer.names.is_none() {
                    if let (Some(seen), Node::Decide(ch)) = (after.seen(), after.node()) {
                        writer.names = Some(encode::column_names(&seen, ch));
                    }
                }
                line["idx"] = json!(idx);
                idx += 1;
                writer.push_finished(r, &[0.0; 4], &[0.0; 4], Some(&[0.0; 4]));
            }
            writeln!(file, "{line}").ok();
        };
        push(&mut writer, &pos, json!({"kind": "pre", "seed": seed, "at": at, "ctype": mode, "round": pos.round()}), &mut vnets, &mut file);
        match mode.as_str() {
            "prod" => {
                let q = quest(&pos).unwrap_or_else(|| fail("no question at --at"));
                if !q.is_window_start() {
                    fail(format!("decision {at} is not a production window start: {:?}", q.prompt));
                }
                let (opts, costs, legal) = prod_options(&pos, seat);
                let rule = rule_bundle(&pos, seat);
                let (leaves, c2) = enumerate(&pos, seat, 3000);
                let mut all: Vec<(Vec<String>, i64, &str)> = opts.iter().map(|o| (o.seq.clone(), o.min_budget, "budget")).collect();
                for c in candidates(&leaves, &c2, &rule) {
                    let mut s = c.seq.clone();
                    s.sort();
                    if !all.iter().any(|(a, _, _)| *a == s) {
                        all.push((s, 22, "named"));
                    }
                }
                for (seq, b, src) in all {
                    let Some(after) = prod_afterstate(&pos, seat, &seq) else { continue };
                    let f = prod_features(&seq, &rule, &costs, b as f32);
                    let line = json!({"kind": "prod", "seed": seed, "at": at, "seat": seat, "faction": faction, "round": pos.round(), "seq": seq, "b": b, "src": src, "rule": seq == rule, "f": f, "legal": legal});
                    push(&mut writer, &after, line, &mut vnets, &mut file);
                }
            }
            "lead" => {
                let Some((kind, max, _a, _g)) = lead_max(&pos) else { fail(format!("decision {at} is not a Leadership point")) };
                let top = max.clamp(0, 7);
                let mut ns: Vec<u8> = (0..=top).map(|n| u8::try_from(n).unwrap_or(0)).collect();
                if max > 7 {
                    ns.push(u8::try_from(max.min(250)).unwrap_or(7));
                }
                for n in ns {
                    let Some((after, bought)) = lead_afterstate(&pos, seat, n) else { continue };
                    let f = lead_features(&pos, &after, seat, bought, max);
                    let line = json!({"kind": "lead", "seed": seed, "at": at, "seat": seat, "faction": faction, "round": pos.round(), "ptype": kind, "n": n, "bought": bought, "max": max, "f": f});
                    push(&mut writer, &after, line, &mut vnets, &mut file);
                }
            }
            _ => fail("prod | lead"),
        }
    }
    if let Some(dir) = get("--shard") {
        if !writer.is_empty() {
            let name = format!("{dir}/c{seed}-{}", get("--at").unwrap_or_default().replace(',', "_"));
            writer.write(std::path::Path::new(&name)).unwrap_or_else(|e| fail(e));
        }
    }
}
