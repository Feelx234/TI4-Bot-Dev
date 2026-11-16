//! Leader and ability usage counter over recorded games (docs/MCTS_LEADERS.md). Read-only: it replays answer logs with no agent (as
//! `replay_extract`) and watches the core state and the questions; it changes no game and writes only to stdout.
//!
//! ```text
//! leader_usage --answers LOG.jsonl[,LOG2..] [--max N] [--skip N]
//! ```
//!
//! One JSON line per game: `seed`, `round`, `seats` (`rule` / `net` per seat), `factions`, `changes` (`[round, seat, leader, from, to]`
//! whenever a leader's status changes between two decisions, plus the first sight at decision 0), `offers`
//! (`[round, seat, label, picked, options]`: a leader option of the action menu, a reaction window with an ability of kind Leader, or a
//! question of the leaders area; `picked` is the chosen option's `Debug` text, cut at 60 characters).

use std::collections::HashMap;

use serde_json::{Value, json};
use ti4_engine_core::choice::{Ask, Opt};
use ti4_engine_core::state::LeaderStatus;
use ti4_engine_search::answerlog::{self, AnswerLog};
use ti4_engine_search::{mcts_spec, start};

fn seat_kinds(text: &str) -> Vec<&'static str> {
    // The log keeps the seats as the text of a list: pick the entries in order.
    let mut out = Vec::new();
    let mut rest = text;
    loop {
        let r = rest.find("'rule'").map(|i| (i, true));
        let m = rest.find("'mcts:").map(|i| (i, false));
        let next = match (r, m) {
            (Some(a), Some(b)) => Some(if a.0 < b.0 { a } else { b }),
            (a, b) => a.or(b),
        };
        let Some((i, rule)) = next else { break };
        out.push(if rule { "rule" } else { "net" });
        rest = &rest[i + 1..];
        if !rule {
            // skip the rest of the quoted entry
            if let Some(j) = rest.find('\'') {
                rest = &rest[j + 1..];
            }
        } else if let Some(j) = rest.find('\'') {
            rest = &rest[j + 1..];
        }
    }
    out
}

fn cut(s: String) -> String {
    s.chars().take(60).collect()
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let get = |flag: &str| args.iter().position(|a| a == flag).and_then(|i| args.get(i + 1)).cloned();
    let paths = get("--answers").expect("--answers LOG.jsonl");
    let max: usize = get("--max").and_then(|v| v.parse().ok()).unwrap_or(usize::MAX);
    let skip: usize = get("--skip").and_then(|v| v.parse().ok()).unwrap_or(0);
    let h = std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            let mut done = 0usize;
            let mut seen_lines = 0usize;
            for p in paths.split(',') {
                let text = std::fs::read_to_string(p).expect("read log");
                for l in text.lines().filter(|l| !l.trim().is_empty()) {
                    seen_lines += 1;
                    if seen_lines <= skip {
                        continue;
                    }
                    if done >= max {
                        return;
                    }
                    let v: Value = serde_json::from_str(l).expect("json");
                    if !v["rules_version"].as_u64().is_some_and(|r| (u64::from(ti4_model::state::MIN_SUPPORTED_RULES_VERSION)..=u64::from(ti4_model::state::RULES_VERSION)).contains(&r)) {
                        eprintln!("rules version mismatch, game skipped");
                        continue;
                    }
                    let seed = v["seed"].as_u64().expect("seed");
                    let ix = AnswerLog::unpack(v["a"].as_str().unwrap_or_default()).expect("answers");
                    let ext: Vec<(u32, String)> = v["x"].as_array().map(|a| a.iter().filter_map(|e| Some((e[0].as_u64()? as u32, e[1].as_str()?.to_owned()))).collect()).unwrap_or_default();
                    let ext_at: HashMap<u32, ()> = ext.iter().map(|(n, _)| (*n, ())).collect();
                    let seats: Vec<&str> = match v["seats"].as_array() {
                        Some(a) => a.iter().map(|s| if s.as_str().is_some_and(|t| t.starts_with("rule")) { "rule" } else { "net" }).collect(),
                        None => seat_kinds(v["seats"].as_str().unwrap_or_default()),
                    };
                    let mut spec = mcts_spec(seed);
                    spec.card_set = v["card_set"].as_str().map(str::to_owned);
                    // Replayed at the log's own rules version (docs/MCTS_SABOTAGE.md).
                    spec.rules_version = v["rules_version"].as_u64().and_then(|r| u32::try_from(r).ok());
                    let mut pos = start(&spec).expect("start");
                    let mut last: HashMap<(u8, String), String> = HashMap::new();
                    let mut changes: Vec<Value> = Vec::new();
                    let mut offers: Vec<Value> = Vec::new();
                    let mut factions: Vec<String> = Vec::new();
                    let res = answerlog::replay(&mut pos, &ix, &ext, usize::MAX, |p, n| {
                        let round = p.round();
                        for pl in p.core().players().iter() {
                            if factions.len() < 8 && pl.seat.0 < 4 && factions.len() == usize::from(pl.seat.0) {
                                factions.push(format!("{:?}", pl.faction));
                            }
                            for (leader, st) in pl.leaders.status.iter() {
                                let (key, now) = ((pl.seat.0, format!("{leader:?}")), format!("{st:?}"));
                                let prev = last.get(&key).cloned();
                                if prev.as_deref() != Some(now.as_str()) {
                                    changes.push(json!([round, pl.seat.0, key.1, prev, now, format!("{:?}", leader.data().kind)]));
                                    last.insert(key, now);
                                }
                            }
                        }
                        let _ = LeaderStatus::Locked;
                        let Some(choice) = p.choice() else { return };
                        let picked = || -> String {
                            if ext_at.contains_key(&(n as u32)) {
                                return "ext".to_owned();
                            }
                            ix.get(n).and_then(|i| choice.opts.as_slice().get(*i as usize)).map_or_else(|| "?".to_owned(), |o| cut(format!("{o:?}")))
                        };
                        let nopts = choice.opts.len();
                        let seat = choice.actor.0;
                        match &choice.ask {
                            Ask::Turn(_) => {
                                for o in choice.opts.iter() {
                                    let text = format!("{o:?}");
                                    if text.contains("Leader(") && !text.contains("Borrowed") {
                                        offers.push(json!([round, seat, format!("menu:{}", cut(text.clone())), picked(), nopts]));
                                    }
                                }
                            }
                            Ask::Reaction(_) => {
                                let leader_opt = choice.opts.iter().any(|o| matches!(o, Opt::Reaction(_)) && format!("{o:?}").contains("Leader"));
                                if leader_opt {
                                    offers.push(json!([round, seat, format!("react:{}", cut(format!("{:?}", choice.ask))), picked(), nopts]));
                                }
                            }
                            Ask::Leaders(a) => {
                                let t = format!("{a:?}");
                                let name: String = t.chars().take_while(|c| c.is_ascii_alphanumeric()).collect();
                                offers.push(json!([round, seat, format!("ask:{name}"), picked(), nopts]));
                            }
                            other => {
                                // A question of another area that a leader card opened (Doctor Sucaban's offer, ...).
                                let origin = format!("{:?}", choice.ctx.origin);
                                if origin.contains("Leader(") {
                                    let t = format!("{other:?}");
                                    let name: String = t.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '(' ).collect();
                                    let variant: String = t[name.len()..].chars().take_while(|c| c.is_ascii_alphanumeric()).collect();
                                    offers.push(json!([round, seat, format!("origin:{origin}:{name}{variant}"), picked(), nopts]));
                                }
                            }
                        }
                    });
                    if let Err(e) = res {
                        eprintln!("seed {seed}: {e}");
                        continue;
                    }
                    println!("{}", json!({"seed": seed, "round": pos.round(), "seats": seats, "factions": factions, "changes": changes, "offers": offers}));
                    done += 1;
                }
            }
        })
        .expect("thread");
    h.join().expect("worker");
}
