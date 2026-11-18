//! Replay answer logs of one-net-seat games and dump what the diagnosis of the fake-opponent search needs
//! (docs/MCTS_FAKEOPP_DIAGNOSIS.md). Read-only: no agent, no net; one JSON line per game on stdout.
//!
//! ```text
//! fakeopp_diag --answers LOG.jsonl[,LOG2..]
//! ```
//!
//! Per game: `ix` (the answer indexes, for pairing two arms of one seed), `dec` (the net seat's questions:
//! `[k, round, phase, tree kind or "", options, ask, picked option]`), `snap` (per round at the first action-phase question, and `end`:
//! per seat `[vp, planets, resources, influence, tactic, fleet, strategy, ship cost (halves, fighters included), non-fighter ships,
//! ground forces, structures, technologies, trade goods]`), `vp_rows` (`[round, phase, seat, delta, reason]`), `loss`
//! (`[round, phase, active seat, seat, ship cost lost (halves)]` per observed drop), `planet` (`[round, phase, active seat, from, to, planet]`
//! per control change).
use serde_json::{Value, json};
use ti4_engine_core::Seat;
use ti4_engine_core::generated::UnitBaseType;
use ti4_engine_core::query::board;
use ti4_engine_search::Position;
use ti4_engine_search::answerlog::{self, AnswerLog};
use ti4_engine_search::{mcts_spec, start};
use ti4_mcts_features::kind::tree_kind_of;

fn seat_units(p: &Position) -> Vec<[i64; 4]> {
    // per seat: ship cost halves, non-fighter ships, ground forces, structures
    let core = p.core();
    let mut out = vec![[0i64; 4]; 8];
    let mut add = |pc: &ti4_engine_core::state::Piece| {
        let s = usize::from(pc.owner().0).min(7);
        let d = pc.kind().data();
        if d.ship {
            out[s][0] += i64::from(d.cost_halves.unwrap_or(0));
            if d.base_type != UnitBaseType::Fighter {
                out[s][1] += 1;
            }
        } else if matches!(d.base_type, UnitBaseType::Infantry | UnitBaseType::Mech) {
            out[s][2] += 1;
        } else if d.structure {
            out[s][3] += 1;
        }
    };
    for sys in board::systems_of(board::systems_with_any_units(core)) {
        for pc in board::space_units(core, sys) {
            add(pc);
        }
    }
    for pl in board::planets_of_set(board::planets_with_any_units(core)) {
        for pc in board::planet_units(core, pl) {
            add(pc);
        }
    }
    out
}

fn snap(p: &Position) -> Value {
    let core = p.core();
    let units = seat_units(p);
    let vp = p.vp();
    let mut out = Vec::new();
    for x in core.players().iter() {
        let s = usize::from(x.seat.0);
        let (mut n, mut r, mut i) = (0i64, 0i64, 0i64);
        for (_, pl) in board::controlled_planets(core, x.seat).as_slice() {
            let d = pl.data();
            n += 1;
            r += i64::from(d.resources);
            i += i64::from(d.influence);
        }
        let u = units[s.min(7)];
        out.push(json!([vp.get(s).copied().unwrap_or(0), n, r, i, x.econ.tactic_tokens, x.econ.fleet_tokens, x.econ.strategic_tokens, u[0], u[1], u[2], u[3], x.tech.owned.len(), x.econ.trade_goods]));
    }
    json!(out)
}

fn control_map(p: &Position) -> Vec<(String, u8)> {
    let core = p.core();
    let mut v = Vec::new();
    for x in core.players().iter() {
        for (_, pl) in board::controlled_planets(core, x.seat).as_slice() {
            v.push((format!("{pl:?}"), x.seat.0));
        }
    }
    v.sort();
    v
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let get = |flag: &str| args.iter().position(|a| a == flag).and_then(|i| args.get(i + 1)).cloned();
    let paths = get("--answers").expect("--answers LOG.jsonl");
    let h = std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            for path in paths.split(',') {
                let text = std::fs::read_to_string(path).expect("read log");
                for l in text.lines().filter(|l| !l.trim().is_empty()) {
                    let v: Value = serde_json::from_str(l).expect("json");
                    let seats: Vec<String> = v["seats"].as_array().map(|a| a.iter().filter_map(|s| s.as_str().map(str::to_owned)).collect()).unwrap_or_default();
                    let mcts: Vec<usize> = seats.iter().enumerate().filter(|(_, s)| *s != "rule").map(|(i, _)| i).collect();
                    if seats.len() != 4 || mcts.len() != 1 {
                        continue;
                    }
                    let net = u8::try_from(mcts[0]).unwrap_or(0);
                    let seed = v["seed"].as_u64().expect("seed");
                    let ix = AnswerLog::unpack(v["a"].as_str().unwrap_or_default()).expect("answers");
                    let ext: Vec<(u32, String)> = v["x"].as_array().map(|a| a.iter().filter_map(|e| Some((e[0].as_u64()? as u32, e[1].as_str()?.to_owned()))).collect()).unwrap_or_default();
                    let mut spec = mcts_spec(seed);
                    spec.card_set = v["card_set"].as_str().map(str::to_owned);
                    spec.rules_version = v["rules_version"].as_u64().and_then(|r| u32::try_from(r).ok());
                    let mut pos = start(&spec).expect("start");
                    let mut dec = Vec::new();
                    let mut snaps = Vec::new();
                    let mut vp_rows = Vec::new();
                    let mut loss = Vec::new();
                    let mut planet = Vec::new();
                    let mut menus: Vec<Value> = Vec::new();
                    let mut vp_seen = 0usize;
                    let mut snap_round = 0u32;
                    let mut prev_units: Option<Vec<[i64; 4]>> = None;
                    let mut prev_ctrl: Option<Vec<(String, u8)>> = None;
                    let mut prev_rp = (0u32, 0u8, 255u8);
                    let res = answerlog::replay(&mut pos, &ix, &ext, usize::MAX, |p, k| {
                        let (round, phase) = (p.round(), p.phase_ix());
                        let active = p.core().meta().active.map_or(255, |s| s.0);
                        let (pr, pp, pa) = prev_rp;
                        for r in p.core().ledger().vp.iter().skip(vp_seen) {
                            vp_rows.push(json!([pr, pp, r.player.0, r.delta, format!("{:?}", r.reason)]));
                        }
                        vp_seen = p.core().ledger().vp.len();
                        let u = seat_units(p);
                        if let Some(pu) = &prev_units {
                            for s in 0..4 {
                                if u[s][0] < pu[s][0] {
                                    loss.push(json!([pr, pp, pa, s, pu[s][0] - u[s][0]]));
                                }
                            }
                        }
                        prev_units = Some(u);
                        let c = control_map(p);
                        if let Some(pc) = &prev_ctrl {
                            for (name, owner) in pc {
                                let now = c.iter().find(|(n, _)| n == name).map_or(255, |(_, o)| *o);
                                if now != *owner {
                                    planet.push(json!([pr, pp, pa, owner, now, name]));
                                }
                            }
                            for (name, owner) in &c {
                                if !pc.iter().any(|(n, _)| n == name) {
                                    planet.push(json!([pr, pp, pa, 255, owner, name]));
                                }
                            }
                        }
                        prev_ctrl = Some(c);
                        if phase == 1 && snap_round != round {
                            snap_round = round;
                            snaps.push(json!([round, snap(p)]));
                        }
                        if let Some(ch) = p.choice() {
                            if phase == 1 && matches!(ch.ask, ti4_engine_core::choice::Ask::Turn(ti4_engine_core::choice::turn::Ask::ActionMenu)) {
                                let o = ix.get(k).and_then(|i| ch.opts.as_slice().get(*i as usize)).map_or_else(|| "?".to_owned(), |o| format!("{o:?}"));
                                let t = if o.contains("Open { with") { "transaction" } else if o.starts_with("Turn(Tactical") { "tactical" } else if o.starts_with("Turn(Strategic") { "strategic" } else if o.starts_with("Turn(Pass") { "pass" } else { "component" };
                                menus.push(json!([round, ch.actor.0, t]));
                            }
                            if ch.actor.0 == net {
                                let kind = tree_kind_of(ch).map_or("", |t| t.name());
                                let ask: String = format!("{:?}", ch.ask).chars().take(60).collect();
                                let picked = if ext.iter().any(|(e, _)| *e as usize == k) {
                                    ext.iter().find(|(e, _)| *e as usize == k).map_or(String::new(), |(_, t)| format!("ext:{t}"))
                                } else {
                                    ix.get(k).and_then(|i| ch.opts.as_slice().get(*i as usize)).map_or_else(|| "?".to_owned(), |o| format!("{o:?}").chars().take(90).collect())
                                };
                                dec.push(json!([k, round, phase, kind, ch.opts.as_slice().len(), ask, picked]));
                            }
                        }
                        prev_rp = (round, phase, active);
                    });
                    if let Err(e) = res {
                        eprintln!("seed {seed}: {e}");
                        continue;
                    }
                    let ok = answerlog::fingerprint(&pos) == v["end"].as_str().unwrap_or_default();
                    println!(
                        "{}",
                        json!({"id": v["id"], "seed": seed, "ok": ok, "net": net, "round": pos.round(), "vp": pos.vp(), "finished": v["finished"], "spec": seats[mcts[0]],
                            "ix": ix, "dec": dec, "snap": snaps, "end": snap(&pos), "vp_rows": vp_rows, "loss": loss, "planet": planet, "menus": menus})
                    );
                    let _ = Seat(0);
                }
            }
        })
        .expect("thread");
    h.join().expect("worker");
}
