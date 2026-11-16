//! Who answers which question, and how often the answer is the rule bot's seeded random pick (docs/MCTS_RANDOMAUDIT.md). Read-only: it
//! replays answer logs with no agent (as `leader_usage`), asks the rule bot (`RuleBotAgent::seeing`, with the version-7 tuning the v5 games
//! played) what it WOULD answer at every decision and reads its "smart" flag (`false`: no rule matched, the random pick stood). It changes no
//! game and writes only to stdout.
//!
//! ```text
//! random_audit --answers LOG.jsonl[,LOG2..] [--max N] [--skip N]
//! ```
//!
//! One JSON line at the end: `games`, `rows` = per `Area.Variant|subtype` key and per decider class (0 `net` = tree kind of a net seat,
//! 1 rule bot answering for the net seat, 2 rule bot answering for an opponent seat): `n` asked, `real` (more than one option), `smart`
//! (rule opinion, or a tree kind, or a multi-pick payment), `rand` (real choices left to the random pick), `opts` (sum of options over the
//! random real ones), `first_rand` (random ones where the recorded answer was option 0), a sample prompt with options and the per-faction
//! split `[opponent, net seat]` of the random real ones.

use std::collections::{BTreeMap, HashMap};

use serde_json::{Value, json};
use ti4_engine_search::agent::RuleBotAgent;
use ti4_engine_search::answerlog::{self, AnswerLog};
use ti4_engine_search::{mcts_spec, start};
use ti4_mcts_features::kind::{ask_name, tree_kind};

#[derive(Default)]
struct Row {
    n: [u64; 3],
    real: [u64; 3],
    smart: [u64; 3],
    rand: [u64; 3],
    opts: [u64; 3],
    first_rand: [u64; 3],
    games: [u64; 3],
    cells: [u64; 3],
    by_faction: BTreeMap<String, [u64; 2]>,
    labels: BTreeMap<String, u64>,
    smart_pick: [BTreeMap<String, u64>; 2],
    sample: String,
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
            // The tuning of the v5 games: bot version 7, no Support trades, Leadership's several-token purchase.
            // Default version 7 (the v5 games); `--bot-version N`, `--bot-set k=v` and `--heuristics on|off` (docs/MCTS_HEURISTICS.md) change it.
            ti4_mcts::seats::set_bot_version(7).expect("version");
            ti4_mcts::seats::bot_version_from_args(&args).expect("bot flags");
            ti4_mcts::seats::set_no_support_trade(true);
            ti4_mcts::seats::set_rule_leadership_multi(true);
            ti4_mcts::seats::install_tuning();
            let mut rows: BTreeMap<String, Row> = BTreeMap::new();
            let mut done = 0usize;
            let mut seen_lines = 0usize;
            let mut decisions = [0u64; 3];
            let agent = RuleBotAgent::seeing();
            for p in paths.split(',') {
                let text = std::fs::read_to_string(p).expect("read log");
                for l in text.lines().filter(|l| !l.trim().is_empty()) {
                    seen_lines += 1;
                    if seen_lines <= skip {
                        continue;
                    }
                    if done >= max {
                        break;
                    }
                    let v: Value = serde_json::from_str(l).expect("json");
                    if !v["rules_version"].as_u64().is_some_and(|r| (u64::from(ti4_model::state::MIN_SUPPORTED_RULES_VERSION)..=u64::from(ti4_model::state::RULES_VERSION)).contains(&r)) {
                        continue;
                    }
                    let seed = v["seed"].as_u64().expect("seed");
                    let ix = AnswerLog::unpack(v["a"].as_str().unwrap_or_default()).expect("answers");
                    let ext: Vec<(u32, String)> = v["x"].as_array().map(|a| a.iter().filter_map(|e| Some((e[0].as_u64()? as u32, e[1].as_str()?.to_owned()))).collect()).unwrap_or_default();
                    let net: Vec<bool> = v["seats"].as_array().map(|a| a.iter().map(|s| !s.as_str().is_some_and(|t| t.starts_with("rule"))).collect()).unwrap_or_default();
                    let mut spec = mcts_spec(seed);
                    spec.card_set = v["card_set"].as_str().map(str::to_owned);
                    // Replayed at the log's own rules version (docs/MCTS_SABOTAGE.md).
                    spec.rules_version = v["rules_version"].as_u64().and_then(|r| u32::try_from(r).ok());
                    let mut pos = start(&spec).expect("start");
                    let mut seen_keys: HashMap<(String, usize), ()> = HashMap::new();
                    let mut seen_cells: HashMap<(String, usize, u32), ()> = HashMap::new();
                    let res = answerlog::replay(&mut pos, &ix, &ext, usize::MAX, |p, n| {
                        let Some(choice) = p.choice() else { return };
                        let Some(rendered) = p.rendered() else { return };
                        if rendered.options.is_empty() {
                            return;
                        }
                        let seat = usize::from(choice.actor.0);
                        let is_net = net.get(seat).copied().unwrap_or(false);
                        let nopts = rendered.options.len();
                        let sub = rendered.context.as_ref().map_or("-", |c| c.subtype.as_str()).to_owned();
                        let key = format!("{}|{}", ask_name(&choice.ask), sub);
                        let tree = tree_kind(&choice.ask).is_some();
                        let multi = key.starts_with("Production.Pay|") || key.starts_with("Production.Purchase|");
                        // class: 0 net tree kind, 1 rule bot for the net seat, 2 rule bot for an opponent
                        let class = if is_net && tree { 0 } else if is_net { 1 } else { 2 };
                        let row = rows.entry(key.clone()).or_default();
                        row.n[class] += 1;
                        decisions[class] += 1;
                        if seen_keys.insert((key.clone(), class), ()).is_none() {
                            row.games[class] += 1;
                        }
                        if seen_cells.insert((key, seat, p.round()), ()).is_none() {
                            row.cells[class] += 1;
                        }
                        if nopts < 2 {
                            return;
                        }
                        row.real[class] += 1;
                        if class == 0 || multi {
                            // Net tree kinds are the net's; payments and purchases go to the rule bot's multi answer (deliberate).
                            row.smart[class] += 1;
                            return;
                        }
                        let Ok((picked, _, smart, _)) = agent.pick(p) else { return };
                        if smart {
                            row.smart[class] += 1;
                            let label: String = rendered.options[picked].id.split('|').next().unwrap_or("").chars().take(36).collect();
                            *row.smart_pick[class - 1].entry(label).or_default() += 1;
                        } else {
                            row.rand[class] += 1;
                            row.opts[class] += nopts as u64;
                            if ix.get(n).copied() == Some(0) {
                                row.first_rand[class] += 1;
                            }
                            let f = p.table().factions.get(seat).cloned().unwrap_or_default();
                            row.by_faction.entry(f).or_default()[usize::from(is_net)] += 1;
                            for o in &rendered.options {
                                if o.is_decline() {
                                    continue;
                                }
                                let label: String = o.id.split(['|']).next().unwrap_or("").chars().take(48).collect();
                                *row.labels.entry(label).or_default() += 1;
                            }
                            if row.sample.is_empty() {
                                let opts: Vec<String> = rendered.options.iter().take(5).map(|o| o.id.chars().take(40).collect()).collect();
                                row.sample = format!("{} => {}", rendered.prompt.chars().take(90).collect::<String>(), opts.join(" / "));
                            }
                        }
                    });
                    if let Err(e) = res {
                        eprintln!("seed {seed}: {e}");
                        continue;
                    }
                    done += 1;
                }
            }
            let out: Vec<Value> = rows
                .iter()
                .map(|(k, r)| json!({"key": k, "n": r.n, "real": r.real, "smart": r.smart, "rand": r.rand, "opts": r.opts, "first_rand": r.first_rand, "games": r.games, "cells": r.cells, "by_faction": r.by_faction, "labels": r.labels.iter().filter(|(_, c)| **c * 50 >= r.rand.iter().sum::<u64>()).collect::<BTreeMap<_, _>>(), "smart_pick": r.smart_pick.iter().map(|m| m.iter().filter(|(_, c)| **c >= 5).collect::<BTreeMap<_, _>>()).collect::<Vec<_>>(), "sample": r.sample}))
                .collect();
            println!("{}", json!({"games": done, "decisions": decisions, "rows": out}));
        })
        .expect("thread");
    h.join().expect("worker");
}
