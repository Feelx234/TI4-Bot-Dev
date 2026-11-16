//! Replay recorded games from an answer log with no agent and compare the end state with the logged digest (docs/MCTS_TAKENFIX.md).
//!
//! ```text
//! replay_check --answers LOG.jsonl [--max N] [--skip N] [--rules V]
//! ```
//!
//! Every game (at most `N` after `skip`, only those of rules version `V` when given) is replayed at its own rules version; prints one line
//! per game and `ok`/`bad` totals. Exit code 1 if a game does not replay to its logged end.

use serde_json::Value;
use ti4_engine_search::answerlog::{self, AnswerLog};
use ti4_engine_search::{mcts_spec, start};

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let get = |flag: &str| args.iter().position(|a| a == flag).and_then(|i| args.get(i + 1)).cloned();
    let path = get("--answers").expect("--answers LOG.jsonl");
    let max: usize = get("--max").and_then(|v| v.parse().ok()).unwrap_or(usize::MAX);
    let skip: usize = get("--skip").and_then(|v| v.parse().ok()).unwrap_or(0);
    let rules: Option<u64> = get("--rules").and_then(|v| v.parse().ok());
    let h = std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            let text = std::fs::read_to_string(&path).expect("read log");
            let (mut ok, mut bad) = (0usize, 0usize);
            for l in text.lines().filter(|l| !l.trim().is_empty()).skip(skip) {
                if ok + bad >= max {
                    break;
                }
                let v: Value = serde_json::from_str(l).expect("json");
                if rules.is_some() && v["rules_version"].as_u64() != rules {
                    continue;
                }
                let seed = v["seed"].as_u64().expect("seed");
                let ix = AnswerLog::unpack(v["a"].as_str().unwrap_or_default()).expect("answers");
                let ext: Vec<(u32, String)> = v["x"].as_array().map(|a| a.iter().filter_map(|e| Some((e[0].as_u64()? as u32, e[1].as_str()?.to_owned()))).collect()).unwrap_or_default();
                let mut spec = mcts_spec(seed);
                spec.card_set = v["card_set"].as_str().map(str::to_owned);
                spec.rules_version = v["rules_version"].as_u64().and_then(|r| u32::try_from(r).ok());
                let mut pos = start(&spec).expect("start");
                let res = answerlog::replay(&mut pos, &ix, &ext, usize::MAX, |_, _| {});
                let end = answerlog::fingerprint(&pos);
                let logged = v["end"].as_str().unwrap_or_default();
                let good = res.is_ok() && end == logged;
                println!("seed {seed} rules {} answers {} {}", v["rules_version"], ix.len(), if good { "ok".to_owned() } else { format!("BAD {res:?} {end} != {logged}") });
                if good { ok += 1 } else { bad += 1 }
            }
            println!("ok {ok} bad {bad}");
            if bad > 0 {
                std::process::exit(1);
            }
        })
        .expect("thread");
    h.join().expect("worker");
}
