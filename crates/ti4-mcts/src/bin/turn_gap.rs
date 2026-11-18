//! Census of what the table does between two consecutive own turns (docs/STUDY_TURN_ABSTRACTION_SEARCH.md). Read-only: it replays
//! answer logs with no agent (as `vp_pace`) and compares the core state at three points per own turn of the MCTS seat: at the own
//! action menu (A), at the first action menu of another seat after it (B: the own turn is over), and at the next own action menu (C).
//! B -> C is the foreign interlude; A -> B is the own turn (the scale to compare with).
//!
//! ```text
//! turn_gap --answers LOG.jsonl[,LOG2..] [--max N] [--skip N] [--net SUBSTR] [--sims S]
//! ```
//!
//! Only games with exactly one MCTS seat and three rule seats. One JSON line per game: `seed`, `net`, `round`, `vp`, `gaps`: one
//! object per own turn with `round`, `own` (the own menu option's `Debug`), `turn` (the diff A -> B), `gap` (the diff B -> C, absent
//! when no other seat acted in between), `acts` (the other seats' menu picks in between: `[seat, Debug]`), `follow` / `skip` (own
//! secondary questions answered in between), `next_round` (C lies in a later round than B), `asks` (other seats' tree questions).

use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Value, json};
use ti4_engine_core::Seat;
use ti4_engine_core::query::board;
use ti4_engine_search::Position;
use ti4_engine_search::advance::default_tree;
use ti4_engine_search::answerlog::{self, AnswerLog};
use ti4_engine_search::{mcts_spec, start};
use ti4_mcts_features::kind::{self, TreeKind, tree_kind_of};

/// The compared part of a position.
struct Snap {
    round: u32,
    /// `(system, owner, unit kind, planet + 1 or 0 for space)` -> count.
    units: BTreeMap<(usize, u8, usize, usize), i32>,
    /// planet -> (system, controller).
    control: BTreeMap<usize, (usize, Option<u8>)>,
    vp: Vec<i16>,
    /// The own seat's `[tactic, fleet, strategy, trade goods, commodities]`.
    econ: [i16; 5],
    /// The systems the own seat has units or planets in, and those plus their neighbours.
    own_sys: BTreeSet<usize>,
    zone: BTreeSet<usize>,
}

fn snap(p: &Position, own: u8) -> Snap {
    let core = p.core();
    let mut units = BTreeMap::new();
    for system in board::systems_of(board::systems_with_any_units(core)) {
        for piece in board::space_units(core, system) {
            *units.entry((system.index(), piece.owner().0, piece.kind().index(), 0usize)).or_insert(0) += 1;
        }
    }
    let mut control = BTreeMap::new();
    let mut own_sys = BTreeSet::new();
    for x in core.players().iter() {
        for (system, planet) in board::controlled_planets(core, x.seat).as_slice() {
            control.insert(planet.index(), (system.index(), Some(x.seat.0)));
            if x.seat.0 == own {
                own_sys.insert(system.index());
            }
        }
    }
    for planet in board::planets_of_set(board::planets_with_any_units(core)) {
        let Some(system) = board::home_system(core, planet) else { continue };
        for piece in board::planet_units(core, planet) {
            *units.entry((system.index(), piece.owner().0, piece.kind().index(), planet.index() + 1)).or_insert(0) += 1;
        }
    }
    for system in board::systems_of(board::systems_with_units_anywhere(core, Seat(own))) {
        own_sys.insert(system.index());
    }
    let mut zone = own_sys.clone();
    for i in &own_sys {
        if let Some(n) = ti4_engine_core::generated::System::from_index(*i).and_then(|system| board::neighbours(core, system)) {
            for s in board::systems_of(n) {
                zone.insert(s.index());
            }
        }
    }
    let econ = core
        .players()
        .iter()
        .find(|x| x.seat.0 == own)
        .map(|x| [x.econ.tactic_tokens, x.econ.fleet_tokens, x.econ.strategic_tokens, x.econ.trade_goods, x.econ.commodities])
        .unwrap_or_default();
    Snap { round: p.round(), units, control, vp: p.vp(), econ, own_sys, zone }
}

/// Unit totals per `(owner, kind)` and class (0 ship, 1 ground force, 2 structure).
fn totals(s: &Snap) -> BTreeMap<(u8, usize), i32> {
    let mut out = BTreeMap::new();
    for ((_, owner, kind, _), n) in &s.units {
        *out.entry((*owner, *kind)).or_insert(0) += n;
    }
    out
}

fn class_of(kind: usize) -> usize {
    let Some(unit) = ti4_engine_core::generated::Unit::from_index(kind) else { return 2 };
    if unit.data().ship {
        0
    } else if ti4_engine_core::query::fleet::is_ground_force(unit) {
        1
    } else {
        2
    }
}

fn diff(a: &Snap, b: &Snap, own: u8) -> Value {
    // Systems with any unit or control difference.
    let mut changed: BTreeSet<usize> = BTreeSet::new();
    for (k, n) in &a.units {
        if b.units.get(k) != Some(n) {
            changed.insert(k.0);
        }
    }
    for (k, n) in &b.units {
        if a.units.get(k) != Some(n) {
            changed.insert(k.0);
        }
    }
    // Planets: [own lost, own gained, others took a free planet, others took another foreign seat's planet].
    let mut flips = [0i32; 4];
    let planets: BTreeSet<usize> = a.control.keys().chain(b.control.keys()).copied().collect();
    for pl in planets {
        let (was, now) = (a.control.get(&pl).and_then(|x| x.1), b.control.get(&pl).and_then(|x| x.1));
        if now == was {
            continue;
        }
        if let Some(sys) = a.control.get(&pl).or_else(|| b.control.get(&pl)).map(|x| x.0) {
            changed.insert(sys);
        }
        if was == Some(own) {
            flips[0] += 1;
        } else if now == Some(own) {
            flips[1] += 1;
        } else if was.is_none() {
            flips[2] += 1;
        } else {
            flips[3] += 1;
        }
    }
    let in_zone = changed.iter().filter(|s| a.zone.contains(s)).count();
    let in_own = changed.iter().filter(|s| a.own_sys.contains(s)).count();
    // Units: per-kind net losses and gains, `[own ships, own ground, own structures, other ships, other ground, other structures]`.
    let (ta, tb) = (totals(a), totals(b));
    let mut lost = [0i32; 6];
    let mut gained = [0i32; 6];
    let keys: BTreeSet<(u8, usize)> = ta.keys().chain(tb.keys()).copied().collect();
    for k in keys {
        let d = tb.get(&k).copied().unwrap_or(0) - ta.get(&k).copied().unwrap_or(0);
        let slot = class_of(k.1) + if k.0 == own { 0 } else { 3 };
        if d < 0 {
            lost[slot] -= d;
        } else {
            gained[slot] += d;
        }
    }
    let vp: Vec<i16> = b.vp.iter().zip(&a.vp).map(|(x, y)| x - y).collect();
    let own_vp = vp.get(usize::from(own)).copied().unwrap_or(0);
    let other_vp: i16 = vp.iter().enumerate().filter(|(i, _)| *i != usize::from(own)).map(|(_, d)| *d).sum();
    let econ: Vec<i16> = b.econ.iter().zip(&a.econ).map(|(x, y)| x - y).collect();
    json!({"sys": changed.len(), "zone": in_zone, "own_sys": in_own, "flips": flips, "lost": lost, "gained": gained,
           "own_vp": own_vp, "other_vp": other_vp, "econ": econ})
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let get = |flag: &str| args.iter().position(|a| a == flag).and_then(|i| args.get(i + 1)).cloned();
    let paths = get("--answers").expect("--answers LOG.jsonl");
    let max: usize = get("--max").and_then(|v| v.parse().ok()).unwrap_or(usize::MAX);
    let skip: usize = get("--skip").and_then(|v| v.parse().ok()).unwrap_or(0);
    let net = get("--net").unwrap_or_default();
    let sims = get("--sims").map(|s| format!("sims={s},"));
    let h = std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            let (mut done, mut matched) = (0usize, 0usize);
            for path in paths.split(',') {
                let text = std::fs::read_to_string(path).expect("read log");
                for l in text.lines().filter(|l| !l.trim().is_empty()) {
                    if done >= max {
                        return;
                    }
                    let v: Value = serde_json::from_str(l).expect("json");
                    let seats: Vec<String> = v["seats"].as_array().map(|a| a.iter().filter_map(|s| s.as_str().map(str::to_owned)).collect()).unwrap_or_default();
                    let mcts: Vec<usize> = seats.iter().enumerate().filter(|(_, s)| *s != "rule").map(|(i, _)| i).collect();
                    if seats.len() != 4 || mcts.len() != 1 {
                        continue;
                    }
                    let spec_text = &seats[mcts[0]];
                    if !spec_text.contains(&net) || sims.as_ref().is_some_and(|s| !spec_text.contains(s.as_str())) || v["finished"] != json!(true) {
                        continue;
                    }
                    matched += 1;
                    if matched <= skip {
                        continue;
                    }
                    let seed = v["seed"].as_u64().expect("seed");
                    let ix = AnswerLog::unpack(v["a"].as_str().unwrap_or_default()).expect("answers");
                    let ext: Vec<(u32, String)> = v["x"].as_array().map(|a| a.iter().filter_map(|e| Some((e[0].as_u64()? as u32, e[1].as_str()?.to_owned()))).collect()).unwrap_or_default();
                    let mut spec = mcts_spec(seed);
                    spec.card_set = v["card_set"].as_str().map(str::to_owned);
                    spec.rules_version = v["rules_version"].as_u64().and_then(|r| u32::try_from(r).ok());
                    let mut pos = start(&spec).expect("start");
                    let own = u8::try_from(mcts[0]).unwrap_or(0);

                    let mut gaps: Vec<Value> = Vec::new();
                    // The open own turn: A, the own pick, B once another seat's menu came, and what happened since.
                    let mut a: Option<(Snap, String)> = None;
                    let mut b: Option<Snap> = None;
                    let mut acts: Vec<Value> = Vec::new();
                    let (mut follow, mut skipped, mut asks) = (0u32, 0u32, 0u32);
                    let res = answerlog::replay(&mut pos, &ix, &ext, usize::MAX, |p, n| {
                        let Some(c) = p.choice() else { return };
                        let _scope = kind::scope(TreeKind::ALL.len(), Some(own));
                        let Some(k) = tree_kind_of(c) else { return };
                        if !default_tree(p, c) {
                            return;
                        }
                        let played: String = ix.get(n).and_then(|i| c.opts.as_slice().get(*i as usize)).map(|o| format!("{o:?}")).unwrap_or_default();
                        let name = k.name();
                        if c.actor.0 != own {
                            if a.is_some() {
                                asks += 1;
                            }
                            if name == "menu" && !played.starts_with("Turn(Open") {
                                if a.is_some() && b.is_none() {
                                    b = Some(snap(p, own));
                                }
                                if a.is_some() {
                                    acts.push(json!([c.actor.0, played.chars().take(60).collect::<String>()]));
                                }
                            }
                            return;
                        }
                        if name == "secondary" && b.is_some() {
                            if played.contains("Follow") {
                                follow += 1;
                            } else {
                                skipped += 1;
                            }
                        }
                        if name != "menu" || played.starts_with("Turn(Open") {
                            return;
                        }
                        // An own action menu: close the open own turn, open the next.
                        let now = snap(p, own);
                        if let Some((sa, pick)) = a.take() {
                            let mut g = json!({"round": sa.round, "own": pick, "acts": acts, "follow": follow, "skip": skipped, "asks": asks});
                            match b.take() {
                                Some(sb) => {
                                    g["turn"] = diff(&sa, &sb, own);
                                    g["gap"] = diff(&sb, &now, own);
                                    g["next_round"] = json!(now.round != sb.round);
                                }
                                None => {
                                    g["turn"] = diff(&sa, &now, own);
                                    g["next_round"] = json!(now.round != sa.round);
                                }
                            }
                            gaps.push(g);
                        }
                        acts = Vec::new();
                        follow = 0;
                        skipped = 0;
                        asks = 0;
                        a = Some((now, played.chars().take(60).collect()));
                    });
                    if let Err(e) = res {
                        eprintln!("seed {seed}: {e}");
                        continue;
                    }
                    let ok = answerlog::fingerprint(&pos) == v["end"].as_str().unwrap_or_default();
                    println!("{}", json!({"id": v["id"], "seed": seed, "ok": ok, "round": pos.round(), "vp": pos.vp(), "net": own, "gaps": gaps}));
                    done += 1;
                }
            }
        })
        .expect("thread");
    h.join().expect("worker");
}
