//! The self-play generator (lane L8, `docs/L8_RESUME.md`; plan 4.2).
//!
//! ```text
//! mcts_selfplay --net W.t4w --gen K --games N --first SEED --out DIR [--workers 4] [--sims 32/8] [--full 0.25] [--gumbel 1]
//!               [--mix 0.2] [--lambda 0.95] [--per-shard 20] [--max-rounds 12] [--max-secs S] [--seed X]
//!               [--m 8] [--mode round] [--rule3 0.5]  (--rule3: share of tables with one net seat against three rule bots)
//!               [--prod-explore EPS --prod-k K] [--prod-log auto|PATH]  (production exploration tags and per-window log, docs/MCTS_PRODUCTION_STAGE0.md)
//!               [--league A.t4w,B.t4w,...] [--league-frac 0.3] [--bot-version N]
//! ```
//!
//! * Every seat searches (`MctsAgent`, the net as evaluator, determinised roots, Gumbel noise `--gumbel` at the root for exploration);
//!   a share `--mix` of the tables (decided by the seed) puts the rule bot at 1 or 2 seats (league-lite: the net keeps seeing the
//!   benchmark's play; those seats are not recorded).
//! * Playout-cap randomisation: `--full` of the searches get the full budget and are recorded (features, the improved policy of the
//!   Gumbel search, the root value); the rest are fast and only feed the TD chain.
//! * Value targets: TD(`--lambda`) over the seat's next root values, ending in the outcome (`z`); the outcome itself as `zo`; the final
//!   points as `vp` (aux). Shards in the L1 format (`ti4-mcts-features::shard`), one per worker per `--per-shard` games, named
//!   `s<first seed>-w<worker>`; games with an engine error are dropped.
//! * League (lane selfplay-3): a share `--league-frac` of the tables (those without rule bots, decided by the seed) puts 1 or 2 seats of a
//!   net of `--league` (earlier generations, one drawn per seat by the seed) at the table; they search with the same settings and are
//!   not recorded (the learner's seats are). Their results are counted in `summary.json` (`league_*`).
//! * `--bot-version N`: the rule bot's tuning at the rule-bot seats and for every delegated question (`ti4_mcts::seats::set_bot_version`;
//!   7 = the staging Xxcha fixes).
//! * `--peek`: perfect-information roots (diagnostics only; the default determinises every root).
//! * `--max-secs`: stop starting games after that many seconds (the loop's time box); `DIR/summary.json` at the end.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

use serde_json::json;
use ti4_engine_search::driver::Limits;
use ti4_mcts::play::EvalSpec;
use ti4_mcts::search::{Config, Stats};
use ti4_mcts::seats::{MctsSpec, NetCache, SeatSpec, bot_version_from_args, prod_flags_from_args, play_table_recording, score};
use ti4_mcts_features::shard::ShardWriter;

#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;

fn mix(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9e37_79b9_7f4a_7c15);
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    x ^ (x >> 31)
}

fn unit(x: u64) -> f64 {
    (mix(x) >> 11) as f64 / (1u64 << 53) as f64
}

/// The rule-bot seats of the table of `seed` (empty: all four search).
fn rule_seats(seed: u64, share: f64) -> Vec<u8> {
    if unit(seed ^ 0x6d69_78) >= share {
        return Vec::new();
    }
    some_seats(seed, 0)
}

/// One or two seats of the table of `seed`, drawn by the seed (`salt` 0: the rule-bot seats as before).
fn some_seats(seed: u64, salt: u64) -> Vec<u8> {
    let seed = seed ^ salt;
    let n = 1 + (mix(seed ^ 0x6e) % 2) as usize;
    let mut seats: Vec<u8> = (0..4).collect();
    for i in 0..4 {
        let j = i + (mix(seed ^ (0x7370 + i as u64)) % (4 - i) as u64) as usize;
        seats.swap(i, j);
    }
    let mut out = seats[..n].to_vec();
    out.sort_unstable();
    out
}

/// Rule3 tables (lane distill-1): a share `share` of the tables has ONE net seat (drawn by the seed, recorded) against three rule bots.
fn rule3_seats(seed: u64, share: f64) -> Vec<u8> {
    if share <= 0.0 || unit(seed ^ 0x7233_7233) >= share {
        return Vec::new();
    }
    let learner = (mix(seed ^ 0x6c72) % 4) as u8;
    (0..4u8).filter(|s| *s != learner).collect()
}

/// The league seats of the table of `seed` (seat, index into the league) when it has no rule bot: a share `frac` of all tables.
fn league_seats(seed: u64, mix_share: f64, frac: f64, league: usize) -> Vec<(u8, usize)> {
    if league == 0 || frac <= 0.0 || unit(seed ^ 0x6c65_6167) * (1.0 - mix_share).max(1e-9) >= frac {
        return Vec::new();
    }
    some_seats(seed, 0x6c65_6167_7565).into_iter().map(|s| (s, (mix(seed ^ 0x6e65_74 ^ u64::from(s)) % league as u64) as usize)).collect()
}

#[derive(Default)]
struct Totals {
    games: u64,
    finished: u64,
    capped: u64,
    errors: Vec<String>,
    records: u64,
    td_gap: f64,
    mixed_tables: u64,
    league_tables: u64,
    learner_wins_league: f64,
    learner_seats_league: f64,
    league_wins: f64,
    league_seat_count: f64,
    mcts_wins_mixed: f64,
    mcts_seats_mixed: f64,
    rule_wins_mixed: f64,
    rule_seats_mixed: f64,
    wins_by_faction: std::collections::BTreeMap<String, f64>,
    rounds: std::collections::BTreeMap<u32, u64>,
    stats: Stats,
    searches: u64,
    full: u64,
    game_secs: f64,
    shards: Vec<String>,
    search_error_samples: Vec<String>,
    undetermined: u64,
}

struct Opts {
    spec: MctsSpec,
    league: Vec<MctsSpec>,
    league_frac: f64,
    generation: u32,
    mix: f64,
    rule3: f64,
    lambda: f32,
    per_shard: u64,
    limits: Limits,
    max_secs: f64,
}

fn worker(id: usize, o: &Opts, next: &AtomicU64, end: u64, out: &Path, tot: &Mutex<Totals>, started: Instant) {
    let mut w = ShardWriter::new();
    let mut first: Option<u64> = None;
    let mut in_shard = 0u64;
    let flush = |w: &mut ShardWriter, first: u64| {
        let dir = out.join(format!("s{first:08}-w{id:02}"));
        match w.write(&dir) {
            Ok(n) => {
                eprintln!("[{:.0} s] worker {id}: {} ({n} records)", started.elapsed().as_secs_f64(), dir.display());
                if let Ok(mut t) = tot.lock() {
                    t.shards.push(dir.display().to_string());
                }
            }
            Err(e) => eprintln!("worker {id}: write {}: {e}", dir.display()),
        }
    };
    loop {
        if started.elapsed().as_secs_f64() > o.max_secs {
            break;
        }
        let seed = next.fetch_add(1, Ordering::Relaxed);
        if seed >= end {
            break;
        }
        let mut rules = rule3_seats(seed, o.rule3);
        if rules.is_empty() {
            rules = rule_seats(seed, o.mix);
        }
        let league = if rules.is_empty() { league_seats(seed, o.mix, o.league_frac, o.league.len()) } else { Vec::new() };
        let specs: Vec<SeatSpec> = (0..4u8)
            .map(|s| {
                if rules.contains(&s) {
                    SeatSpec::Rule
                } else if let Some((_, i)) = league.iter().find(|(x, _)| *x == s) {
                    SeatSpec::Mcts(Box::new(o.league[*i].clone()))
                } else {
                    SeatSpec::Mcts(Box::new(o.spec.clone()))
                }
            })
            .collect();
        let learner: Vec<u8> = (0..4u8).filter(|s| !rules.contains(s) && !league.iter().any(|(x, _)| x == s)).collect();
        let g = match play_table_recording(seed, &specs, o.limits, Some(o.generation), Some(&learner)) {
            Ok(g) => g,
            Err(e) => {
                if let Ok(mut t) = tot.lock() {
                    t.errors.push(format!("seed {seed}: {e}"));
                }
                continue;
            }
        };
        let Ok(mut t) = tot.lock() else { break };
        t.games += 1;
        if let Some(e) = &g.error {
            t.errors.push(format!("seed {seed}: {e}"));
            continue;
        }
        t.finished += u64::from(g.outcome.finished);
        t.capped += u64::from(!g.outcome.finished);
        *t.rounds.entry(g.outcome.round).or_default() += 1;
        t.game_secs += g.secs;
        let (z, vp) = score(&g.outcome);
        let zv = [z[0], z[1], z[2], z[3]];
        for (i, f) in g.factions.iter().enumerate() {
            *t.wins_by_faction.entry(f.clone()).or_default() += f64::from(z[i]);
        }
        if !league.is_empty() {
            t.league_tables += 1;
            for s in 0..4u8 {
                let zi = f64::from(z[usize::from(s)]);
                if learner.contains(&s) {
                    t.learner_wins_league += zi;
                    t.learner_seats_league += 1.0;
                } else {
                    t.league_wins += zi;
                    t.league_seat_count += 1.0;
                }
            }
        }
        if !rules.is_empty() {
            t.mixed_tables += 1;
            for s in 0..4u8 {
                let zi = f64::from(z[usize::from(s)]);
                if rules.contains(&s) {
                    t.rule_wins_mixed += zi;
                    t.rule_seats_mixed += 1.0;
                } else {
                    t.mcts_wins_mixed += zi;
                    t.mcts_seats_mixed += 1.0;
                }
            }
        }
        for r in &g.seats {
            t.stats.add(&r.stats);
            t.searches += r.counts.searched;
            t.full += r.counts.full;
            t.undetermined += r.counts.undetermined;
            for e in &r.error_samples {
                if t.search_error_samples.len() < 10 {
                    t.search_error_samples.push(format!("seed {seed}: {e}"));
                }
            }
        }
        drop(t);
        let mut recs = 0usize;
        let mut gap = 0.0f64;
        for (_, mut rec) in g.recorders {
            let (n, d) = rec.finish(&zv, &vp, o.lambda, &mut w);
            recs += n;
            gap += d * n as f64;
        }
        if let Ok(mut t) = tot.lock() {
            t.records += recs as u64;
            t.td_gap += gap;
            if t.games % 10 == 0 {
                eprintln!("[{:.0} s] {} games, {} records, {:.0} sims/s per worker", started.elapsed().as_secs_f64(), t.games, t.records, t.stats.sims_per_s());
            }
        }
        first.get_or_insert(seed);
        in_shard += 1;
        if in_shard >= o.per_shard {
            flush(&mut w, first.take().unwrap_or(seed));
            in_shard = 0;
        }
    }
    if let Some(f) = first
        && !w.is_empty()
    {
        flush(&mut w, f);
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let get = |flag: &str| args.iter().position(|a| a == flag).and_then(|i| args.get(i + 1)).cloned();
    let num = |flag: &str, d: f64| get(flag).and_then(|v| v.parse().ok()).unwrap_or(d);
    let fail = |e: String| -> ! {
        eprintln!("{e}");
        std::process::exit(2)
    };
    let bot_version = bot_version_from_args(&args).unwrap_or_else(|e| fail(e));
    eprintln!("rule bot version {bot_version}");
    let net_path = get("--net").unwrap_or_else(|| fail("--net W.t4w".to_owned()));
    let out = PathBuf::from(get("--out").unwrap_or_else(|| fail("--out DIR".to_owned())));
    prod_flags_from_args(&args, Some(&out)).unwrap_or_else(|e| fail(e));
    let mut nets = NetCache::default();
    let net = nets.get(&net_path).unwrap_or_else(|e| fail(e));
    let sims = get("--sims").unwrap_or_else(|| "32/8".to_owned());
    let (sf, ss) = sims.split_once('/').unwrap_or((&sims, &sims));
    let cfg = Config {
        sims_full: sf.parse().unwrap_or(32),
        sims_fast: ss.parse().unwrap_or(8),
        full_fraction: num("--full", 0.25),
        max_considered: num("--m", 8.0) as usize,
        round: if get("--mode").as_deref() == Some("round") { Some(ti4_mcts::round::RoundCfg::default()) } else { None },
        gumbel_scale: num("--gumbel", 1.0) as f32,
        seed: num("--seed", f64::from(0x6d63_7473u32)) as u64,
        ..Config::default()
    };
    let peek = args.iter().any(|a| a == "--peek");
    let league_paths: Vec<String> = get("--league").map(|t| t.split(',').filter(|x| !x.is_empty()).map(str::to_owned).collect()).unwrap_or_default();
    let league: Vec<MctsSpec> = league_paths
        .iter()
        .map(|p| MctsSpec { cfg: cfg.clone(), eval: EvalSpec::Net(nets.get(p).unwrap_or_else(|e| fail(e))), peek, choose: Default::default(), greedy: None, time: None, hgate: false, reach: false, ens: Vec::new() })
        .collect();
    let o = Opts {
        spec: MctsSpec { cfg: cfg.clone(), eval: EvalSpec::Net(net), peek, choose: Default::default(), greedy: None, time: None, hgate: false, reach: false, ens: Vec::new() },
        league,
        league_frac: num("--league-frac", 0.0),
        generation: num("--gen", 0.0) as u32,
        mix: num("--mix", 0.2),
        rule3: num("--rule3", 0.0),
        lambda: num("--lambda", 0.95) as f32,
        per_shard: num("--per-shard", 20.0).max(1.0) as u64,
        limits: Limits { max_steps: 20_000, max_rounds: num("--max-rounds", 12.0) as u32 },
        max_secs: num("--max-secs", f64::INFINITY),
    };
    let games = num("--games", 100.0) as u64;
    let first = num("--first", 1_000_000.0) as u64;
    let workers = num("--workers", 4.0).max(1.0) as usize;
    if let Err(e) = std::fs::create_dir_all(&out) {
        fail(format!("{}: {e}", out.display()));
    }
    let next = AtomicU64::new(first);
    let tot = Mutex::new(Totals::default());
    let started = Instant::now();
    std::thread::scope(|s| {
        for id in 0..workers {
            let (o, next, out, tot) = (&o, &next, &out, &tot);
            std::thread::Builder::new()
                .stack_size(64 << 20)
                .spawn_scoped(s, move || worker(id, o, next, first + games, out, tot, started))
                .expect("a worker starts");
        }
    });
    let t = tot.into_inner().unwrap_or_default();
    let ok = (t.games as usize).saturating_sub(t.errors.len()).max(1) as f64;
    let share = |w: f64, n: f64| if n > 0.0 { w / n } else { 0.0 };
    let summary = json!({
        "net": net_path, "gen": o.generation, "rule_bot_version": bot_version, "league": league_paths, "league_frac": o.league_frac,
        "league_tables": t.league_tables, "learner_share_in_league": share(t.learner_wins_league, t.learner_seats_league), "learner_seats_in_league": t.learner_seats_league,
        "league_share_in_league": share(t.league_wins, t.league_seat_count), "league_seats_in_league": t.league_seat_count, "first": first, "games_asked": games, "games": t.games, "finished": t.finished, "round_capped": t.capped,
        "errors": t.errors.len(), "error_samples": t.errors.iter().take(10).collect::<Vec<_>>(),
        "records": t.records, "records_per_game": t.records as f64 / ok, "td_target_l1_gap_to_outcome": if t.records > 0 { t.td_gap / t.records as f64 } else { 0.0 },
        "config": {"sims_full": cfg.sims_full, "sims_fast": cfg.sims_fast, "full_fraction": cfg.full_fraction, "gumbel_scale": cfg.gumbel_scale,
                   "mix": o.mix, "lambda": o.lambda, "max_rounds": o.limits.max_rounds, "workers": workers, "determinised": !o.spec.peek},
        "mixed_tables": t.mixed_tables, "mcts_share_in_mixed": share(t.mcts_wins_mixed, t.mcts_seats_mixed), "mcts_seats_in_mixed": t.mcts_seats_mixed,
        "rule_share_in_mixed": share(t.rule_wins_mixed, t.rule_seats_mixed), "rule_seats_in_mixed": t.rule_seats_mixed,
        "wins_by_faction": t.wins_by_faction, "rounds": t.rounds.iter().map(|(k, v)| (k.to_string(), *v)).collect::<std::collections::BTreeMap<_, _>>(),
        "searches": t.searches, "full_searches": t.full, "sims": t.stats.sims, "sims_per_s_per_worker": t.stats.sims_per_s(),
        "eval_ms_per_sim": t.stats.eval_ns as f64 / 1e6 / t.stats.sims.max(1) as f64, "engine_ms_per_sim": t.stats.engine_ns as f64 / 1e6 / t.stats.sims.max(1) as f64,
        "undetermined_roots": t.undetermined, "search_errors": t.stats.errors, "search_error_samples": t.search_error_samples, "mean_game_secs": t.game_secs / ok, "wall_secs": started.elapsed().as_secs_f64(), "shards": t.shards,
    });
    let text = serde_json::to_string_pretty(&summary).unwrap_or_default();
    if let Err(e) = std::fs::write(out.join("summary.json"), &text) {
        eprintln!("summary: {e}");
    }
    println!("{text}");
}
