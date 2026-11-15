//! A bounded cache of per-seat reach tables (docs/MCTS_REACH_CACHE.md), for the version-4/5 reach columns.
//!
//! Key: the seat, the layout (the frame's systems and the asked destinations) and the board digest of [`ReachFacts`]; every entry also holds the
//! facts it was computed from, and a hit needs them to be `==` to the position's (so a digest collision of the board is the only way to a wrong
//! answer; the verify mode recomputes on every hit and compares). The cache is per thread and off by default: `TI4_REACH_CACHE=1` (8192 entries),
//! `TI4_REACH_CACHE=<n>` (n entries), `TI4_REACH_CACHE=verify` (on, and every hit recomputed and compared; a mismatch panics), or [`set_mode`].
//! When full it is cleared (the working set of a search is small; see the doc for the hit rates).

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use ti4_engine_core::generated::System;
use ti4_engine_core::ids::Seat;
use ti4_engine_core::seen::reach_sig::ReachFacts;
use ti4_engine_core::seen::Seen;

use crate::v4::ReachCell;

/// How the thread's cache behaves.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Off,
    /// On, at most this many entries.
    On(usize),
    /// On, and every hit recomputed and compared (a mismatch panics).
    Verify(usize),
}

/// Counters since the last [`take_stats`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Stats {
    pub hits: u64,
    pub misses: u64,
    pub verified: u64,
    pub clears: u64,
    /// Entries now / the largest number held.
    pub entries: u64,
    pub peak: u64,
}

struct Entry {
    facts: ReachFacts,
    table: Rc<[ReachCell]>,
}

#[derive(Default)]
struct Cache {
    map: HashMap<u64, Vec<Entry>>,
    entries: usize,
    stats: Stats,
}

thread_local! {
    /// The counters, kept in a cell without a destructor so that they can be read while the thread ends.
    static SNAP: std::cell::Cell<Stats> = const { std::cell::Cell::new(Stats { hits: 0, misses: 0, verified: 0, clears: 0, entries: 0, peak: 0 }) };
    static MODE: RefCell<Option<Mode>> = const { RefCell::new(None) };
    static CACHE: RefCell<Cache> = RefCell::new(Cache::default());
}

fn env_mode() -> Mode {
    static ENV: std::sync::OnceLock<Mode> = std::sync::OnceLock::new();
    *ENV.get_or_init(|| match std::env::var("TI4_REACH_CACHE").ok().as_deref() {
        None | Some("" | "0" | "off") => Mode::Off,
        Some("verify") => Mode::Verify(8192),
        Some("1" | "on") => Mode::On(8192),
        Some(n) => n.parse().map_or(Mode::Off, Mode::On),
    })
}

/// The mode in force on this thread: [`set_mode`], else the env `TI4_REACH_CACHE`.
#[must_use]
pub fn mode() -> Mode {
    MODE.with(|m| (*m.borrow()).unwrap_or_else(env_mode))
}

/// Set this thread's mode (`None`: back to the env default). Clears the cache.
pub fn set_mode(mode: Option<Mode>) {
    MODE.with(|m| *m.borrow_mut() = mode);
    COUNTS.with(|c| {
        let mut c = c.borrow_mut();
        c.map.clear();
        c.entries = 0;
    });
    CACHE.with(|c| {
        let mut c = c.borrow_mut();
        c.map.clear();
        c.entries = 0;
    });
}

/// Like [`set_mode`], but the cache keeps its entries (for switching the mode on and off around one call).
pub fn set_mode_keep(mode: Option<Mode>) {
    MODE.with(|m| *m.borrow_mut() = mode);
}

/// This thread's counters since the last call (`entries`: the entries held at the last lookup; `peak`: the most held).
pub fn take_stats() -> Stats {
    let _ = CACHE.try_with(|c| c.borrow_mut().stats = Stats::default());
    let s = SNAP.with(|c| c.replace(Stats { entries: c.get().entries, peak: c.get().entries, ..Stats::default() }));
    s
}

/// The counters without resetting them.
#[must_use]
pub fn peek_stats() -> Stats {
    SNAP.with(std::cell::Cell::get)
}

fn snap(c: &Cache) {
    SNAP.with(|s| {
        let mut x = s.get();
        x.hits = c.stats.hits;
        x.misses = c.stats.misses;
        x.verified = c.stats.verified;
        x.clears = c.stats.clears;
        x.entries = c.entries as u64;
        x.peak = x.peak.max(c.entries as u64);
        s.set(x);
    });
}

/// A key for the frame's system list and the destinations asked.
#[must_use]
pub fn layout_id(systems: &[System], slots: &[usize]) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for s in systems {
        h = (h ^ s.index() as u64).wrapping_mul(0x0000_0100_0000_01B3);
    }
    h = (h ^ 0xFFFF).wrapping_mul(0x0000_0100_0000_01B3);
    for s in slots {
        h = (h ^ *s as u64).wrapping_mul(0x0000_0100_0000_01B3);
    }
    h
}

/// The reach table of `seat` for the layout: from the cache when the position's reach facts match an entry, else `compute()`.
/// `facts` holds the position's facts (computed on first use, shared by the four seats of one encode).
pub fn table(seen: &Seen<'_>, seat: Seat, layout: u64, full: bool, facts: &mut Option<ReachFacts>, compute: impl FnOnce() -> Vec<ReachCell>) -> Rc<[ReachCell]> {
    let (cap, verify) = match mode() {
        Mode::Off => return Rc::from(compute()),
        Mode::On(n) => (n, false),
        Mode::Verify(n) => (n, true),
    };
    let facts = facts.get_or_insert_with(|| seen.reach_facts());
    let key = facts.board_of(seat) ^ layout.rotate_left(17) ^ (u64::from(seat.0) << 56) ^ (u64::from(full) << 55);
    let hit = CACHE.with(|c| {
        let mut c = c.borrow_mut();
        let found = c.map.get(&key).and_then(|v| v.iter().find(|e| e.facts.same_rest(facts))).map(|e| Rc::clone(&e.table));
        if found.is_some() {
            c.stats.hits += 1;
        } else {
            c.stats.misses += 1;
        }
        snap(&c);
        found
    });
    if let Some(table) = hit {
        if verify {
            let fresh = compute();
            assert!(fresh[..] == table[..], "reach cache: a hit differs from the recomputed table (seat {})", seat.0);
            CACHE.with(|c| {
                let mut c = c.borrow_mut();
                c.stats.verified += 1;
                snap(&c);
            });
        }
        return table;
    }
    let table: Rc<[ReachCell]> = Rc::from(compute());
    CACHE.with(|c| {
        let mut c = c.borrow_mut();
        if c.entries >= cap {
            c.map.clear();
            c.entries = 0;
            c.stats.clears += 1;
        }
        c.map.entry(key).or_default().push(Entry { facts: facts.clone(), table: Rc::clone(&table) });
        c.entries += 1;
        c.stats.peak = c.stats.peak.max(c.entries as u64);
        snap(&c);
    });
    table
}

/// The per-destination counts of `Seen::movable_counts` (the version-2/3 `moves` column of the actor, every encode), cached like the tables:
/// the count of destination `d` is the number of ships `Seen::movable_each` reports for `d` (the same seat reach and fleet, the same
/// route search), so [`ReachFacts`] is a sound key for it too. Its own map (bounded like the tables; not in [`Stats`], which stay the tables' own).
/// docs/MCTS_SPEED_A.md.
pub fn movable_counts(seen: &Seen<'_>, seat: Seat, systems: &[System]) -> Vec<u16> {
    let (cap, verify) = match mode() {
        Mode::Off => return seen.movable_counts(seat, systems),
        Mode::On(n) => (n, false),
        Mode::Verify(n) => (n, true),
    };
    let facts = seen.reach_facts();
    let key = facts.board_of(seat) ^ layout_id(systems, &[]).rotate_left(23) ^ (u64::from(seat.0) << 56) ^ (1u64 << 54);
    let hit = COUNTS.with(|c| {
        let c = c.borrow();
        c.map.get(&key).and_then(|v| v.iter().find(|e| e.facts.same_rest(&facts) && e.systems[..] == *systems)).map(|e| e.counts.clone())
    });
    if let Some(counts) = hit {
        if verify {
            assert!(seen.movable_counts(seat, systems) == counts, "reach cache: cached movable counts differ from the recomputed ones (seat {})", seat.0);
        }
        return counts;
    }
    let counts = seen.movable_counts(seat, systems);
    COUNTS.with(|c| {
        let mut c = c.borrow_mut();
        if c.entries >= cap {
            c.map.clear();
            c.entries = 0;
        }
        c.map.entry(key).or_default().push(CountEntry { facts, systems: systems.into(), counts: counts.clone() });
        c.entries += 1;
    });
    counts
}

struct CountEntry {
    facts: ReachFacts,
    systems: Box<[System]>,
    counts: Vec<u16>,
}

#[derive(Default)]
struct Counts {
    map: HashMap<u64, Vec<CountEntry>>,
    entries: usize,
}

thread_local! {
    static COUNTS: RefCell<Counts> = RefCell::new(Counts::default());
}
