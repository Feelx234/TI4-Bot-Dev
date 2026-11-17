//! Where the rule bot's bought-objective reserve (`ti4_rule_bot::objectives::Reserve`) is lost (docs/MCTS_RB_V10.md, item 2). Read-only:
//! replays answer logs with no agent and, before every question of the action phase from round 3, computes each rule seat's reserve
//! through the rule bot's own view. A reserve that was set and is gone at the next question in the same round is a loss; it is
//! attributed to the question answered in between (actor, ask, pick).
//!
//! ```text
//! reserve_trace --answers LOG.jsonl [--max N] [--bot-version 9]
//! ```
//!
//! Prints one JSON line per game (`losses`: `[round, seat, reserve, label]`, `set`: rounds x seats with a reserve at the first action
//! question) and a total table on stderr.

use serde_json::{Value, json};
use std::collections::BTreeMap;
use ti4_engine_core::Seat;
use ti4_engine_search::Position;
use ti4_engine_search::answerlog::{self, AnswerLog};
use ti4_engine_search::{mcts_spec, start};
use ti4_rule_bot::objectives::Reserve;
use ti4_rule_bot_typed::seen_view::SeenView;

fn reserve_of(p: &Position, seat: Seat) -> Reserve {
    let t = p.table();
    let seen = p.seen_for(seat);
    let view = SeenView::new(&seen, &t.owners, t.content, t.sources, Some(&t.galaxy));
    let me = t.owners.id(seat).clone();
    ti4_rule_bot::backward::with_verdict_memo(&view, || Reserve::of(&view, &me))
}

/// Why a reserve is gone: `free` (a met requirement worth as much now), `bought` (another bought objective is still affordable), `spent`.
fn cause(p: &Position, seat: Seat) -> &'static str {
    let t = p.table();
    let seen = p.seen_for(seat);
    let view = SeenView::new(&seen, &t.owners, t.content, t.sources, Some(&t.galaxy));
    let me = t.owners.id(seat).clone();
    let goals = ti4_rule_bot::backward::with_verdict_memo(&view, || {
        ti4_rule_bot::objectives::goals_now(&view, &me)
    });
    if goals.iter().any(|g| !g.secret && !g.bought && g.satisfied) {
        "free"
    } else if goals.iter().any(|g| !g.secret && g.bought && g.satisfied) {
        "bought"
    } else {
        "spent"
    }
}

fn label(p: &Position, ix: &[u32], ext: &[(u32, String)], n: usize) -> String {
    let Some(c) = p.choice() else { return "none".to_owned() };
    let ask = format!("{:?}", c.ask);
    let ask: String = ask.chars().take(40).collect();
    let picked = if ext.iter().any(|(k, _)| *k as usize == n) {
        "ext".to_owned()
    } else {
        ix.get(n).and_then(|i| c.opts.as_slice().get(*i as usize)).map_or_else(|| "?".to_owned(), |o| format!("{o:?}").chars().take(40).collect())
    };
    format!("{}|{ask}|{picked}", c.actor.0)
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let get = |flag: &str| args.iter().position(|a| a == flag).and_then(|i| args.get(i + 1)).cloned();
    let path = get("--answers").expect("--answers LOG.jsonl");
    let max: usize = get("--max").and_then(|v| v.parse().ok()).unwrap_or(usize::MAX);
    let version: u32 = get("--bot-version").and_then(|v| v.parse().ok()).unwrap_or(9);
    let h = std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            ti4_rule_bot::tuning::set(ti4_rule_bot::tuning::for_version(version));
            let text = std::fs::read_to_string(&path).expect("read log");
            let mut by_kind: BTreeMap<String, usize> = BTreeMap::new();
            let (mut set_total, mut lost_total, mut done) = (0usize, 0usize, 0usize);
            for l in text.lines().filter(|l| !l.trim().is_empty()) {
                if done >= max {
                    break;
                }
                let v: Value = serde_json::from_str(l).expect("json");
                let seats: Vec<String> = v["seats"].as_array().map(|a| a.iter().filter_map(|s| s.as_str().map(str::to_owned)).collect()).unwrap_or_default();
                if v["finished"] != json!(true) {
                    continue;
                }
                let rule: Vec<u8> = seats.iter().enumerate().filter(|(_, s)| *s == "rule").filter_map(|(i, _)| u8::try_from(i).ok()).collect();
                let seed = v["seed"].as_u64().expect("seed");
                let ix = AnswerLog::unpack(v["a"].as_str().unwrap_or_default()).expect("answers");
                let ext: Vec<(u32, String)> = v["x"].as_array().map(|a| a.iter().filter_map(|e| Some((e[0].as_u64()? as u32, e[1].as_str()?.to_owned()))).collect()).unwrap_or_default();
                let mut spec = mcts_spec(seed);
                spec.card_set = v["card_set"].as_str().map(str::to_owned);
                spec.rules_version = v["rules_version"].as_u64().and_then(|r| u32::try_from(r).ok());
                let mut pos = start(&spec).expect("start");
                let mut prev: BTreeMap<u8, (u32, Reserve)> = BTreeMap::new();
                let mut first: BTreeMap<(u32, u8), bool> = BTreeMap::new();
                let mut last_label = String::new();
                let mut losses = Vec::new();
                let res = answerlog::replay(&mut pos, &ix, &ext, usize::MAX, |p, k| {
                    let round = p.round();
                    if p.phase_ix() == 1 && round >= 3 {
                        for &s in &rule {
                            let r = reserve_of(p, Seat(s));
                            first.entry((round, s)).or_insert(!r.is_empty());
                            if let Some((pr, before)) = prev.get(&s)
                                && *pr == round
                                && !before.is_empty()
                                && r.is_empty()
                            {
                                losses.push(json!([round, s, format!("{before:?}"), last_label.clone(), cause(p, Seat(s))]));
                            }
                            prev.insert(s, (round, r));
                        }
                    }
                    last_label = label(p, &ix, &ext, k);
                });
                if let Err(e) = res {
                    eprintln!("seed {seed}: {e}");
                    continue;
                }
                let set = first.values().filter(|b| **b).count();
                set_total += set;
                lost_total += losses.len();
                for x in &losses {
                    let lb = x[3].as_str().unwrap_or_default();
                    let mut parts = lb.splitn(3, '|');
                    let actor = parts.next().unwrap_or_default();
                    let ask = parts.next().unwrap_or_default();
                    let ask_head: String = ask.chars().take_while(|c| *c != '{' && *c != '(').collect();
                    let own = if actor == x[1].to_string() { "own" } else { "other" };
                    *by_kind.entry(format!("{} {own} {ask_head}", x[4].as_str().unwrap_or_default())).or_default() += 1;
                }
                println!("{}", json!({"seed": seed, "set": set, "losses": losses}));
                done += 1;
            }
            eprintln!("games {done}: reserve set at the first action question {set_total} seat-rounds, losses {lost_total}");
            let mut rows: Vec<_> = by_kind.into_iter().collect();
            rows.sort_by(|a, b| b.1.cmp(&a.1));
            for (k, n) in rows {
                eprintln!("  {n:5} {k}");
            }
        })
        .expect("thread");
    h.join().expect("worker");
}
