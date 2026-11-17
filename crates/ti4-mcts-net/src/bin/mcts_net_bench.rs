//! Micro-benchmark of the forward pass (lane L4; speed lane B; docs/MCTS_SPEED_FMA.md).
//!
//! ```text
//! mcts_net_bench --weights W.t4w --inputs DIR [--reps 20] [--value] [--max N] [--dump F] [--ref F] [--metrics]
//! ```
//!
//! `DIR`: one shard (plain or `.npy.gz`) or a directory of shards (records taken evenly strided, at most `--max`). Prints the CPU
//! time (`/proc/self/schedstat`) per record, the kernel that runs (`ti4_mcts_net::kernel`) and the width `d`. `--dump F` writes the raw
//! outputs (win, vp, logits of the first pass over every record) as f32; `--ref F` compares with such a file (max abs diff, differing
//! bits, changed top-1). `--metrics` (with `--ref`) adds the quality numbers of docs/MCTS_SPEED_FMA.md: policy cross-entropy against the
//! recorded targets (`pi`) for this run and the reference, KL(ref || this), the share of kept-option probabilities whose f16 value
//! differs, top-1 agreement and the actor's win-probability difference. The kernel follows `TI4_NET_FMA` / `TI4_NET_SIMD`; with
//! the cargo feature `f16-experiment`, `TI4_NET_F16` selects the f16 variant.

use std::path::{Path, PathBuf};

use ti4_mcts_features::encode::Encoded;
use ti4_mcts_features::npy;
use ti4_mcts_net::{plain_shard, softmax, Net, Out, Scratch};

/// CPU time of this process (all its threads) in seconds: the first field of `/proc/self/schedstat` is the run time in ns.
fn cpu_seconds() -> f64 {
    std::fs::read_to_string("/proc/self/schedstat").ok().and_then(|t| t.split_whitespace().next().and_then(|v| v.parse::<f64>().ok())).unwrap_or(0.0) * 1e-9
}

/// The records of one shard with their policy targets (`pi`, one per option; empty when the shard has none).
fn shard(dir: &Path) -> Result<Vec<(Encoded, Vec<f32>)>, String> {
    let recs = plain_shard::read(dir)?;
    let pi_file = if dir.join("pi.npy").exists() { dir.join("pi.npy") } else { dir.join("pi.npy.gz") };
    let off_file = if dir.join("opt_off.npy").exists() { dir.join("opt_off.npy") } else { dir.join("opt_off.npy.gz") };
    let pis: Vec<Vec<f32>> = match (npy::read_any(&pi_file), npy::read_any(&off_file)) {
        (Ok(pi), Ok(off)) => (0..recs.len()).map(|r| pi.f[off.i[r] as usize..off.i[r + 1] as usize].to_vec()).collect(),
        _ => vec![Vec::new(); recs.len()],
    };
    Ok(recs.into_iter().zip(pis).collect())
}

fn load(dir: &Path, max: usize) -> Result<Vec<(Encoded, Vec<f32>)>, String> {
    if dir.join("sys.npy").exists() || dir.join("sys.npy.gz").exists() {
        return shard(dir);
    }
    let mut subs: Vec<PathBuf> = std::fs::read_dir(dir).map_err(|e| e.to_string())?.filter_map(|e| e.ok().map(|e| e.path())).filter(|p| p.is_dir()).collect();
    subs.sort();
    let mut all = Vec::new();
    for s in subs {
        all.extend(shard(&s)?);
        if all.len() >= max * 4 {
            break;
        }
    }
    let step = (all.len() / max.max(1)).max(1);
    Ok(all.into_iter().step_by(step).take(max).collect())
}

/// The softmax of the kept options' logits (`None` where dropped).
fn kept_probs(logits: &[f32], mask: &[bool]) -> Vec<Option<f64>> {
    let kept: Vec<f32> = logits.iter().zip(mask).filter(|(_, m)| **m).map(|(l, _)| *l).collect();
    let p = softmax(&kept);
    let mut it = p.into_iter();
    mask.iter().map(|m| if *m { it.next().map(f64::from) } else { None }).collect()
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let get = |flag: &str| args.iter().position(|a| a == flag).and_then(|i| args.get(i + 1)).cloned();
    let (Some(w), Some(inputs)) = (get("--weights"), get("--inputs")) else {
        eprintln!("usage: mcts_net_bench --weights W.t4w --inputs DIR [--reps N] [--value] [--max N] [--dump F] [--ref F] [--metrics]");
        std::process::exit(2);
    };
    let reps: usize = get("--reps").and_then(|v| v.parse().ok()).unwrap_or(20);
    let max: usize = get("--max").and_then(|v| v.parse().ok()).unwrap_or(usize::MAX / 8);
    let value_only = args.iter().any(|a| a == "--value");
    let net = Net::load(&PathBuf::from(w)).unwrap_or_else(|e| {
        eprintln!("{e}");
        std::process::exit(1)
    });
    let data = load(&PathBuf::from(inputs), max).unwrap_or_else(|e| {
        eprintln!("{e}");
        std::process::exit(1)
    });
    let recs: Vec<&Encoded> = data.iter().map(|(e, _)| e).collect();
    let pass = |e: &Encoded, s: &mut Scratch| -> Out {
        if value_only {
            net.forward_value(e, s)
        } else {
            net.forward(e, s)
        }
    };
    let mut s = Scratch::default();
    let mut sink = 0.0f32;
    let mut flat: Vec<f32> = Vec::new();
    for e in &recs {
        let o = pass(e, &mut s);
        sink += o.win[0];
        flat.extend(o.win.iter().chain(o.vp.iter()).chain(o.logits.iter()));
    }
    if let Some(f) = get("--dump") {
        let bytes: Vec<u8> = flat.iter().flat_map(|v| v.to_le_bytes()).collect();
        std::fs::write(f, bytes).expect("dump");
    }
    if let Some(f) = get("--ref") {
        let raw = std::fs::read(f).expect("ref");
        let r: Vec<f32> = raw.chunks_exact(4).map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect();
        let mut maxd = 0.0f32;
        let mut max_logit = 0.0f32;
        let (mut bitdiff, mut entries, mut logit_bits, mut logit_n) = (0usize, 0usize, 0usize, 0usize);
        let mut top_changed = 0usize;
        let (mut ce_a, mut ce_b, mut kl, mut n_pi) = (0.0f64, 0.0f64, 0.0f64, 0usize);
        let (mut p_n, mut p_f16) = (0usize, 0usize);
        let (mut win_sum, mut win_max) = (0.0f64, 0.0f64);
        let (mut at, mut n) = (0usize, 0usize);
        for (e, pi) in &data {
            let o = net.forward(e, &mut Scratch::default());
            let len = o.win.len() + o.vp.len() + o.logits.len();
            let a: Vec<f32> = o.win.iter().chain(o.vp.iter()).chain(o.logits.iter()).copied().collect();
            let b = &r[at..at + len];
            for (x, y) in a.iter().zip(b) {
                maxd = maxd.max((x - y).abs());
                bitdiff += usize::from(x.to_bits() != y.to_bits());
                entries += 1;
            }
            let k = o.logits.len();
            let (la, lb) = (&a[len - k..], &b[len - k..]);
            for (x, y) in la.iter().zip(lb) {
                max_logit = max_logit.max((x - y).abs());
                logit_bits += usize::from(x.to_bits() != y.to_bits());
                logit_n += 1;
            }
            let am = |v: &[f32]| v.iter().enumerate().filter(|(i, _)| e.mask.get(*i).copied().unwrap_or(false)).max_by(|p, q| p.1.total_cmp(q.1)).map(|p| p.0);
            if k > 0 && am(la) != am(lb) {
                top_changed += 1;
            }
            if args.iter().any(|x| x == "--metrics") && k > 0 {
                let (pa, pb) = (kept_probs(la, &e.mask), kept_probs(lb, &e.mask));
                for (x, y) in pa.iter().zip(&pb) {
                    if let (Some(x), Some(y)) = (x, y) {
                        p_n += 1;
                        p_f16 += usize::from(npy::f16_bits(*x as f32) != npy::f16_bits(*y as f32));
                        if *y > 0.0 {
                            kl += y * (y.ln() - x.max(1e-30).ln());
                        }
                    }
                }
                if pi.len() == k {
                    for j in 0..k {
                        let t = f64::from(pi[j]);
                        if t > 0.0 {
                            ce_a -= t * pa[j].unwrap_or(1e-30).max(1e-30).ln();
                            ce_b -= t * pb[j].unwrap_or(1e-30).max(1e-30).ln();
                        }
                    }
                    n_pi += 1;
                }
                let (wa, wb) = (softmax(&a[..o.win.len()]), softmax(&b[..o.win.len()]));
                let dw = f64::from((wa[0] - wb[0]).abs());
                win_sum += dw;
                win_max = win_max.max(dw);
            }
            at += len;
            n += 1;
        }
        println!("vs ref: {n} records, max abs diff {maxd:.3e}, differing outputs (bits) {bitdiff} of {entries}, changed top-1 {top_changed}");
        if args.iter().any(|x| x == "--metrics") {
            let nf = n.max(1) as f64;
            println!(
                "metrics: logits differing {:.4} % (max abs {max_logit:.3e}), kept-option probabilities with another f16 value {:.4} % of {p_n}, top-1 agreement {:.3} %, \
                 policy CE vs pi {:.5} (ref {:.5}, delta {:+.5}, {n_pi} records), KL(ref||this) {:.3e}, actor win prob |diff| mean {:.3e} max {:.3e}",
                100.0 * logit_bits as f64 / logit_n.max(1) as f64,
                100.0 * p_f16 as f64 / p_n.max(1) as f64,
                100.0 * (1.0 - top_changed as f64 / nf),
                ce_a / n_pi.max(1) as f64,
                ce_b / n_pi.max(1) as f64,
                (ce_a - ce_b) / n_pi.max(1) as f64,
                kl / nf,
                win_sum / nf,
                win_max
            );
        }
    }
    let opts: usize = recs.iter().map(|e| e.mask.len()).sum();
    let t0 = cpu_seconds();
    for _ in 0..reps {
        for e in &recs {
            sink += pass(e, &mut s).win[0];
        }
    }
    let us = (cpu_seconds() - t0) * 1e6 / (reps * recs.len()).max(1) as f64;
    let (hits, misses) = s.sys_cache_stats();
    println!(
        "{} records ({:.1} options each), {reps} reps, kernel {}, d {}{}: {us:.1} us CPU per record (checksum {sink:.3}; system-block cache {hits} hits, {misses} misses)",
        recs.len(),
        opts as f64 / recs.len().max(1) as f64,
        ti4_mcts_net::kernel(),
        net.cfg.d,
        if value_only { ", value only" } else { "" }
    );
}
