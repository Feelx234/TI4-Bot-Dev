//! Where the reach columns (feature versions 4 and 5) spend their time (docs/MCTS_REACH_CACHE.md): positions of rule-bot games at tree asks,
//! each phase timed on fresh state. `mcts_reach_profile [--games 6] [--first 11] [--reps 2]`.

use std::time::{Duration, Instant};

use ti4_engine_core::choice::Choice;
use ti4_engine_core::query::reach::{SeatFleet, SeatReach};
use ti4_engine_core::seen::Seen;
use ti4_engine_core::state::CoreState;
use ti4_mcts_features::encode::{Encoder, Frame};
use ti4_mcts_features::{kind, v4::V4Frame};
use ti4_mcts_lab::{rule_bot, start, Asked, Decide, Table};

#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;

struct Collect(Vec<(CoreState, Choice)>, bool);

impl Decide for Collect {
    fn decide(&mut self, t: &Table, a: &Asked<'_>) -> Result<usize, String> {
        if (self.1 || kind::tree_kind_of(a.choice).is_some()) && a.choice.opts.len() >= 2 {
            self.0.push((a.at.clone(), a.choice.clone()));
        }
        Ok(rule_bot(t, a).0)
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let bot_version = ti4_mcts_lab::bot_version_from_args(&args).unwrap_or_else(|e| {
        eprintln!("{e}");
        std::process::exit(2)
    });
    eprintln!("rule bot version {bot_version}");
    let get = |flag: &str, d: u64| args.iter().position(|a| a == flag).and_then(|i| args.get(i + 1)).and_then(|v| v.parse().ok()).unwrap_or(d);
    let (games, first, reps) = (get("--games", 6), get("--first", 11), get("--reps", 2) as usize);
    let verify = args.iter().any(|a| a == "--verify");
    if verify {
        return run_verify(first, games);
    }
    let mut tot = [Duration::ZERO; 16];
    let mut n = 0usize;
    for seed in first..first + games {
        let (t, mut pos) = start(&ti4_mcts_lab::spec(seed)).expect("the table builds");
        let mut c = Collect(Vec::new(), verify);
        let _ = ti4_mcts_lab::play(&t, &mut pos, &mut c, 6000, 12, |_, _| {});
        let (mut e3, mut e4, mut e5) = (Encoder::with_version(3), Encoder::with_version(4), Encoder::with_version(5));
        for (core, choice) in &c.0 {
            for _ in 0..reps {
                let fresh = || Seen::new(core, t.kernel, choice.actor);
                let seats = Frame::new_v(&fresh(), choice.actor, 2).seats;
                // 0..2: full encodes
                let t0 = Instant::now();
                let _ = e3.encode(&fresh(), choice);
                tot[0] += t0.elapsed();
                let t0 = Instant::now();
                let _ = e4.encode(&fresh(), choice);
                tot[1] += t0.elapsed();
                let t0 = Instant::now();
                let _ = e5.encode(&fresh(), choice);
                tot[2] += t0.elapsed();
                // 3: SeatReach::new for the 3 rivals (effects = true)
                let t0 = Instant::now();
                for s in seats.iter().skip(1) {
                    std::hint::black_box(SeatReach::new(core, t.kernel, *s, true));
                }
                tot[3] += t0.elapsed();
                // 4: SeatFleet::new for the 3 rivals
                let t0 = Instant::now();
                for s in seats.iter().skip(1) {
                    std::hint::black_box(SeatFleet::new(core, t.kernel, *s));
                }
                tot[4] += t0.elapsed();
                // 5, 6: V4Frame::new lite / full, all four seats, given a warm actor memo (what v3 already built), cold rivals
                for (slot, full) in [(5, false), (6, true)] {
                    let v = fresh();
                    let f = Frame::new_v(&v, choice.actor, 3);
                    let t0 = Instant::now();
                    std::hint::black_box(V4Frame::new(&v, &f, full));
                    tot[slot] += t0.elapsed();
                    // 7, 8: the same with every SeatReach and fleet memoised: retarget + route search + arithmetic only
                    let t0 = Instant::now();
                    std::hint::black_box(V4Frame::new(&v, &f, full));
                    tot[slot + 2] += t0.elapsed();
                }
                {
                    let v = fresh();
                    let f = Frame::new_v(&v, choice.actor, 3);
                    let t0 = Instant::now();
                    std::hint::black_box(v.reach_facts());
                    tot[9] += t0.elapsed();
                    let t0 = Instant::now();
                    std::hint::black_box(v.reach_facts().digest());
                    tot[12] += t0.elapsed();
                    let all: Vec<_> = f.systems.clone();
                    let few: Vec<_> = f.homes.iter().flatten().map(|h| f.systems[*h]).collect();
                    for (slot, dests) in [(10, &few), (11, &all)] {
                        for s in f.seats.iter() {
                            v.movable_each(*s, dests, |_, _, _, _| {});
                        }
                        let t0 = Instant::now();
                        for s in f.seats.iter() {
                            v.movable_each(*s, dests, |_, _, _, _| {});
                        }
                        tot[slot] += t0.elapsed();
                    }
                }
                // 9 is slot 7/8 above; 9: the unit loop of V4Frame (no reach): lite frame on a Seen with the reach already memoised is 7.
                n += 1;
            }
        }
    }
    let us = |d: Duration| d.as_secs_f64() * 1e6 / n.max(1) as f64;
    println!("{n} encodes (fresh Seen each)");
    println!("encode v3 {:.1} us | v4 lite {:.1} us | v5 full {:.1} us", us(tot[0]), us(tot[1]), us(tot[2]));
    println!("3 rivals SeatReach::new {:.1} us | 3 rivals SeatFleet::new {:.1} us", us(tot[3]), us(tot[4]));
    println!("V4Frame::new cold rivals: lite {:.1} us, full {:.1} us", us(tot[5]), us(tot[6]));
    println!("reach_facts() {:.1} us (digest text hash {:.1}); movable_each warm, 4 seats: 4 homes {:.1} us, 64 systems {:.1} us", us(tot[9]), us(tot[12]), us(tot[10]), us(tot[11]));
    println!("V4Frame::new warm (reach+fleet memoised): lite {:.1} us, full {:.1} us  (the unit scan, retarget, route searches, margins)", us(tot[7]), us(tot[8]));
}

/// Every ask of `games` rule-bot games, encoded as v4 and v5 twice with the cache in verify mode (each hit recomputed and compared) and against the cache off.
fn run_verify(first: u64, games: u64) {
    use ti4_mcts_features::reach_cache::{self, Mode};
    let (mut n, mut bad) = (0usize, 0usize);
    let mut stats = reach_cache::Stats::default();
    for seed in first..first + games {
        let (t, mut pos) = start(&ti4_mcts_lab::spec(seed)).expect("the table builds");
        let mut c = Collect(Vec::new(), true);
        let _ = ti4_mcts_lab::play(&t, &mut pos, &mut c, 6000, 12, |_, _| {});
        for version in [4u32, 5] {
            reach_cache::set_mode(Some(Mode::Off));
            let mut e0 = Encoder::with_version(version);
            let reference: Vec<_> = c.0.iter().map(|(core, ch)| e0.encode(&Seen::new(core, t.kernel, ch.actor), ch)).collect();
            reach_cache::set_mode(Some(Mode::Verify(1 << 20)));
            let mut e1 = Encoder::with_version(version);
            for (i, (core, ch)) in c.0.iter().enumerate() {
                let got = e1.encode(&Seen::new(core, t.kernel, ch.actor), ch);
                bad += usize::from(got != reference[i]);
                n += 1;
            }
            let s = reach_cache::take_stats();
            stats.hits += s.hits;
            stats.misses += s.misses;
            stats.verified += s.verified;
            stats.peak = stats.peak.max(s.peak);
        }
        eprintln!("seed {seed}: {} asks", c.0.len());
    }
    println!("verify: {n} encodes, {bad} differ from the cache-off record; cache {stats:?} (every hit recomputed and compared: a mismatch would have panicked)");
    std::process::exit(i32::from(bad > 0));
}
