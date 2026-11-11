//! Labelled positions for the greedy value net (`docs/MCTS_GREEDY_VALUE.md`): whole games of four rule bots (epsilon-exploring at the tree
//! questions), every tree question's features with the VP each seat gains until the end of the round.
//!
//! ```text
//! mcts_greedy_data --games N --first SEED --out DIR [--workers 4] [--eps 0.1] [--per-shard 20] [--bot-version 7] [--no-support-trade]
//! ```
//! Shards in the ordinary format (`vp` column = gain / 10 rotated to the actor, `z` = the game's outcome); `DIR/summary.json`.

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

use serde_json::json;
use ti4_engine_search::agent::SeatAgent;
use ti4_engine_search::driver::{Limits, play};
use ti4_engine_search::{mcts_spec, start};
use ti4_mcts::greedy_data::{Collector, DataAgent};
use ti4_mcts::seats::{bot_version_from_args, set_no_support_trade};
use ti4_mcts::value::outcome_value;
use ti4_mcts_features::shard::ShardWriter;

#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;

#[derive(Default)]
struct Tot {
    games: u64,
    finished: u64,
    errors: Vec<String>,
    records: u64,
    hist_raw: [[u64; 6]; 3],
    hist_net: [[u64; 6]; 3],
    hist2: [[u64; 6]; 3],
    support_q: u64,
    support_moved: u64,
    support_seat_rounds: u64,
    support_points: i64,
    seat_rounds: u64,
    secs: f64,
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let get = |f: &str| args.iter().position(|a| a == f).and_then(|i| args.get(i + 1)).cloned();
    let fail = |e: String| -> ! {
        eprintln!("{e}");
        std::process::exit(2)
    };
    bot_version_from_args(&args).unwrap_or_else(|e| fail(e));
    set_no_support_trade(args.iter().any(|a| a == "--no-support-trade"));
    let games: u64 = get("--games").and_then(|v| v.parse().ok()).unwrap_or_else(|| fail("--games N".into()));
    let first: u64 = get("--first").and_then(|v| v.parse().ok()).unwrap_or_else(|| fail("--first SEED".into()));
    let out = PathBuf::from(get("--out").unwrap_or_else(|| fail("--out DIR".into())));
    let workers: usize = get("--workers").and_then(|v| v.parse().ok()).unwrap_or(4).max(1);
    let eps: f64 = get("--eps").and_then(|v| v.parse().ok()).unwrap_or(0.1);
    let per_shard: u64 = get("--per-shard").and_then(|v| v.parse().ok()).unwrap_or(20);
    let limits = Limits { max_steps: 20_000, max_rounds: 12 };
    let version = ti4_mcts::selfplay::features_version_from_env();
    std::fs::create_dir_all(&out).unwrap_or_else(|e| fail(format!("{}: {e}", out.display())));
    let next = AtomicU64::new(first);
    let tot = Mutex::new(Tot::default());
    let started = Instant::now();
    std::thread::scope(|sc| {
        for id in 0..workers {
            let (next, tot, out) = (&next, &tot, &out);
            sc.spawn(move || {
                let mut w = ShardWriter::new();
                let mut extras: Vec<f32> = Vec::new();
                let (mut in_shard, mut shard_first) = (0u64, None::<u64>);
                let flush = |w: &mut ShardWriter, f: u64, extras: &mut Vec<f32>| {
                    let dir = out.join(format!("s{f:08}-w{id:02}"));
                    if let Err(e) = w.write(&dir) {
                        eprintln!("write {}: {e}", dir.display());
                    }
                    // extra.npy: [n, 9] per record in the shard's order, actor-relative: gain over the next round (4), that round took place (1), final points / 10 (4).
                    let n = extras.len() / 9;
                    if let Err(e) = ti4_mcts_features::npy::write_gz(&dir.join("extra.npy.gz"), ti4_mcts_features::npy::Dtype::F32, &[n, 9], &ti4_mcts_features::npy::f32_bytes(extras)) {
                        eprintln!("write extra {}: {e}", dir.display());
                    }
                    extras.clear();
                };
                loop {
                    let seed = next.fetch_add(1, Ordering::Relaxed);
                    if seed >= first + games {
                        break;
                    }
                    ti4_mcts::seats::install_tuning();
                    let t = Instant::now();
                    let mut pos = match start(&mcts_spec(seed)) {
                        Ok(p) => p,
                        Err(e) => {
                            tot.lock().unwrap().errors.push(format!("seed {seed}: {e}"));
                            continue;
                        }
                    };
                    let c = Rc::new(RefCell::new(Collector::new(seed, seed, version)));
                    let eps_game = [0.0, eps, eps * 2.5][(seed % 3) as usize];
                    let mut agents: Vec<Box<dyn SeatAgent>> = (0..4u64)
                        .map(|s| Box::new(DataAgent::new(Rc::clone(&c), eps_game, seed ^ (s << 56))) as Box<dyn SeatAgent>)
                        .collect();
                    let ended = play(&mut pos, &mut agents, limits, false, |_, _| {});
                    drop(agents);
                    let mut col = match Rc::try_unwrap(c) {
                        Ok(c) => c.into_inner(),
                        Err(_) => continue,
                    };
                    let mut t_lock = tot.lock().unwrap();
                    t_lock.games += 1;
                    t_lock.secs += t.elapsed().as_secs_f64();
                    if let Some(e) = ended.error {
                        t_lock.errors.push(format!("seed {seed}: {e}"));
                        continue;
                    }
                    t_lock.finished += u64::from(ended.outcome.finished);
                    col.end(&ended.outcome.vp, &pos.support_vp());
                    let z = outcome_value(&ended.outcome);
                    let sq = col.support;
                    t_lock.support_q += sq.questions;
                    t_lock.support_moved += sq.moved;
                    t_lock.support_seat_rounds += col.support_rounds.len() as u64;
                    t_lock.support_points += col.support_rounds.iter().map(|r| i64::from(r.2)).sum::<i64>();
                    for b in 0..3 {
                        for k in 0..6 {
                            t_lock.hist_raw[b][k] += col.hist_raw[b][k];
                            t_lock.hist_net[b][k] += col.hist_net[b][k];
                            t_lock.hist2[b][k] += col.hist2[b][k];
                        }
                    }
                    t_lock.records += col.done.len() as u64;
                    drop(t_lock);
                    if w.names.is_none() {
                        w.names.clone_from(&col.names);
                    }
                    for (r, gain, g2, m2) in col.done.drain(..) {
                        for k in 0..4 {
                            extras.push(g2[usize::from(r.meta.rel[k]) % 4]);
                        }
                        extras.push(f32::from(u8::from(m2)));
                        for k in 0..4 {
                            extras.push(f32::from(ended.outcome.vp.get(usize::from(r.meta.rel[k]) % 4).copied().unwrap_or(0)) / 10.0);
                        }
                        w.push_finished(r, &z, &gain, None);
                    }
                    shard_first.get_or_insert(seed);
                    in_shard += 1;
                    if in_shard >= per_shard {
                        flush(&mut w, shard_first.take().unwrap_or(seed), &mut extras);
                        in_shard = 0;
                    }
                }
                if in_shard > 0 {
                    flush(&mut w, shard_first.unwrap_or(first), &mut extras);
                }
            });
        }
    });
    let t = tot.lock().unwrap();
    let summary = json!({
        "games": t.games, "finished": t.finished, "errors": t.errors.iter().take(10).collect::<Vec<_>>(), "error_count": t.errors.len(),
        "records": t.records, "hist2_net_by_round_2_3_4plus": t.hist2, "hist_raw_by_round_1_2_3plus": t.hist_raw, "hist_net_by_round_1_2_3plus": t.hist_net,
        "support_trade_questions": t.support_q, "support_trades_moved": t.support_moved,
        "support_seat_rounds_with_points": t.support_seat_rounds, "support_points_net": t.support_points,
        "game_secs_mean": if t.games > 0 { t.secs / t.games as f64 } else { 0.0 }, "wall_secs": started.elapsed().as_secs_f64(),
        "eps": eps, "workers": workers,
    });
    let _ = std::fs::write(out.join("summary.json"), serde_json::to_string_pretty(&summary).unwrap_or_default());
    println!("{summary}");
}
