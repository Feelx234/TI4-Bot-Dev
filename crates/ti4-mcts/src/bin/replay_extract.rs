//! Re-create logged games with engine-only moves and re-encode their recorded decisions (docs/MCTS_REPLAYLOG.md).
//!
//! ```text
//! replay_extract --answers LOG.jsonl[,LOG2.jsonl..] --shards DIR --out DIR --features 3|4|5 [--hgate keep|off|on] [--no-end-check] [--check]
//! ```
//!
//! `LOG.jsonl` is what `mcts_tables --answer-log` wrote. `DIR` holds shard directories (`s<seed>-w<k>`, one game each, as the generator
//! records them). For every shard the game of its `seed` is replayed from the answer list with no agent, net or search, and the features of the
//! decisions in the shard's `meta` (column `decision`) are encoded again in the chosen version. Everything that is not a feature (policy
//! `pi`, value targets `z`/`vp`/`zo`, `meta`, the option mask, `tl`) is carried over from the original shard unchanged: the new shard is the
//! same records with other feature columns.
//!
//! * the record's `rules_version` must be one the engine plays (`MIN_SUPPORTED_RULES_VERSION..=RULES_VERSION`), else the game is refused; the
//!   game is replayed at the record's version (a log of 36 replays with the old Sabotage order, docs/MCTS_SABOTAGE.md);
//! * the whole game is replayed and the digest of its end compared with the logged one (`--no-end-check` skips it);
//! * `--check`: compare each new shard with the original after writing: a file of the same width must be byte-identical (decompressed), a
//!   wider block (v3 -> v5) must start with the original columns of every row. Prints the drift per file.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::time::Instant;

use serde_json::Value;
use ti4_engine_search::answerlog::{self, AnswerLog};
use ti4_engine_search::{mcts_spec, start};
use ti4_mcts_features::encode::{self, Encoded, Encoder, Layout, MAX_OBJ, MAX_SYS, SEATS};
use ti4_mcts_features::npy;
use ti4_mcts_features::shard::{META, Meta, Record, ShardWriter, TL_WIDTH};

struct Logged {
    id: String,
    rules_version: u32,
    card_set: Option<String>,
    hgate: Vec<u8>,
    ix: Vec<u32>,
    ext: Vec<(u32, String)>,
    end: String,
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
                hgate: v["hgate"].as_array().map(|a| a.iter().map(|x| x.as_u64().unwrap_or(0) as u8).collect()).unwrap_or_default(),
                ix,
                ext,
                end: v["end"].as_str().unwrap_or_default().to_owned(),
            });
        }
    }
    Ok(out)
}

/// The original shard's arrays that the new shard keeps.
struct Orig {
    n: usize,
    meta: Vec<i64>,
    opt_off: Vec<i64>,
    pi: Vec<f32>,
    mask: Vec<i64>,
    z: Vec<f32>,
    vp: Vec<f32>,
    zo: Option<Vec<f32>>,
    tl: Option<Vec<f32>>,
    /// The pair list of fused records (docs/MCTS_NEWKINDS.md), `[K, 2]`.
    opt_pair: Option<Vec<i64>>,
}

fn load_orig(dir: &Path) -> Result<Orig, String> {
    let rd = |name: &str| npy::read_any(&dir.join(format!("{name}.npy.gz"))).map_err(|e| e.to_string());
    let meta = rd("meta")?;
    let n = meta.shape[0];
    Ok(Orig {
        n,
        meta: meta.i,
        opt_off: rd("opt_off")?.i,
        pi: rd("pi")?.f,
        mask: rd("opt_mask")?.i,
        z: rd("z")?.f,
        vp: rd("vp")?.f,
        zo: rd("zo").ok().map(|a| a.f),
        tl: rd("tl").ok().map(|a| a.f),
        opt_pair: rd("opt_pair").ok().map(|a| a.i),
    })
}

struct Stats {
    shards: usize,
    rows: usize,
    missing: usize,
    errors: Vec<String>,
    replay_secs: f64,
    encode_secs: f64,
}

fn extract_one(dir: &Path, out: &Path, log: &Logged, version: u32, hgate_mode: &str, end_check: bool, st: &mut Stats) -> Result<(), String> {
    // A log of a version the engine still plays (`MIN_SUPPORTED_RULES_VERSION..=RULES_VERSION`; rules version 37 keeps 36, docs/MCTS_SABOTAGE.md)
    // is replayed AT its own version: the game is set up with it, so every gated rule plays as it did when the log was written.
    let (min, max) = (ti4_model::state::MIN_SUPPORTED_RULES_VERSION, ti4_model::state::RULES_VERSION);
    if !(min..=max).contains(&log.rules_version) {
        return Err(format!("rules version {} in the log, {min} to {max} in this engine: refused (re-generate or use the engine of that version)", log.rules_version));
    }
    let o = load_orig(dir)?;
    let col = |name: &str| META.iter().position(|m| *m == name).expect("meta column");
    let (c_seed, c_dec, c_act, c_k, c_rel) = (col("seed"), col("decision"), col("actor"), col("k"), col("rel0"));
    let w = META.len();
    let seed = o.meta[c_seed] as u64;
    let mut want: BTreeMap<usize, usize> = BTreeMap::new();
    for r in 0..o.n {
        want.insert(o.meta[r * w + c_dec] as usize, r);
    }
    let mut spec = mcts_spec(seed);
    spec.card_set.clone_from(&log.card_set);
    spec.rules_version = Some(log.rules_version);
    let t0 = Instant::now();
    let mut pos = start(&spec)?;
    let mut encs: HashMap<usize, Encoded> = HashMap::new();
    let mut encoders: Vec<Option<Encoder>> = (0..8).map(|_| None).collect();
    let mut names = None;
    // The tree kinds of the original shard's layout (docs/MCTS_NEWKINDS.md): kept, so a re-encoded record has the original's kind columns.
    let kinds = schema_kinds(dir);
    let mut enc_secs = 0.0;
    let mut bad: Option<String> = None;
    let upto = if end_check { usize::MAX } else { want.keys().next_back().copied().unwrap_or(0) };
    let n = answerlog::replay(&mut pos, &log.ix, &log.ext, upto, |p, n| {
        let Some(&row) = want.get(&n) else { return };
        let (Some(seen), Some(choice)) = (p.seen(), p.choice()) else {
            bad.get_or_insert(format!("decision {n}: the replayed game asks nothing"));
            return;
        };
        let t = Instant::now();
        let actor = usize::from(choice.actor.0);
        let gate = match hgate_mode {
            "off" => false,
            "on" => true,
            _ => log.hgate.get(actor).is_some_and(|g| *g != 0),
        };
        let encoder = encoders[actor.min(7)].get_or_insert_with(|| Encoder::with_version(version).with_home_gate(gate).with_kinds(kinds));
        // A fused record: its pairs at the replayed position; a fused layout's other records: the look-ahead columns (docs/MCTS_NEWKINDS.md).
        let (a, b) = (o.opt_off[row] as usize, o.opt_off[row + 1] as usize);
        let pairs: Option<Vec<(usize, Option<usize>)>> = o.opt_pair.as_ref().map(|op| (a..b).map(|j| (op[2 * j] as usize, usize::try_from(op[2 * j + 1]).ok())).collect());
        let mut enc = Encoded::default();
        match pairs.filter(|p| p.iter().any(|x| x.1.is_some())) {
            Some(prs) => {
                let ok = ti4_mcts::fuse::from_pairs(p, choice, &prs).is_some_and(|f| ti4_mcts::fuse::encode_fused(encoder, p, choice, &f, &mut enc).is_ok());
                if !ok {
                    bad.get_or_insert(format!("decision {n}: the fused pairs do not replay"));
                    return;
                }
            }
            None => {
                let look = if kinds > ti4_mcts_features::kind::KINDS_18 { ti4_mcts::fuse::lookahead(p, choice) } else { None };
                encoder.encode_into_look(&seen, choice, &mut enc, look.as_deref());
            }
        }
        if names.is_none() {
            names = Some(encode::column_names_vk(&seen, choice, version, kinds));
        }
        let k = o.meta[row * w + c_k] as usize;
        if enc.k() != k || o.meta[row * w + c_act] != actor as i64 {
            bad.get_or_insert(format!("decision {n}: {} options / actor {actor}, the shard has {k} / {}", enc.k(), o.meta[row * w + c_act]));
            return;
        }
        encs.insert(n, enc);
        enc_secs += t.elapsed().as_secs_f64();
    })?;
    st.replay_secs += t0.elapsed().as_secs_f64() - enc_secs;
    st.encode_secs += enc_secs;
    if let Some(b) = bad {
        return Err(b);
    }
    if end_check && !log.end.is_empty() {
        let got = answerlog::fingerprint(&pos);
        if got != log.end {
            return Err(format!("the replayed game ends in another state ({got}) than the logged one ({}): the engine changed", log.end));
        }
        if n != log.ix.len() {
            return Err(format!("replayed {n} answers of {}", log.ix.len()));
        }
    }
    let mut wr = ShardWriter::new();
    wr.names = names;
    for r in 0..o.n {
        let m = &o.meta[r * w..(r + 1) * w];
        let mut enc = encs.remove(&(m[c_dec] as usize)).ok_or_else(|| format!("decision {} was not reached", m[c_dec]))?;
        let (a, b) = (o.opt_off[r] as usize, o.opt_off[r + 1] as usize);
        // The option mask and the policy are the original's (the mask may carry candidates the filter dropped: `Recorder::note`).
        // A token split's mask is its capped candidate set (docs/MCTS_TOKENSPLIT.md), not the filter's.
        let capped = m[6] == ti4_mcts_features::kind::TreeKind::TokenSplit.index() as i64;
        for (j, flag) in enc.mask.iter().enumerate() {
            if *flag && o.mask[a + j] == 0 && !capped {
                return Err(format!("decision {}: option {j} passes the filter now, the shard has it masked", m[c_dec]));
            }
        }
        enc.mask = o.mask[a..b].iter().map(|v| *v != 0).collect();
        let rel = [m[c_rel] as u8, m[c_rel + 1] as u8, m[c_rel + 2] as u8, m[c_rel + 3] as u8];
        let meta = Meta {
            game: m[0] as u64,
            seed: m[1] as u64,
            round: m[2] as u32,
            actor: m[3] as u8,
            faction: m[4] as i16,
            ask_kind: m[5] as i16,
            tree_kind: m[6] as i8,
            smart: m[7] != 0,
            picked: m[8] as u16,
            decision: m[9] as u32,
            net: m[11] as u32,
            sims: m[12] as u32,
            rel,
            played: m[17] as u16,
            noise: m[18] != 0,
        };
        let (mut z, mut vp, mut zo) = ([0f32; SEATS], [0f32; SEATS], [0f32; SEATS]);
        for i in 0..SEATS {
            let s = usize::from(rel[i]).min(SEATS - 1);
            z[s] = o.z[r * SEATS + i];
            vp[s] = o.vp[r * SEATS + i] * 10.0;
            if let Some(v) = &o.zo {
                zo[s] = v[r * SEATS + i];
            }
        }
        wr.push_finished(Record { enc, pi: o.pi[a..b].to_vec(), meta }, &z, &vp, o.zo.as_ref().map(|_| &zo[..]));
        if let Some(tl) = &o.tl {
            let mut row = [0f32; TL_WIDTH];
            row.copy_from_slice(&tl[r * TL_WIDTH..(r + 1) * TL_WIDTH]);
            wr.push_tl(row);
        }
    }
    wr.write(out).map_err(|e| format!("{}: {e}", out.display()))?;
    st.rows += o.n;
    st.shards += 1;
    Ok(())
}

/// Compare a new shard with the original: per file, identical bytes, or (a wider feature block) the original columns as a prefix of every row.
fn compare(orig: &Path, new: &Path, drift: &mut BTreeMap<String, usize>, same: &mut usize) {
    let (lo, ln) = (Layout::with_kinds(schema_version(orig), schema_kinds(orig)), Layout::with_kinds(schema_version(new), schema_kinds(new)));
    let (Some(lo), Some(ln)) = (lo, ln) else { return };
    let mut files: Vec<String> = std::fs::read_dir(orig).into_iter().flatten().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| n.ends_with(".npy.gz")).collect();
    files.sort();
    for f in files {
        let (Ok(a), Ok(b)) = (npy::raw_bytes(&orig.join(&f)), npy::raw_bytes(&new.join(&f))) else {
            *drift.entry(format!("{f} (missing)")).or_default() += 1;
            continue;
        };
        let stem = f.trim_end_matches(".npy.gz");
        // (rows per record block, inner width old, new) of the blocks whose width changes with the version.
        let wide = match stem {
            "sys" => Some((MAX_SYS, lo.fs, ln.fs)),
            "seat" => Some((SEATS, lo.fp, ln.fp)),
            "obj" => Some((MAX_OBJ, lo.fo, ln.fo)),
            "glob" => Some((1, lo.fg, ln.fg)),
            _ => None,
        };
        let ok = match wide {
            Some((_, wo, wn)) if wo != wn => prefix_equal(&a, &b, wo, wn),
            _ => a == b,
        };
        if ok {
            *same += 1;
        } else {
            *drift.entry(f).or_default() += 1;
        }
    }
}

/// The `kinds` of a shard's schema (absent: the 13 old kinds).
fn schema_kinds(dir: &Path) -> usize {
    std::fs::read_to_string(dir.join("schema.json")).ok().and_then(|t| serde_json::from_str::<Value>(&t).ok()).and_then(|v| v["kinds"].as_u64()).map_or(ti4_mcts_features::kind::BASE_KINDS, |k| k as usize)
}

fn schema_version(dir: &Path) -> u32 {
    std::fs::read_to_string(dir.join("schema.json")).ok().and_then(|t| serde_json::from_str::<Value>(&t).ok()).and_then(|v| v["feature_version"].as_u64()).unwrap_or(0) as u32
}

/// Every inner row of `b` (width `wn` f16) starts with the matching row of `a` (width `wo`); the headers are skipped by the first 128 bytes.
fn prefix_equal(a: &[u8], b: &[u8], wo: usize, wn: usize) -> bool {
    let (ha, hb) = (header_len(a), header_len(b));
    let (pa, pb) = (&a[ha..], &b[hb..]);
    let rows = pa.len() / (wo * 2);
    pb.len() / (wn * 2) == rows && (0..rows).all(|r| pa[r * wo * 2..(r + 1) * wo * 2] == pb[r * wn * 2..r * wn * 2 + wo * 2])
}

fn header_len(raw: &[u8]) -> usize {
    10 + usize::from(u16::from_le_bytes([raw[8], raw[9]]))
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let get = |flag: &str| args.iter().position(|a| a == flag).and_then(|i| args.get(i + 1)).cloned();
    let fail = |e: String| -> ! {
        eprintln!("{e}");
        std::process::exit(2)
    };
    let logs = load_logs(&get("--answers").unwrap_or_else(|| fail("--answers LOG.jsonl".into()))).unwrap_or_else(|e| fail(e));
    let shards = PathBuf::from(get("--shards").unwrap_or_else(|| fail("--shards DIR".into())));
    let out = PathBuf::from(get("--out").unwrap_or_else(|| fail("--out DIR".into())));
    let version: u32 = get("--features").and_then(|v| v.parse().ok()).unwrap_or_else(|| fail("--features 3|4|5".into()));
    if Layout::of(version).is_none() {
        fail(format!("feature version {version} unknown"));
    }
    let hgate = get("--hgate").unwrap_or_else(|| "keep".into());
    let end_check = !args.iter().any(|a| a == "--no-end-check");
    let check = args.iter().any(|a| a == "--check");
    let mut dirs: Vec<PathBuf> = std::fs::read_dir(&shards).unwrap_or_else(|e| fail(format!("{}: {e}", shards.display()))).flatten().map(|e| e.path()).filter(|p| p.join("meta.npy.gz").exists()).collect();
    dirs.sort();
    let started = Instant::now();
    let h = std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            let mut st = Stats { shards: 0, rows: 0, missing: 0, errors: Vec::new(), replay_secs: 0.0, encode_secs: 0.0 };
            let (mut drift, mut same) = (BTreeMap::new(), 0usize);
            for d in &dirs {
                let name = d.file_name().unwrap_or_default();
                let seed = npy::read_any(&d.join("meta.npy.gz")).ok().and_then(|m| m.i.get(1).copied()).map(|s| s as u64);
                let Some(log) = seed.and_then(|s| logs.get(&s)) else {
                    st.missing += 1;
                    continue;
                };
                let dst = out.join(name);
                match extract_one(d, &dst, log, version, &hgate, end_check, &mut st) {
                    Ok(()) => {
                        if check {
                            compare(d, &dst, &mut drift, &mut same);
                        }
                    }
                    Err(e) => st.errors.push(format!("{} ({}): {e}", name.to_string_lossy(), log.id)),
                }
            }
            (st, drift, same)
        })
        .expect("thread");
    let (st, drift, same) = h.join().expect("worker");
    let total = started.elapsed().as_secs_f64();
    for e in st.errors.iter().take(10) {
        eprintln!("ERROR {e}");
    }
    println!(
        "shards {} rows {} no-log {} errors {} | replay {:.3} s + encode v{version} {:.3} s, total {:.3} s ({:.1} ms per game)",
        st.shards,
        st.rows,
        st.missing,
        st.errors.len(),
        st.replay_secs,
        st.encode_secs,
        total,
        1000.0 * total / (st.shards.max(1) as f64)
    );
    if check {
        println!("check: {same} files equal; drift: {}", if drift.is_empty() { "none".to_owned() } else { format!("{drift:?}") });
    }
    if !st.errors.is_empty() {
        std::process::exit(1);
    }
}
