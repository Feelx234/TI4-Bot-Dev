//! Play a list of tables with any seat specs (lane selfplay-3: the league games of the Plackett-Luce ladder).
//!
//! ```text
//! mcts_tables --tables IN.jsonl --out OUT.jsonl [--workers 4] [--max-rounds 12] [--bot-version N]
//! ```
//!
//! * `IN.jsonl`: one table per line, `{"id": "...", "seed": N, "seats": [SPEC x 4], "players": [NAME x 4]}`; a `SPEC` is a seat spec of
//!   `ti4_mcts::seats` (`rule` or `mcts:net=...,sims=...`), `players` the names the ladder rates (two seats may be the same player).
//! * `OUT.jsonl`: one line per finished table, appended as it ends: the input's fields and `factions`, `z` (1 for the winner; a game stopped
//!   by the round cap: the seats with the most points share it), `vp`, `finished`, `round`, `error`, `seconds`. Tables whose `id` is in
//!   `OUT.jsonl` already are skipped (resumable).

use std::collections::BTreeSet;
use std::io::Write as _;
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

use serde_json::{Value, json};
use ti4_engine_search::driver::Limits;
use ti4_mcts::seats::{NetCache, SeatSpec, bot_version_from_args, play_table, score};

#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;

struct Table {
    line: Value,
    seed: u64,
    specs: Vec<SeatSpec>,
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let get = |flag: &str| args.iter().position(|a| a == flag).and_then(|i| args.get(i + 1)).cloned();
    let fail = |e: String| -> ! {
        eprintln!("{e}");
        std::process::exit(2)
    };
    let bot_version = bot_version_from_args(&args).unwrap_or_else(|e| fail(e));
    let input = PathBuf::from(get("--tables").unwrap_or_else(|| fail("--tables IN.jsonl".to_owned())));
    let out = PathBuf::from(get("--out").unwrap_or_else(|| fail("--out OUT.jsonl".to_owned())));
    let workers: usize = get("--workers").and_then(|v| v.parse().ok()).unwrap_or(4).max(1);
    let limits = Limits { max_steps: 20_000, max_rounds: get("--max-rounds").and_then(|v| v.parse().ok()).unwrap_or(12) };
    let done: BTreeSet<String> = std::fs::read_to_string(&out)
        .unwrap_or_default()
        .lines()
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
        .filter_map(|v| v.get("id").and_then(Value::as_str).map(str::to_owned))
        .collect();
    let text = std::fs::read_to_string(&input).unwrap_or_else(|e| fail(format!("{}: {e}", input.display())));
    let mut nets = NetCache::default();
    let mut tables = Vec::new();
    for (n, l) in text.lines().enumerate().filter(|(_, l)| !l.trim().is_empty()) {
        let line: Value = serde_json::from_str(l).unwrap_or_else(|e| fail(format!("line {}: {e}", n + 1)));
        let id = line.get("id").and_then(Value::as_str).unwrap_or_else(|| fail(format!("line {}: no id", n + 1))).to_owned();
        if done.contains(&id) {
            continue;
        }
        let seed = line.get("seed").and_then(Value::as_u64).unwrap_or_else(|| fail(format!("line {}: no seed", n + 1)));
        let specs = line
            .get("seats")
            .and_then(Value::as_array)
            .unwrap_or_else(|| fail(format!("line {}: no seats", n + 1)))
            .iter()
            .map(|s| SeatSpec::parse(s.as_str().unwrap_or_default(), &mut nets).unwrap_or_else(|e| fail(format!("line {}: {e}", n + 1))))
            .collect();
        tables.push(Table { line, seed, specs });
    }
    eprintln!("rule bot version {bot_version}: {} tables to play ({} done before)", tables.len(), done.len());
    let next = AtomicUsize::new(0);
    let sink = Mutex::new(std::fs::OpenOptions::new().create(true).append(true).open(&out).unwrap_or_else(|e| fail(format!("{}: {e}", out.display()))));
    let finished = AtomicUsize::new(0);
    let started = Instant::now();
    std::thread::scope(|s| {
        for _ in 0..workers {
            let (tables, next, sink, finished) = (&tables, &next, &sink, &finished);
            std::thread::Builder::new()
                .stack_size(64 << 20)
                .spawn_scoped(s, move || {
                    loop {
                        let i = next.fetch_add(1, Ordering::Relaxed);
                        let Some(t) = tables.get(i) else { break };
                        let t0 = Instant::now();
                        let mut line = t.line.clone();
                        let m = line.as_object_mut().expect("a table line is an object");
                        m.insert("rule_bot_version".into(), json!(bot_version));
                        match play_table(t.seed, &t.specs, limits, None) {
                            Err(e) => {
                                m.insert("error".into(), json!(e));
                            }
                            Ok(g) => {
                                let (z, vp) = score(&g.outcome);
                                m.insert("factions".into(), json!(g.factions));
                                m.insert("z".into(), json!(z));
                                m.insert("vp".into(), json!(vp));
                                m.insert("finished".into(), json!(g.outcome.finished));
                                m.insert("round".into(), json!(g.outcome.round));
                                m.insert("error".into(), json!(g.error));
                            }
                        }
                        m.insert("seconds".into(), json!(t0.elapsed().as_secs_f64()));
                        if let Ok(mut f) = sink.lock() {
                            let _ = writeln!(f, "{line}");
                            let _ = f.flush();
                        }
                        let n = finished.fetch_add(1, Ordering::Relaxed) + 1;
                        if n % 20 == 0 {
                            eprintln!("[{:.0} s] {n} / {} tables", started.elapsed().as_secs_f64(), tables.len());
                        }
                    }
                })
                .expect("a worker starts");
        }
    });
    eprintln!("done: {} tables in {:.0} s", finished.load(Ordering::Relaxed), started.elapsed().as_secs_f64());
}
