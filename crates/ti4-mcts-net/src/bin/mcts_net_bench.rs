//! Micro-benchmark of the forward pass (lane L4; speed lane B).
//!
//! ```text
//! mcts_net_bench --weights W.t4w --inputs DIR [--reps 20] [--value] [--max N] [--dump F] [--ref F]
//! ```
//!
//! `DIR`: one shard (plain or `.npy.gz`) or a directory of shards (records taken evenly strided, at most `--max`). Prints the CPU
//! time (`/proc/self/schedstat`) per record, the vector extensions of this build and the width `d`. `--dump F` writes the raw outputs
//! (win, vp, logits of the first pass over every record) as f32; `--ref F` compares with such a file (max abs diff, changed top-1).

use std::path::{Path, PathBuf};

use ti4_mcts_features::encode::Encoded;
use ti4_mcts_net::{plain_shard, Net, Out, Scratch};

/// CPU time of this process (all its threads) in seconds: the first field of `/proc/self/schedstat` is the run time in ns.
fn cpu_seconds() -> f64 {
    std::fs::read_to_string("/proc/self/schedstat").ok().and_then(|t| t.split_whitespace().next().and_then(|v| v.parse::<f64>().ok())).unwrap_or(0.0) * 1e-9
}

fn load(dir: &Path, max: usize) -> Result<Vec<Encoded>, String> {
    if dir.join("sys.npy").exists() || dir.join("sys.npy.gz").exists() {
        return plain_shard::read(dir);
    }
    let mut subs: Vec<PathBuf> = std::fs::read_dir(dir).map_err(|e| e.to_string())?.filter_map(|e| e.ok().map(|e| e.path())).filter(|p| p.is_dir()).collect();
    subs.sort();
    let mut all = Vec::new();
    for s in subs {
        all.extend(plain_shard::read(&s)?);
        if all.len() >= max * 4 {
            break;
        }
    }
    let step = (all.len() / max.max(1)).max(1);
    Ok(all.into_iter().step_by(step).take(max).collect())
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let get = |flag: &str| args.iter().position(|a| a == flag).and_then(|i| args.get(i + 1)).cloned();
    let (Some(w), Some(inputs)) = (get("--weights"), get("--inputs")) else {
        eprintln!("usage: mcts_net_bench --weights W.t4w --inputs DIR [--reps N] [--value] [--max N] [--dump F] [--ref F]");
        std::process::exit(2);
    };
    let reps: usize = get("--reps").and_then(|v| v.parse().ok()).unwrap_or(20);
    let max: usize = get("--max").and_then(|v| v.parse().ok()).unwrap_or(usize::MAX / 8);
    let value_only = args.iter().any(|a| a == "--value");
    let net = Net::load(&PathBuf::from(w)).unwrap_or_else(|e| {
        eprintln!("{e}");
        std::process::exit(1)
    });
    let recs = load(&PathBuf::from(inputs), max).unwrap_or_else(|e| {
        eprintln!("{e}");
        std::process::exit(1)
    });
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
        let mut bitdiff = 0usize;
        let mut top_changed = 0usize;
        let (mut at, mut n) = (0usize, 0usize);
        for e in &recs {
            let o = pass(e, &mut s);
            let len = o.win.len() + o.vp.len() + o.logits.len();
            let a: Vec<f32> = o.win.iter().chain(o.vp.iter()).chain(o.logits.iter()).copied().collect();
            let b = &r[at..at + len];
            for (x, y) in a.iter().zip(b) {
                maxd = maxd.max((x - y).abs());
                bitdiff += usize::from(x.to_bits() != y.to_bits());
            }
            let am = |v: &[f32]| v.iter().enumerate().max_by(|p, q| p.1.total_cmp(q.1)).map(|p| p.0);
            let k = o.logits.len();
            if k > 0 && am(&a[len - k..]) != am(&b[len - k..]) {
                top_changed += 1;
            }
            at += len;
            n += 1;
        }
        println!("vs ref: {n} records, max abs diff {maxd:.3e}, differing outputs (bits) {bitdiff}, changed top-1 {top_changed}");
    }
    let opts: usize = recs.iter().map(|e| e.mask.len()).sum();
    let t0 = cpu_seconds();
    for _ in 0..reps {
        for e in &recs {
            sink += pass(e, &mut s).win[0];
        }
    }
    let us = (cpu_seconds() - t0) * 1e6 / (reps * recs.len()).max(1) as f64;
    println!(
        "{} records ({:.1} options each), {reps} reps, simd {}, d {}{}: {us:.1} us CPU per record (checksum {sink:.3})",
        recs.len(),
        opts as f64 / recs.len().max(1) as f64,
        ti4_mcts_net::simd(),
        net.cfg.d,
        if value_only { ", value only" } else { "" }
    );
}
