//! Play a list of tables with any seat specs (lane selfplay-3: the league games of the Plackett-Luce ladder).
//!
//! ```text
//! mcts_tables --tables IN.jsonl --out OUT.jsonl [--workers 4] [--max-rounds 12] [--bot-version N]
//!              [--record DIR [--lambda 0.95]] [--prod-explore EPS --prod-k K] [--prod-log auto|PATH]
//!              [--answer-log PATH | env TI4_ANSWER_LOG=PATH]
//!
//! `--record DIR` (lane distill-1) writes the training data of every MCTS seat (features, the Gumbel search's improved policy, TD(lambda)
//! value and outcome targets, as `mcts_selfplay` does) to one shard `DIR/s<seed>-w<worker>` per game, written BEFORE the result line, so a
//! restart never has a result without its shard. Recording does not change play (the search is seeded by the game seed).
//! ```
//!
//! `--answer-log PATH` (default off; flag off changes nothing) appends one JSON line per finished game to PATH: the game's complete answer
//! list, so that a pure-engine replay re-creates it (`replay_extract`, `docs/MCTS_REPLAYLOG.md`).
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
use ti4_mcts::seats::{NetCache, SeatSpec, bot_version_from_args, play_table_recording, prod_flags_from_args, score};
use ti4_mcts_features::shard::ShardWriter;

#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;

struct Table {
    line: Value,
    seed: u64,
    specs: Vec<SeatSpec>,
    lead_multi: u8,
    xp: Vec<Option<ti4_mcts::diversity::SeatXp>>,
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let get = |flag: &str| args.iter().position(|a| a == flag).and_then(|i| args.get(i + 1)).cloned();
    let fail = |e: String| -> ! {
        eprintln!("{e}");
        std::process::exit(2)
    };
    let bot_version = bot_version_from_args(&args).unwrap_or_else(|e| fail(e));
    ti4_mcts::goals::set_monitor(get("--goal-monitor").as_deref()).unwrap_or_else(|e| fail(e));
    ti4_mcts::seats::set_no_support_trade(args.iter().any(|a| a == "--no-support-trade"));
    ti4_mcts::waste::set_meter(args.iter().any(|a| a == "--waste-trace"));
    ti4_mcts::seats::set_rule_leadership_multi(args.iter().any(|a| a == "--rule-leadership-multi"));
    // `--rule-leadership-multi-seat N` (repeatable): the rule bot at place N buys by the product count; a table line's "lead_multi": [places] adds to it.
    let multi_seats: u8 = args.iter().enumerate().filter(|(_, a)| *a == "--rule-leadership-multi-seat").filter_map(|(i, _)| args.get(i + 1)?.parse::<u8>().ok()).fold(0, |m, p| m | 1u8.checked_shl(u32::from(p)).unwrap_or(0));
    let answer_log: Option<PathBuf> = get("--answer-log").or_else(|| std::env::var("TI4_ANSWER_LOG").ok().filter(|v| !v.is_empty())).map(PathBuf::from);
    let alog_sink = answer_log.as_ref().map(|p| Mutex::new(std::fs::OpenOptions::new().create(true).append(true).open(p).unwrap_or_else(|e| fail(format!("{}: {e}", p.display())))));
    let input = PathBuf::from(get("--tables").unwrap_or_else(|| fail("--tables IN.jsonl".to_owned())));
    let out = PathBuf::from(get("--out").unwrap_or_else(|| fail("--out OUT.jsonl".to_owned())));
    let workers: usize = get("--workers").and_then(|v| v.parse().ok()).unwrap_or(4).max(1);
    let starts_log: Option<PathBuf> = get("--starts-log").map(PathBuf::from);
    ti4_engine_search::driver::set_watchdog(get("--game-timeout").and_then(|v| v.parse().ok()).unwrap_or(0), get("--max-decisions").and_then(|v| v.parse().ok()).unwrap_or(0));
    let limits = Limits { max_steps: 20_000, max_rounds: get("--max-rounds").and_then(|v| v.parse().ok()).unwrap_or(12) };
    let record = get("--record").map(PathBuf::from);
    prod_flags_from_args(&args, record.as_deref().or(out.parent())).unwrap_or_else(|e| fail(e));
    let lambda: f32 = get("--lambda").and_then(|v| v.parse().ok()).unwrap_or(0.95);
    if let Some(r) = &record {
        std::fs::create_dir_all(r).unwrap_or_else(|e| fail(format!("{}: {e}", r.display())));
    }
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
        let lead_multi = line.get("lead_multi").and_then(Value::as_array).map_or(0, |a| a.iter().filter_map(Value::as_u64).fold(0u8, |m, p| m | 1u8.checked_shl(p as u32).unwrap_or(0))) | multi_seats;
        // `"xp": [null | {"prod":..,"lead":..,"split":..,"pay":..,"retreat":..,"vote":..,"knobs":"k=v,.."}, ..]` per seat (docs/MCTS_DIVERSITY.md).
        let xp = line
            .get("xp")
            .and_then(Value::as_array)
            .map(|a| a.iter().map(|v| if v.is_null() { None } else { Some(ti4_mcts::diversity::SeatXp::from_json(v).unwrap_or_else(|e| fail(format!("line {}: {e}", n + 1)))) }).collect())
            .unwrap_or_default();
        tables.push(Table { line, seed, specs, lead_multi, xp });
    }
    eprintln!("rule bot version {bot_version}: {} tables to play ({} done before)", tables.len(), done.len());
    let next = AtomicUsize::new(0);
    let sink = Mutex::new(std::fs::OpenOptions::new().create(true).append(true).open(&out).unwrap_or_else(|e| fail(format!("{}: {e}", out.display()))));
    let finished = AtomicUsize::new(0);
    let starts_lock = Mutex::new(());
    let started = Instant::now();
    std::thread::scope(|s| {
        for wid in 0..workers {
            let (tables, next, sink, finished, record, alog_sink) = (&tables, &next, &sink, &finished, &record, &alog_sink);
            let lead_log = args.iter().any(|a| a == "--lead-log");
            let (starts_log, starts_lock) = (&starts_log, &starts_lock);
            let trace_play = args.iter().any(|a| a == "--trace-play");
            let time_labels = args.iter().any(|a| a == "--time-labels");
            let time_gamma: f32 = get("--time-gamma").and_then(|v| v.parse().ok()).unwrap_or(0.0);
            std::thread::Builder::new()
                .stack_size(64 << 20)
                .spawn_scoped(s, move || {
                    loop {
                        let i = next.fetch_add(1, Ordering::Relaxed);
                        let Some(t) = tables.get(i) else { break };
                        if let Some(p) = &starts_log {
                            // the table this worker starts and the unix time (a generator watchdog reads it: started minus finished = in flight,
                            // dropped after 1,500 s). One write_all of the whole line under a lock: lines of two workers never interleave.
                            let id = t.line.get("id").and_then(Value::as_str).unwrap_or("");
                            let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
                            let rec = format!("{id} {now}\n");
                            let _guard = starts_lock.lock();
                            if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(p) {
                                let _ = f.write_all(rec.as_bytes());
                            }
                        }
                        let t0 = Instant::now();
                        let mut line = t.line.clone();
                        let m = line.as_object_mut().expect("a table line is an object");
                        m.insert("rule_bot_version".into(), json!(bot_version));
                        ti4_rule_bot::tuning::set_lead_multi_places(t.lead_multi);
                        ti4_engine_search::agent::set_lead_log(lead_log);
                        ti4_mcts::diversity::set_table_xp(t.xp.clone());
                        let _ = ti4_mcts::diversity::take_log();
                        ti4_engine_search::dummy::set_trace(trace_play);
                        if alog_sink.is_some() {
                            ti4_engine_search::answerlog::begin();
                        }
                        ti4_mcts::speed::begin_game();
                        let cpu0 = ti4_mcts::eval::thread_cpu_ns();
                        let played = play_table_recording(t.seed, &t.specs, limits, record.as_ref().map(|_| 0), None);
                        let answers = ti4_engine_search::answerlog::take();
                        match played {
                            Err(e) => {
                                m.insert("error".into(), json!(e));
                            }
                            Ok(mut g) => {
                                let (z, vp) = score(&g.outcome);
                                m.insert("factions".into(), json!(g.factions));
                                m.insert("z".into(), json!(z));
                                m.insert("vp".into(), json!(vp));
                                m.insert("support_vp".into(), json!(g.support_vp));
                                if lead_log {
                                    m.insert("lead".into(), json!(ti4_engine_search::agent::take_lead_log()));
}

                                let gr: Vec<Value> = g.seats.iter().map(|s| s.greedy.map_or(Value::Null, |x| json!([x.decisions, x.afterstates, x.terminal, x.failed, x.secs, x.diag_n, x.diag_rule, x.diag_search, x.diag_rule_search]))).collect();
                                let lf: Vec<Value> = g.seats.iter().map(|s| s.leaf.map_or(Value::Null, |x| json!([x.leaf_n, x.leaf_w2, x.leaf_g2]))).collect();
                                if lf.iter().any(|v| !v.is_null()) {
                                    m.insert("leaf".into(), json!(lf));
                                }
                                if gr.iter().any(|v| !v.is_null()) {
                                    m.insert("greedy".into(), json!(gr));
                                }
                                let hg = ti4_mcts_features::encode::take_gate_counters();
                                if hg[0] > 0 {
                                    m.insert("hgate".into(), json!(hg));
                                }
                                let xl = ti4_mcts::diversity::take_log();
                                if !xl.is_empty() {
                                    m.insert("xp_log".into(), json!(xl));
                                }
                                if g.seats.iter().any(|r| !r.goals.is_empty()) {
                                    m.insert("goal".into(), json!(g.seats.iter().map(|r| r.goals.iter().map(ti4_mcts::goals::report_json).collect::<Vec<_>>()).collect::<Vec<_>>()));
                                }
                                if let Some(mon) = &g.monitor {
                                    m.insert("monitor".into(), ti4_mcts::goals::monitor_json(mon));
                                }
                                if let Some(w) = ti4_mcts::waste::meter_result() {
                                    m.insert("waste".into(), w);
                                }
                                if let Some(c) = ti4_mcts::waste::take_counters() {
                                    m.insert("waste_ctr".into(), c);
                                }
                                {
                                    // The solo line: the exact moment of the win (fractional-round clock), per-round points, the dummies' counters.
                                    let c = &g.clock;
                                    let vp_end: Vec<Value> = (0..16).take_while(|r| *r < g.outcome.round.min(16) as usize).map(|r| json!(c.vp_end[r])).collect();
                                    m.insert("win".into(), c.win.map_or(Value::Null, |w| json!({"seat": w.seat, "round": w.round, "phase": ti4_engine_search::dummy::PHASE_NAMES[usize::from(w.phase)], "acts_round": w.acts_round, "acts_total": w.acts_total, "t": w.t})));
                                    m.insert("vp_end".into(), json!(vp_end));
                                    m.insert("home_bars".into(), json!(c.status_home_bars[..g.outcome.round.min(16) as usize]));
                                    m.insert("speaker".into(), json!(c.speaker0));
                                    m.insert("vp_t".into(), json!(c.vp_t.iter().zip(&c.vp_seen).map(|(t, n)| t[..usize::try_from(*n).unwrap_or(0)].to_vec()).collect::<Vec<_>>()));
                                    m.insert("homes".into(), json!(g.homes));
                                    m.insert("acts_total".into(), json!(&c.total[..t.specs.len().min(8)]));
                                    if !g.dummy_counters.is_empty() {
                                        m.insert("dummy".into(), json!(g.dummy_counters));
                                    }
                                    if !g.trace.is_empty() {
                                        m.insert("trace".into(), json!(g.trace));
                                    }
                                }
                                {
                                    let fb = ti4_mcts::search::take_fb_counts();
                                    if fb.iter().any(|x| *x > 0) {
                                        m.insert("fb".into(), json!(fb));
                                    }
                                }
                                if let (Some(sink), Some(a), None) = (alog_sink, &answers, &g.error) {
                                    let flags = |f: fn(&ti4_mcts::seats::MctsSpec) -> bool| -> Vec<u8> { t.specs.iter().map(|s| u8::from(matches!(s.base(), SeatSpec::Mcts(m) if f(m)))).collect() };
                                    let rec = json!({"v": 1, "id": m.get("id"), "seed": t.seed, "rules_version": ti4_engine_search::mcts_rules_version().unwrap_or(ti4_model::state::RULES_VERSION), "card_set": ti4_engine_search::mcts_spec(t.seed).card_set,
                                        "seats": m.get("seats"), "factions": g.factions, "hgate": flags(|x| x.hgate), "reach": flags(|x| x.reach),
                                        "n": a.ix.len(), "a": a.pack(), "x": a.ext, "end": a.end, "vp": vp, "round": g.outcome.round, "finished": g.outcome.finished});
                                    if let Ok(mut f) = sink.lock() {
                                        let _ = writeln!(f, "{rec}");
                                        let _ = f.flush();
                                    }
                                }
                                // the leader fixes of the rule bot on this thread (docs/MCTS_LEADERFIX.md): bench result files with different flags must not be compared
                                m.insert("leaders".into(), json!(ti4_rule_bot::tuning::commander_free_infantry() && ti4_rule_bot::tuning::jolnar_commander_reroll()));
                                // rules version of the table game and the sabotage knob: bench result files with different rules / bot flags must not be compared (paired_diff warns)
                                m.insert("rules_version".into(), json!(ti4_engine_search::mcts_rules_version().unwrap_or(ti4_model::state::RULES_VERSION)));
                                m.insert("sabotage_targets".into(), json!(ti4_rule_bot::tuning::sabotage_sees_targets()));
                                m.insert("takenfix".into(), json!(true)); // the reaction-slot / dock memories travel with the position (docs/MCTS_TAKENFIX.md): results without the field are from the leaking bot
                                // the own-seat split rule per seat (docs/MCTS_OWNSEAT.md, default on for MCTS seats since 2026-11-16): results without the field are split off (paired_diff warns on a mix)
                                m.insert("own_split".into(), json!(t.specs.iter().enumerate().map(|(s, sp)| u8::from(ti4_mcts::seats::own_split_on(sp, u8::try_from(s).unwrap_or(u8::MAX)))).collect::<Vec<_>>()));
                                m.insert("heuristics".into(), json!(ti4_rule_bot::tuning::HEURISTIC_KNOBS.iter().all(|k| ti4_rule_bot::tuning::entry(k) == Some("true".to_owned()))));
                                m.insert("finished".into(), json!(g.outcome.finished));
                                m.insert("round".into(), json!(g.outcome.round));
                                m.insert("error".into(), json!(g.error));
                                // The seats that wrote records, only on a table with a fake-opponent seat (by default never recorded,
                                // docs/MCTS_TURNHORIZON_GENERATION.md): every other line is unchanged.
                                if record.is_some() && t.specs.iter().any(|sp| matches!(sp.base(), SeatSpec::Mcts(x) if x.cfg.fakeopp.is_some())) {
                                    m.insert("recorded_seats".into(), json!(g.recorders.iter().map(|(s, _)| *s).collect::<Vec<_>>()));
                                }
                                if let (Some(dir), None) = (record, &g.error) {
                                    let zv = [z[0], z[1], z[2], z[3]];
                                    let mut w = ShardWriter::new();
                                    let mut recs = 0usize;
                                    for (seat, mut rec) in std::mem::take(&mut g.recorders) {
                                        if time_labels {
                                            let c = &g.clock;
                                            let tg = ti4_mcts::selfplay::TlGame { win: c.win.filter(|x| x.seat == seat && g.outcome.finished), vp_t: c.vp_t[usize::from(seat).min(3)], vp_seen: c.vp_seen[usize::from(seat).min(3)], end_round: g.outcome.round, any_win: c.win.filter(|_| g.outcome.finished) };
                                            recs += rec.finish_tl(&zv, &vp, lambda, &mut w, &tg).0;
                                        } else if time_gamma > 0.0 {
                                            let tw = g.clock.win.filter(|x| x.seat == seat && g.outcome.finished).map(|x| x.t);
                                            recs += rec.finish_time(time_gamma, tw, f32::from(limits.max_rounds as u16), seat, &vp, &mut w);
                                        } else {
                                            recs += rec.finish(&zv, &vp, lambda, &mut w).0;
                                        }
                                    }
                                    let d = dir.join(format!("s{:08}-w{wid:02}", t.seed));
                                    match w.write(&d) {
                                        Ok(_) => {
                                            m.insert("records".into(), json!(recs));
                                        }
                                        Err(e) => eprintln!("write {}: {e}", d.display()),
                                    }
                                }
                                // Per MCTS seat: delegated (rule bot), forced, searched, undetermined and the failed expansions' count.
                                let counts: Vec<_> = g.seats.iter().zip(&t.specs).filter(|(_, sp)| sp.is_mcts()).map(|(r, _)| json!({"delegated": r.counts.delegated, "forced": r.counts.forced, "searched": r.counts.searched, "undetermined": r.counts.undetermined, "errors": r.error_samples.len(), "fused": [r.counts.fused_chosen, r.counts.fused_second, r.counts.fused_missed, r.stats.fused_nodes, r.stats.fused_pairs], "fused_follow": ti4_mcts::fuse::FOLLOW_CLASSES.iter().enumerate().filter(|(i, _)| r.stats.fused_follow[*i] + r.counts.fused_second_by[*i] > 0).map(|(i, c)| ((*c).to_owned(), json!([r.stats.fused_follow[i], r.counts.fused_second_by[i]]))).collect::<serde_json::Map<_, _>>(), "by_kind": ti4_mcts_features::kind::TreeKind::ALL.iter().filter(|k| r.counts.by_kind[k.index()] > 0).map(|k| (k.name().to_owned(), json!(r.counts.by_kind[k.index()]))).collect::<serde_json::Map<_, _>>()})).collect();
                                // K-averaged seats only (`kavg=`; a line without one is unchanged): [averaged decisions, candidate mismatches, searches, simulations].
                                let mut counts = counts;
                                for (c, r) in counts.iter_mut().zip(g.seats.iter().zip(&t.specs).filter(|(_, sp)| sp.is_mcts()).map(|(r, _)| r)) {
                                    if r.counts.kavg > 0 {
                                        c["kavg"] = json!([r.counts.kavg, r.counts.kavg_mismatch, r.stats.searches, r.stats.sims]);
                                    }
                                }
                                m.insert("counts".into(), json!(counts));
                                // The fake-opponent search's counters (`fakeopp=1` seats only: a line without such a seat is unchanged).
                                let fake: Vec<Value> = g.seats.iter().zip(&t.specs).filter(|(r, sp)| sp.is_mcts() && r.stats.fake.searches > 0).map(|(r, _)| r.stats.fake.json()).collect();
                                if !fake.is_empty() {
                                    m.insert("fakeopp".into(), json!(fake));
                                }
                                if ti4_mcts::speed::on() {
                                    let sp: Vec<Value> = g.seats.iter().zip(&t.specs).filter(|(_, sp)| sp.is_mcts()).map(|(r, _)| r.speed.as_ref().map_or(Value::Null, ti4_mcts::speed::SpeedDiag::json)).collect();
                                    m.insert("speed".into(), json!(sp));
                                    m.insert("evals_rep".into(), json!(ti4_mcts::speed::eval_counts()));
                                    m.insert("cpu_s".into(), json!(ti4_mcts::eval::thread_cpu_ns().saturating_sub(cpu0) as f64 / 1e9));
                                }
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
