//! Parity with the trainer's fixtures (lane L4): the Rust forward pass gives the PyTorch outputs within the manifest's tolerance
//! (1e-4) on every record of a fixture directory.
//!
//! The committed `tests/fixtures/tiny` (a small model on 24 real records, written by `tools/mcts/make_tiny_fixture.py`) always
//! runs. `TI4_MCTS_FIXTURES=DIR[:DIR...]` adds fixture directories (`RUN/fixtures` of `python -m ti4mcts.train`), for example the
//! full-size model of a training run.

use std::path::{Path, PathBuf};

use ti4_mcts_features::npy;
use ti4_mcts_net::{plain_shard, Net, Pool, Scratch};

fn check(dir: &Path) -> (usize, f32) {
    let net = Net::load(&dir.join("weights.t4w")).expect("the weights load");
    let recs = plain_shard::read(&dir.join("inputs")).expect("the inputs load");
    let win = npy::read(&dir.join("out_win.npy")).expect("out_win");
    let vp = npy::read(&dir.join("out_vp.npy")).expect("out_vp");
    let logits = npy::read(&dir.join("out_logits.npy")).expect("out_logits");
    let seats = net.dims.seats;
    let gain = npy::read(&dir.join("out_gain.npy")).ok();
    let gain2 = npy::read(&dir.join("out_gain2.npy")).ok();
    let time = npy::read(&dir.join("out_time.npy")).ok();
    let time2 = npy::read(&dir.join("out_time2.npy")).ok();
    let mile = npy::read(&dir.join("out_mile.npy")).ok();
    let time_s = npy::read(&dir.join("out_time_s.npy")).ok();
    let mile_s = npy::read(&dir.join("out_mile_s.npy")).ok();
    let mut s = Scratch::default();
    let (mut at, mut worst) = (0usize, 0f32);
    for (i, e) in recs.iter().enumerate() {
        let out = net.forward(e, &mut s);
        let value = net.forward_value(e, &mut s);
        assert_eq!((&value.win, &value.vp), (&out.win, &out.vp), "the value-only pass gives the same value");
        assert!(value.logits.is_empty());
        for k in 0..seats {
            worst = worst.max((out.win[k] - win.f[i * seats + k]).abs());
            worst = worst.max((out.vp[k] - vp.f[i * seats + k]).abs());
        }
        if let Some(g) = &gain {
            // The greedy head: [seats][6] class logits per record (the value-only pass gives them too).
            assert_eq!(out.gain.len(), seats * ti4_mcts_net::GAIN_CLASSES, "{}: the net has the greedy head", dir.display());
            assert_eq!(out.gain, value.gain);
            for (k, v) in out.gain.iter().enumerate() {
                worst = worst.max((v - g.f[i * out.gain.len() + k]).abs());
            }
        }
        if let Some(g) = &gain2 {
            assert_eq!(out.gain2.len(), seats * ti4_mcts_net::GAIN_CLASSES, "{}: the net has the next-round head", dir.display());
            for (k, v) in out.gain2.iter().enumerate() {
                worst = worst.max((v - g.f[i * out.gain2.len() + k]).abs());
            }
        }
        if let Some(g) = &time {
            assert_eq!(out.time.len(), ti4_mcts_net::TIME_OUT, "{}: the net has the time head", dir.display());
            assert_eq!(out.time, value.time);
            for (k, v) in out.time.iter().enumerate() {
                worst = worst.max((v - g.f[i * out.time.len() + k]).abs());
            }
        }
        if let (Some(g), Some(m)) = (&time_s, &mile_s) {
            // the seat-general head: [seats][TIME_OUT] / [seats][MILE_OUT] per record; the rivals are seats 1..
            let (tn, mn) = (ti4_mcts_net::TIME_OUT, ti4_mcts_net::MILE_OUT);
            assert_eq!(out.time_r.len(), (seats - 1) * tn, "{}: rivals' time readings", dir.display());
            for r in 1..seats {
                for k in 0..tn {
                    worst = worst.max((out.time_r[(r - 1) * tn + k] - g.f[(i * seats + r) * tn + k]).abs());
                }
                for k in 0..mn {
                    worst = worst.max((out.mile_r[(r - 1) * mn + k] - m.f[(i * seats + r) * mn + k]).abs());
                }
            }
        }
        if let Some(g) = &mile {
            assert_eq!(out.mile.len(), ti4_mcts_net::MILE_OUT, "{}: the net has the milestone head", dir.display());
            for (k, v) in out.mile.iter().enumerate() {
                worst = worst.max((v - g.f[i * out.mile.len() + k]).abs());
            }
        }
        if let Some(g) = &time2 {
            assert_eq!(out.time2.len(), ti4_mcts_net::TIME_OUT, "{}: the net has the first-win head", dir.display());
            for (k, v) in out.time2.iter().enumerate() {
                worst = worst.max((v - g.f[i * out.time2.len() + k]).abs());
            }
        }
        for (j, l) in out.logits.iter().enumerate() {
            worst = worst.max((l - logits.f[at + j]).abs());
        }
        at += out.logits.len();
    }
    assert_eq!(at, logits.f.len(), "{}: option count", dir.display());
    assert!(worst < 1e-4, "{}: max abs difference {worst}", dir.display());
    (recs.len(), worst)
}

#[test]
fn the_tiny_fixture_matches() {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/tiny");
    let (n, worst) = check(&dir);
    assert!(n >= 8);
    eprintln!("tiny: {n} records, max abs difference {worst:e}");
}

/// The readout fixtures of `tools/mcts/make_tiny_fixture.py --pool-fixtures`: attention pooling (format 2) and the mean (format
/// 1) on real feature-version-1 records and on synthetic records at the feature-version-2 widths, every other record an edge
/// case (a single system token, no objective, empty seats including the actor's, all three).
#[test]
fn the_pool_fixtures_match() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    for (name, pool) in [("tiny-attn", Pool::Attn), ("tiny-mean-edge", Pool::Mean), ("tiny-v2-attn", Pool::Attn), ("tiny-v2-mean", Pool::Mean), ("tiny-v3-attn", Pool::Attn), ("tiny-v3-mean", Pool::Mean)] {
        let dir = root.join(name);
        assert_eq!(Net::load(&dir.join("weights.t4w")).expect("loads").cfg.pool, pool, "{name}");
        let (n, worst) = check(&dir);
        assert!(n >= 16);
        eprintln!("{name}: {n} records, max abs difference {worst:e}");
    }
}

#[test]
fn the_format_must_match_the_pool() {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    assert_eq!(Net::load(&dir.join("tiny/weights.t4w")).expect("format 1 loads").cfg.pool, Pool::Mean);
    // An attention net relabelled as format 1 (and a mean net as format 2) is refused.
    for (name, wrong) in [("tiny-attn", 1u32), ("tiny/", 2u32)] {
        let mut raw = std::fs::read(dir.join(name.trim_end_matches('/')).join("weights.t4w")).expect("read");
        raw[4..8].copy_from_slice(&wrong.to_le_bytes());
        assert!(Net::from_bytes(&raw).unwrap_err().contains("pool"), "{name}");
    }
}

#[test]
fn the_named_fixtures_match() {
    let Ok(dirs) = std::env::var("TI4_MCTS_FIXTURES") else {
        eprintln!("TI4_MCTS_FIXTURES not set: only the tiny fixture ran");
        return;
    };
    for d in dirs.split(':').filter(|d| !d.is_empty()) {
        let (n, worst) = check(Path::new(d));
        eprintln!("{d}: {n} records, max abs difference {worst:e}");
    }
}

#[test]
fn a_wrong_file_is_refused() {
    assert!(Net::from_bytes(b"nope").is_err());
    let mut raw = b"T4MW".to_vec();
    raw.extend_from_slice(&3u32.to_le_bytes());
    raw.extend_from_slice(&0u32.to_le_bytes());
    assert!(Net::from_bytes(&raw).unwrap_err().contains("format"));
}

/// The system-block cache is exact: every record evaluated twice through one scratch (the second time from the cache) gives the bits
/// of a fresh scratch, and the cache counts the repeats as hits.
#[test]
fn the_system_block_cache_is_exact() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/tiny");
    let net = Net::load(&dir.join("weights.t4w")).expect("the weights load");
    let recs = plain_shard::read(&dir.join("inputs")).expect("the inputs load");
    let bits = |o: &ti4_mcts_net::Out| -> Vec<u32> { o.win.iter().chain(&o.vp).chain(&o.logits).chain(&o.gain).map(|v| v.to_bits()).collect() };
    let mut s = Scratch::default();
    for round in 0..2 {
        for e in &recs {
            let cached = net.forward(e, &mut s);
            let fresh = net.forward(e, &mut Scratch::default());
            assert_eq!(bits(&cached), bits(&fresh), "round {round}");
        }
    }
    let (hits, _) = s.sys_cache_stats();
    if std::env::var("TI4_NET_SYS_CACHE").is_err() {
        assert!(hits >= recs.len() as u64, "{hits} hits for {} repeated records", recs.len());
    }
}
