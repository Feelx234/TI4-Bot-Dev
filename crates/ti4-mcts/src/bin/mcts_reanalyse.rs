//! Reanalyse (MuZero-style relabelling, docs/MCTS_REANALYSE.md): replay recorded games from their answer logs and search the recorded
//! decisions of chosen tree kinds again with another net / a deeper budget; write the new improved policy as the policy target.
//!
//! ```text
//! mcts_reanalyse --answers LOG.jsonl[,LOG2..] --shards DIR --out DIR --spec "mcts:net=W.t4w,sims=1024/256,...,kb=KINDS@F/f"
//!                [--kinds menu+activate|all] [--upgrade-only] [--repeats N] [--workers 3] [--limit N] [--seeds FILE] [--stats OUT.jsonl]
//!                [--tables TABLES.jsonl] [--bot-version N] [--no-support-trade] [--rule-leadership-multi] [--bot-set ..] [--leaders on|off]
//! ```
//!
//! * The game of each shard dir (`s<seed>-w<k>`, one game) is replayed from its answer log at the log's own `rules_version` (and card set),
//!   no agent or net, exactly as `replay_extract` does; nothing of the replay depends on the relabelling search (it works on `Mode::Search`
//!   forks and its own streams).
//! * At a recorded decision whose tree kind is in `--kinds` the seat `--spec` searches the real position as the harness would at that seat:
//!   the search seed is the spec's seed mixed with the game seed and the seat (`seats::build_seat`), the root determinised for the actor
//!   (`Hidden`), the tree-kind scope of the spec's net for the actor, the waste filter of the spec, the last own move (canonical move order)
//!   followed through the replay, always a FULL search (`full=1` is forced): the budget is the spec's `sims` full value or its `kb=` rule.
//!   `--upgrade-only`: only rows whose recorded budget (meta `sims`) is below the new one. `--repeats N`: N searches per row (the seed
//!   salted per repeat: another root determinisation and other Gumbel draws), the improved policies and root values averaged (a soft target;
//!   the single-search target is one noisy sample, docs/MCTS_REANALYSE.md).
//! * The new shard (same dir name under `--out`) is the original with `pi.npy.gz` replaced (hard links for every other file), plus
//!   `rv.npy.gz` (`[N, 4]` f32, the relabel search's root value in the record's relative seat order, the `z` order; the original row's
//!   value target where not relabelled) and `rl.npy.gz` (`[N]` i64, the relabel budget, 0 = row kept). Layout, features and every other
//!   target stay the original's, so a shard of rules 36 / 13 kinds stays one.
//! * `--stats`: one JSON line per relabelled row (seed, decision, kind, old and new budget, options, candidates, seconds, KL / argmax change).
//! * A row whose replayed candidates are not all inside the recorded option mask is still relabelled (counted as `cand_diff`); a row whose search
//!   fails keeps its old target (counted).
//! * Resumable: a shard whose out dir holds `rl.npy.gz` is skipped.
//! * `--tables`: the generator's table lines, for the per-table `lead_multi` places of the rule bot (as `mcts_tables`).
//! * `--rows FILE` (lines `seed decision`): search only these rows (all others keep their target, rl 0). `--salt N`: mixed into every repeat's
//!   seed (0 = the plain seeds of round 1), so a rerun gives fresh searches (docs/MCTS_REANALYSE3.md).

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::OnceLock;

/// `--rows`: the (seed, decision) rows to search; `--salt`: the repeat seed salt.
static ROWS: OnceLock<Option<HashSet<(u64, usize)>>> = OnceLock::new();
static SALT: OnceLock<u64> = OnceLock::new();
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

use serde_json::{Value, json};
use ti4_engine_search::answerlog::{self, AnswerLog};
use ti4_engine_search::{mcts_spec, start};
use ti4_mcts::agent::MctsAgent;
use ti4_mcts::canon::{MoveKey, after_pick, candidates, is_move};
use ti4_mcts::seats::{MctsSpec, NetCache, SeatSpec, bot_version_from_args};
use ti4_mcts_features::kind::{TreeKind, tree_kind_of};
use ti4_mcts_features::npy::{self, Dtype};
use ti4_mcts_features::shard::META;

#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;

const SEATS: usize = 4;

struct Logged {
    id: String,
    rules_version: u32,
    card_set: Option<String>,
    ix: Vec<u32>,
    ext: Vec<(u32, String)>,
}

fn load_logs(paths: &str) -> Result<HashMap<u64, Logged>, String> {
    let mut out = HashMap::new();
    for p in paths.split(',') {
        let text = std::fs::read_to_string(p).map_err(|e| format!("{p}: {e}"))?;
        for (n, l) in text.lines().enumerate().filter(|(_, l)| !l.trim().is_empty()) {
            let v: Value = serde_json::from_str(l).map_err(|e| format!("{p}:{}: {e}", n + 1))?;
            let seed = v["seed"].as_u64().ok_or_else(|| format!("{p}:{}: no seed", n + 1))?;
            let ix = AnswerLog::unpack(v["a"].as_str().unwrap_or_default())?;
            let ext = v["x"].as_array().map(|a| a.iter().filter_map(|e| Some((e[0].as_u64()? as u32, e[1].as_str()?.to_owned()))).collect()).unwrap_or_default();
            out.entry(seed).or_insert(Logged {
                id: v["id"].as_str().unwrap_or_default().to_owned(),
                rules_version: v["rules_version"].as_u64().unwrap_or(0) as u32,
                card_set: v["card_set"].as_str().map(str::to_owned),
                ix,
                ext,
            });
        }
    }
    Ok(out)
}

/// One relabelled row's numbers (the `--stats` line).
struct RowStat {
    decision: usize,
    kind: TreeKind,
    old_sims: i64,
    budget: usize,
    k: usize,
    cands: usize,
    cand_diff: bool,
    /// The new and the recorded candidates when they differ.
    diff: Option<(Vec<usize>, Vec<usize>)>,
    secs: f64,
    kl_new_old: f64,
    kl_old_new: f64,
    tv: f64,
    old_top: usize,
    new_top: usize,
    played: i64,
    undetermined: bool,
    /// `--repeats` 2+: the share of the other repeats whose argmax is the first repeat's.
    rep_agree: Option<f64>,
}

#[derive(Default)]
struct Totals {
    shards: usize,
    rows: usize,
    relabelled: usize,
    failed: usize,
    cand_diff: usize,
    search_secs: f64,
    errors: Vec<String>,
}

fn kl(p: &[f32], q: &[f32]) -> f64 {
    // KL(p || q) over the options where p > 0; q floored at 1e-4 (the f16 targets have zeros).
    p.iter().zip(q).filter(|(a, _)| **a > 0.0).map(|(a, b)| f64::from(*a) * (f64::from(*a) / f64::from(b.max(1e-4))).ln()).sum()
}

fn argmax(v: &[f32]) -> usize {
    v.iter().enumerate().fold((0, f32::MIN), |(bi, bv), (i, x)| if *x > bv { (i, *x) } else { (bi, bv) }).0
}

/// The normalised copy of a policy slice (the f16 targets sum to about 1).
fn norm(v: &[f32]) -> Vec<f32> {
    let s: f32 = v.iter().sum();
    if s > 0.0 { v.iter().map(|x| x / s).collect() } else { v.to_vec() }
}

#[allow(clippy::too_many_arguments)]
fn relabel_one(dir: &Path, out: &Path, log: &Logged, spec: &MctsSpec, kinds: u32, upgrade_only: bool, repeats: usize, lead_multi: u8, stats: &mut Vec<RowStat>, tot: &mut Totals) -> Result<(), String> {
    let (min, max) = (ti4_model::state::MIN_SUPPORTED_RULES_VERSION, ti4_model::state::RULES_VERSION);
    if !(min..=max).contains(&log.rules_version) {
        return Err(format!("rules version {} in the log, {min} to {max} in this engine: refused", log.rules_version));
    }
    let rd = |name: &str| npy::read_any(&dir.join(format!("{name}.npy.gz"))).map_err(|e| format!("{name}: {e}"));
    let meta_a = rd("meta")?;
    let n_rows = meta_a.shape[0];
    let meta = meta_a.i;
    let opt_off = rd("opt_off")?.i;
    let mut pi = rd("pi")?.f;
    let mask = rd("opt_mask")?.i;
    let z = rd("z")?.f;
    let has_pairs = dir.join("opt_pair.npy.gz").exists();
    let col = |name: &str| META.iter().position(|m| *m == name).expect("meta column");
    let (c_seed, c_dec, c_act, c_kind, c_sims, c_k, c_rel, c_played) = (col("seed"), col("decision"), col("actor"), col("tree_kind"), col("sims"), col("k"), col("rel0"), col("played"));
    let w = META.len();
    let seed = meta[c_seed] as u64;
    // The rows to search again, by decision.
    let mut want: BTreeMap<usize, usize> = BTreeMap::new();
    for r in 0..n_rows {
        let kind = meta[r * w + c_kind];
        if kind < 0 || kinds & (1 << kind) == 0 || has_pairs {
            continue;
        }
        if ROWS.get().and_then(Option::as_ref).is_some_and(|rows| !rows.contains(&(seed, meta[r * w + c_dec] as usize))) {
            continue;
        }
        let k = TreeKind::ALL[kind as usize];
        let budget = spec.cfg.budget_at(k, true, u32::try_from(meta[r * w + col("round")]).unwrap_or(1), false);
        if upgrade_only && meta[r * w + c_sims] >= budget as i64 {
            continue;
        }
        want.insert(meta[r * w + c_dec] as usize, r);
    }
    let mut rv = vec![0f32; n_rows * SEATS];
    rv.copy_from_slice(&z[..n_rows * SEATS]);
    let mut rl = vec![0i64; n_rows];
    if !want.is_empty() {
        let mut gspec = mcts_spec(seed);
        gspec.card_set.clone_from(&log.card_set);
        gspec.rules_version = Some(log.rules_version);
        let mut pos = start(&gspec)?;
        ti4_rule_bot::tuning::set_lead_multi_places(lead_multi);
        // One agent per seat, built as `seats::build_seat` builds a search seat (seed mixing, home gate and reach at the evaluator's build).
        let mut agents: Vec<Option<MctsAgent>> = (0..SEATS).map(|_| None).collect();
        let mut last_move: Option<(u8, MoveKey)> = None;
        let upto = want.keys().next_back().copied().unwrap_or(0);
        let mut bad: Option<String> = None;
        answerlog::replay(&mut pos, &log.ix, &log.ext, upto + 1, |p, n| {
            let Some(choice) = p.choice() else { return };
            let actor = choice.actor.0;
            if let Some(&row) = want.get(&n) {
                let m = &meta[row * w..(row + 1) * w];
                if m[c_act] != i64::from(actor) {
                    bad.get_or_insert(format!("decision {n}: actor {actor}, the shard has {}", m[c_act]));
                    return;
                }
                let agent = agents[usize::from(actor).min(SEATS - 1)].get_or_insert_with(|| {
                    let mut cfg = spec.cfg.clone();
                    cfg.seed = spec.cfg.seed ^ seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) ^ (u64::from(actor) << 56);
                    cfg.full_fraction = 1.0;
                    cfg.reuse = false;
                    ti4_mcts_features::encode::set_home_gate(spec.hgate);
                    ti4_mcts_features::encode::set_reach(spec.reach);
                    let ev = spec.eval.build();
                    ti4_mcts_features::encode::set_home_gate(false);
                    ti4_mcts_features::encode::set_reach(false);
                    MctsAgent::new(cfg, ev)
                });
                let _scope = ti4_mcts_features::kind::scope(agent.cfg.kinds, Some(actor));
                let lm = last_move.filter(|(s, _)| is_move(choice) && *s == actor);
                let cands = ti4_mcts::waste::candidates(p, choice, candidates(p, choice, lm), &agent.cfg.waste, actor, true);
                let (a, b) = (opt_off[row] as usize, opt_off[row + 1] as usize);
                let k = b - a;
                if choice.opts.len() != k || m[c_k] as usize != k {
                    bad.get_or_insert(format!("decision {n}: {} options, the shard has {k}", choice.opts.len()));
                    return;
                }
                let old = norm(&pi[a..b]);
                let old_cands: Vec<usize> = (0..k).filter(|j| mask[a + j] != 0).collect();
                // The recorded mask is the activation filter's options plus the searched candidates (the waste filter prunes inside it): a
                // replayed candidate outside the mask would be a different question.
                let cand_diff = cands.iter().any(|c| !old_cands.contains(c));
                if cands.len() < 2 {
                    tot.failed += 1;
                    return;
                }
                let und0 = agent.counts.undetermined;
                let t = Instant::now();
                // `--repeats N`: N searches of the row (seed salted per repeat: another determinisation, other Gumbel draws), their improved
                // policies and root values averaged (repeat 0 is the plain search).
                let base_seed = agent.cfg.seed;
                let mut acc = vec![0f32; k];
                let mut vacc = [0f32; SEATS];
                let mut tops = Vec::new();
                let mut got: Result<ti4_mcts::search::SearchResult, String> = Err("no search".into());
                for rep in 0..repeats {
                    agent.cfg.seed = base_seed ^ (rep as u64 + SALT.get().copied().unwrap_or(0)).wrapping_mul(0xd1b5_4a32_d192_ed03);
                    got = agent.search(p, choice, cands.clone(), lm);
                    agent.clear_tree();
                    let Ok(r) = &got else { break };
                    let mut one = vec![0f32; k];
                    for (c, q) in r.cands.iter().zip(&r.policy) {
                        if let Some(s) = one.get_mut(*c) {
                            *s = *q;
                        }
                    }
                    let one = norm(&one);
                    tops.push(argmax(&one));
                    for (x, y) in acc.iter_mut().zip(&one) {
                        *x += y;
                    }
                    let sum: f32 = r.root_value.iter().sum();
                    for (i, v) in vacc.iter_mut().enumerate() {
                        *v += if sum > 0.0 { r.root_value[i] / sum } else { 0.25 };
                    }
                }
                agent.cfg.seed = base_seed;
                match got {
                    Ok(r) => {
                        let secs = t.elapsed().as_secs_f64();
                        let new = acc;
                        let new = norm(&new);
                        // The candidates of the new search outside the recorded mask would be masked in training: their mass goes to the masked rest.
                        let kept: f32 = new.iter().enumerate().filter(|(j, _)| mask[a + j] != 0).map(|(_, x)| x).sum();
                        let new: Vec<f32> = if kept > 0.0 { new.iter().enumerate().map(|(j, x)| if mask[a + j] != 0 { x / kept } else { 0.0 }).collect() } else { new };
                        stats.push(RowStat {
                            decision: n,
                            kind: r.kind,
                            old_sims: m[c_sims],
                            budget: r.budget,
                            k,
                            cands: r.cands.len(),
                            cand_diff,
                            diff: cand_diff.then(|| (cands.clone(), old_cands.clone())),
                            secs,
                            kl_new_old: kl(&new, &old),
                            kl_old_new: kl(&old, &new),
                            tv: 0.5 * new.iter().zip(&old).map(|(x, y)| f64::from((x - y).abs())).sum::<f64>(),
                            old_top: argmax(&old),
                            new_top: argmax(&new),
                            played: m[c_played],
                            undetermined: agent.counts.undetermined > und0,
                            rep_agree: (tops.len() > 1).then(|| tops.iter().skip(1).filter(|t| **t == tops[0]).count() as f64 / (tops.len() - 1) as f64),
                        });
                        pi[a..b].copy_from_slice(&new);
                        for i in 0..SEATS {
                            let s = usize::from(m[c_rel + i] as u8).min(SEATS - 1);
                            rv[row * SEATS + i] = vacc[s] / repeats as f32;
                        }
                        rl[row] = r.budget as i64;
                        tot.relabelled += 1;
                        tot.cand_diff += usize::from(cand_diff);
                        tot.search_secs += secs;
                    }
                    Err(e) => {
                        tot.failed += 1;
                        if tot.errors.len() < 20 {
                            tot.errors.push(format!("{} decision {n}: {e}", log.id));
                        }
                    }
                }
            }
            // The last own move (the canonical move order), followed as `MctsAgent::decide` / `observe` keep it: set by a tree decision of
            // the seat, cleared by another seat's tree decision.
            let _scope = ti4_mcts_features::kind::scope(spec.cfg.kinds, Some(actor));
            if tree_kind_of(choice).is_some() {
                let opt = log.ix.get(n).and_then(|i| choice.opts.as_slice().get(*i as usize));
                let x = log.ext.iter().any(|(p, _)| *p as usize == n);
                if last_move.is_some_and(|(s, _)| s != actor) {
                    last_move = None;
                }
                if ti4_engine_search::advance::default_tree(p, choice) {
                    last_move = if x { None } else { after_pick(choice, opt) };
                }
            }
        })?;
        if let Some(b) = bad {
            return Err(b);
        }
    }
    // The new shard: hard links of the original files, a new `pi`, `rv` and `rl`.
    std::fs::create_dir_all(out).map_err(|e| format!("{}: {e}", out.display()))?;
    for e in std::fs::read_dir(dir).map_err(|e| e.to_string())?.flatten() {
        let name = e.file_name();
        if name == "pi.npy.gz" || name == "rv.npy.gz" || name == "rl.npy.gz" {
            continue;
        }
        let dst = out.join(&name);
        let _ = std::fs::remove_file(&dst);
        if std::fs::hard_link(e.path(), &dst).is_err() {
            std::fs::copy(e.path(), &dst).map_err(|e| format!("{}: {e}", dst.display()))?;
        }
    }
    let k = pi.len();
    npy::write_gz(&out.join("pi.npy.gz"), Dtype::F16, &[k], &npy::f16_bytes(&pi)).map_err(|e| e.to_string())?;
    npy::write_gz(&out.join("rv.npy.gz"), Dtype::F32, &[n_rows, SEATS], &npy::f32_bytes(&rv)).map_err(|e| e.to_string())?;
    npy::write_gz(&out.join("rl.npy.gz"), Dtype::I64, &[n_rows], &npy::i64_bytes(&rl)).map_err(|e| e.to_string())?;
    tot.rows += n_rows;
    tot.shards += 1;
    Ok(())
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let get = |flag: &str| args.iter().position(|a| a == flag).and_then(|i| args.get(i + 1)).cloned();
    let fail = |e: String| -> ! {
        eprintln!("{e}");
        std::process::exit(2)
    };
    let bot_version = bot_version_from_args(&args).unwrap_or_else(|e| fail(e));
    ti4_mcts::seats::set_no_support_trade(args.iter().any(|a| a == "--no-support-trade"));
    ti4_mcts::seats::set_rule_leadership_multi(args.iter().any(|a| a == "--rule-leadership-multi"));
    let tuned = args.iter().any(|a| a == "--bot-version");
    let logs = load_logs(&get("--answers").unwrap_or_else(|| fail("--answers LOG.jsonl".into()))).unwrap_or_else(|e| fail(e));
    let shards = PathBuf::from(get("--shards").unwrap_or_else(|| fail("--shards DIR".into())));
    let out = PathBuf::from(get("--out").unwrap_or_else(|| fail("--out DIR".into())));
    let mut nets = NetCache::default();
    let spec_text = get("--spec").unwrap_or_else(|| fail("--spec mcts:net=..,sims=..".into()));
    let spec = match SeatSpec::parse(&spec_text, &mut nets).unwrap_or_else(|e| fail(e)) {
        SeatSpec::Mcts(m) => *m,
        _ => fail("--spec must be an mcts: seat".into()),
    };
    let kinds_text = get("--kinds").unwrap_or_else(|| "menu+activate".into());
    let mut kinds = 0u32;
    for name in kinds_text.split('+').filter(|n| !n.is_empty()) {
        if name == "all" {
            kinds |= (1u32 << TreeKind::ALL.len()) - 1;
            continue;
        }
        let k = TreeKind::ALL.iter().find(|k| k.name() == name).unwrap_or_else(|| fail(format!("unknown tree kind {name}")));
        kinds |= 1 << k.index();
    }
    let upgrade_only = args.iter().any(|a| a == "--upgrade-only");
    let _ = SALT.set(get("--salt").and_then(|v| v.parse().ok()).unwrap_or(0));
    let _ = ROWS.set(get("--rows").map(|p| {
        let text = std::fs::read_to_string(&p).unwrap_or_else(|e| fail(format!("{p}: {e}")));
        text.lines()
            .filter_map(|l| {
                let mut it = l.split_whitespace();
                Some((it.next()?.parse().ok()?, it.next()?.parse().ok()?))
            })
            .collect()
    }));
    let repeats: usize = get("--repeats").and_then(|v| v.parse().ok()).unwrap_or(1).max(1);
    let workers: usize = get("--workers").and_then(|v| v.parse().ok()).unwrap_or(3).max(1);
    let limit: usize = get("--limit").and_then(|v| v.parse().ok()).unwrap_or(usize::MAX);
    let seeds: Option<std::collections::HashSet<u64>> = get("--seeds").map(|p| std::fs::read_to_string(&p).unwrap_or_else(|e| fail(format!("{p}: {e}"))).split_whitespace().filter_map(|s| s.parse().ok()).collect());
    let lead_multi: HashMap<u64, u8> = get("--tables")
        .map(|p| {
            std::fs::read_to_string(&p)
                .unwrap_or_else(|e| fail(format!("{p}: {e}")))
                .lines()
                .filter_map(|l| serde_json::from_str::<Value>(l).ok())
                .filter_map(|v| Some((v["seed"].as_u64()?, v.get("lead_multi").and_then(Value::as_array).map_or(0, |a| a.iter().filter_map(Value::as_u64).fold(0u8, |m, p| m | 1u8.checked_shl(p as u32).unwrap_or(0))))))
                .collect()
        })
        .unwrap_or_default();
    let stats_sink = get("--stats").map(|p| Mutex::new(std::fs::OpenOptions::new().create(true).append(true).open(&p).unwrap_or_else(|e| fail(format!("{p}: {e}")))));
    let mut dirs: Vec<(PathBuf, u64)> = std::fs::read_dir(&shards)
        .unwrap_or_else(|e| fail(format!("{}: {e}", shards.display())))
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.join("meta.npy.gz").exists())
        .filter_map(|p| {
            let s = npy::read_any(&p.join("meta.npy.gz")).ok().and_then(|m| m.i.get(1).copied())? as u64;
            Some((p, s))
        })
        .filter(|(_, s)| logs.contains_key(s) && seeds.as_ref().is_none_or(|set| set.contains(s)))
        .collect();
    dirs.sort();
    dirs.truncate(limit);
    std::fs::create_dir_all(&out).unwrap_or_else(|e| fail(format!("{}: {e}", out.display())));
    eprintln!("mcts_reanalyse: {} shards, kinds {kinds_text}, repeats {repeats}, workers {workers}, rule bot version {bot_version}, spec {spec_text}", dirs.len());
    let next = AtomicUsize::new(0);
    let total = Mutex::new(Totals::default());
    let started = Instant::now();
    std::thread::scope(|s| {
        for _ in 0..workers {
            let (dirs, next, total, logs, spec, out, stats_sink, lead_multi) = (&dirs, &next, &total, &logs, &spec, &out, &stats_sink, &lead_multi);
            std::thread::Builder::new()
                .stack_size(64 << 20)
                .spawn_scoped(s, move || {
                    // The rule bot's tuning is per thread (`seats::install_tuning`, as `play_table` installs it before every game).
                    if tuned {
                        ti4_mcts::seats::install_tuning();
                    }
                    loop {
                        let i = next.fetch_add(1, Ordering::Relaxed);
                        let Some((d, seed)) = dirs.get(i) else { break };
                        let name = d.file_name().unwrap_or_default();
                        let dst = out.join(name);
                        if dst.join("rl.npy.gz").exists() {
                            continue;
                        }
                        let log = &logs[seed];
                        let mut st = Vec::new();
                        let mut t = Totals::default();
                        let t0 = Instant::now();
                        let res = relabel_one(d, &dst, log, spec, kinds, upgrade_only, repeats, lead_multi.get(seed).copied().unwrap_or(0), &mut st, &mut t);
                        if let Some(sink) = stats_sink {
                            let mut f = sink.lock().expect("stats lock");
                            for r in &st {
                                let line = json!({"seed": seed, "d": r.decision, "kind": r.kind.name(), "old": r.old_sims, "new": r.budget, "k": r.k, "c": r.cands, "cd": r.cand_diff,
                                    "s": (r.secs * 1000.0).round() / 1000.0, "kl": (r.kl_new_old * 1e4).round() / 1e4, "klr": (r.kl_old_new * 1e4).round() / 1e4, "tv": (r.tv * 1e4).round() / 1e4,
                                    "ot": r.old_top, "nt": r.new_top, "pl": r.played, "und": r.undetermined, "diff": r.diff, "ra": r.rep_agree});
                                let _ = writeln!(f, "{line}");
                            }
                        }
                        let mut g = total.lock().expect("totals lock");
                        match res {
                            Ok(()) => {
                                g.shards += t.shards;
                                g.rows += t.rows;
                                g.relabelled += t.relabelled;
                                g.failed += t.failed;
                                g.cand_diff += t.cand_diff;
                                g.search_secs += t.search_secs;
                                g.errors.extend(t.errors);
                                eprintln!("{} {}: {} rows relabelled in {:.1} s ({} done, {:.0} s)", name.to_string_lossy(), log.id, t.relabelled, t0.elapsed().as_secs_f64(), g.shards, started.elapsed().as_secs_f64());
                            }
                            Err(e) => g.errors.push(format!("{} ({}): {e}", name.to_string_lossy(), log.id)),
                        }
                    }
                })
                .expect("worker");
        }
    });
    let g = total.into_inner().expect("totals");
    for e in g.errors.iter().take(20) {
        eprintln!("ERROR {e}");
    }
    println!(
        "shards {} rows {} relabelled {} failed {} cand_diff {} errors {} | search {:.1} s ({:.3} s per relabelled row), wall {:.1} s",
        g.shards,
        g.rows,
        g.relabelled,
        g.failed,
        g.cand_diff,
        g.errors.len(),
        g.search_secs,
        g.search_secs / (g.relabelled.max(1) as f64),
        started.elapsed().as_secs_f64()
    );
}
