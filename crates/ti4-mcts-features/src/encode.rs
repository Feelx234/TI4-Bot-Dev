//! The encoding of one decision (docs/MCTS_BOT_PLAN.md 3.1): fixed token sets for the position, a ragged option block.
//!
//! Everything is read from [`Seen`] for the actor and is **actor-relative**: seat block 0 is the actor, then the others in the
//! seating order clockwise. Hidden information cannot reach a feature (`Seen` has no accessor for it): other seats' hands are
//! counts, the decks are not read at all.
//!
//! The layout is described once, by the code that writes it: every value goes through a [`Sink`], and [`Names`] records the
//! column names instead of the values ([`crate::schema`]). The widths are constants ([`FS`], [`FP`], [`FO`], [`FG`], [`FA`]);
//! a test checks that the code writes exactly that many columns.

use ti4_engine_core::choice::{cards, combat, leaders, legendary, objectives, relic, strategy, tactical, turn, Ask, Choice, Opt};
use ti4_engine_core::generated::{Faction, Leader, Planet, PlanetTrait, System, Technology, TechType, UnitBaseType};
use ti4_engine_core::query::objectives::Imagined;
use ti4_engine_core::seen::{Announced, ProgressRow, RowFamily, Seen};
use ti4_engine_core::state::{ObjectiveRef, Phase, Piece};
use ti4_engine_core::Seat;

use crate::filter;
use crate::kind::{self, TreeKind, BASE_KINDS, KINDS_18, KINDS_21};
use crate::v3::{self, Acc, V3Frame};
use crate::v4::{self, V4Frame};

/// Bump on any change of the layout or the meaning of a column. 2: the Xxcha tree kinds (Peace Accords, Ggrocuto Rinn's planet and
/// infantry questions; the secondaries, the research and Construction's placement) in the global block and the planet / agent / secondary
/// / research option columns (lane selfplay-3). 3: the cheap feature block of docs/MCTS_FEATURES_V3.md appended to the system, seat, objective
/// and global columns (soft-scaled counts, per-system fleet strength, rival reach, hop distances, capacity and supply, production; the
/// resource block, leader state; the objective deficit; tempo); the option columns are those of version 2. A version-3 record starts with
/// the version-2 columns of the same state, unchanged.
pub const FEATURE_VERSION: u32 = 3;
/// Version 4: v3 plus the real movement reach of all four seats (docs/MCTS_REACH_FEATURES.md), appended to the system, seat and global
/// columns. Opt-in (`reach=1` seat key, env `TI4_REACH=1`, `MCTS_RECORD_FEATURES=4`, or a net whose header says 4); [`FEATURE_VERSION`] stays 3.
pub const FEATURE_VERSION_4: u32 = 4;
/// The first version (the columns of every net before the cheap feature block).
pub const FEATURE_VERSION_2: u32 = 2;
/// System slots (the map's placed systems in hex order; Learn to Play 4p has 37).
pub const MAX_SYS: usize = 40;
/// Seats (the first MCTS setup is 4 players).
pub const SEATS: usize = 4;
/// Objective slots: the revealed objectives in reveal order, then the actor's secrets in hand.
pub const MAX_OBJ: usize = 16;
/// Pointers per option: system slot, objective slot, entity id.
pub const PTRS: usize = 3;
/// Bytes per row of the packed adjacency.
pub const ADJ_BYTES: usize = MAX_SYS.div_ceil(8);
/// Hash buckets of the ask-kind and option-kind ids.
pub const KIND_BUCKETS: u64 = 512;

/// The four factions of the first setup, in the one-hot order (anything else is "other").
pub const FACTIONS: [Faction; 4] = [Faction::TheFederationOfSol, Faction::TheBaronyOfLetnev, Faction::TheXxchaKingdom, Faction::TheUniversitiesOfJolNar];

const BASES: [UnitBaseType; 11] = UnitBaseType::ALL;
const GROUND: [UnitBaseType; 4] = [UnitBaseType::Infantry, UnitBaseType::Mech, UnitBaseType::Pds, UnitBaseType::Spacedock];
const TECH_TYPES: [TechType; 5] = [TechType::Biotic, TechType::Cybernetic, TechType::Propulsion, TechType::Warfare, TechType::Unitupgrade];

/// Columns per system token, version 2.
pub const FS_V2: usize = 1 + SEATS * 17 + 22 + 12 + SEATS + 1 + 3 + 1;
/// Columns per seat token, version 2.
pub const FP_V2: usize = 5 + 12 + 16 + 5 + Technology::COUNT + 3 + 11 + 2;
/// Columns per objective token, version 2.
pub const FO_V2: usize = 6 + SEATS + 2 * SEATS;
/// Global columns, version 2.
pub const FG_V2: usize = 1 + 4 + 1 + 1 + (BASE_KINDS + 1) + 1 + 1;
/// Columns per option (both versions).
pub const FA: usize = 2 + 4 + 1 + 17 + 12 + 2 + 2 + PLANET_COLS + AGENT_COLS + SECONDARY_COLS + RESEARCH_COLS;
/// Columns per system token (the latest version).
pub const FS: usize = FS_V2 + v3::XS;
/// Columns per seat token (the latest version).
pub const FP: usize = FP_V2 + v3::XP;
/// Columns per objective token (the latest version).
pub const FO: usize = FO_V2 + v3::XO;
/// Global columns (the latest version).
pub const FG: usize = FG_V2 + v3::XG;

/// Columns per system / seat / objective / global token, version 4 (lite: seat summaries for the homes and Mecatol).
pub const FS_V4: usize = FS;
pub const FP_V4: usize = FP + v4::XP_LITE;
pub const FO_V4: usize = FO;
pub const FG_V4: usize = FG + v4::XG;
/// The same for version 5 (the full variant: the reach of all four seats into every system).
pub const FS_V5: usize = FS + v4::XS;
pub const FP_V5: usize = FP + v4::XP;
pub const FO_V5: usize = FO;
pub const FG_V5: usize = FG + v4::XG;

/// The widths of the five blocks of one feature version.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Layout {
    pub version: u32,
    pub fs: usize,
    pub fp: usize,
    pub fo: usize,
    pub fg: usize,
    pub fa: usize,
    /// The tree kinds of the ask one-hot ([`BASE_KINDS`] for every net before docs/MCTS_NEWKINDS.md). More kinds append
    /// `kinds - BASE_KINDS` global columns (after every other global column) and [`NK_COLS`] option columns (after every other one).
    pub kinds: usize,
}

impl Layout {
    /// The layout of a feature version (`None`: not known), with the [`BASE_KINDS`] kinds.
    #[must_use]
    pub const fn of(version: u32) -> Option<Self> {
        match version {
            2 => Some(Self { version, fs: FS_V2, fp: FP_V2, fo: FO_V2, fg: FG_V2, fa: FA, kinds: BASE_KINDS }),
            3 => Some(Self { version, fs: FS, fp: FP, fo: FO, fg: FG, fa: FA, kinds: BASE_KINDS }),
            4 => Some(Self { version, fs: FS_V4, fp: FP_V4, fo: FO_V4, fg: FG_V4, fa: FA, kinds: BASE_KINDS }),
            5 => Some(Self { version, fs: FS_V5, fp: FP_V5, fo: FO_V5, fg: FG_V5, fa: FA, kinds: BASE_KINDS }),
            _ => None,
        }
    }

    /// [`Self::of`] with `kinds` tree kinds (`BASE_KINDS..=TreeKind::ALL.len()`; `None` outside).
    #[must_use]
    pub const fn with_kinds(version: u32, kinds: usize) -> Option<Self> {
        // The layouts that exist: the old one, the first new kinds (18), the fused kinds (21), the token split (22,
        // docs/MCTS_TOKENSPLIT.md).
        if kinds != BASE_KINDS && kinds != KINDS_18 && kinds != KINDS_21 && kinds != TreeKind::ALL.len() {
            return None;
        }
        match Self::of(version) {
            Some(mut l) => {
                l.kinds = kinds;
                l.fg += kinds - BASE_KINDS;
                if kinds > BASE_KINDS {
                    l.fa += NK_COLS;
                }
                if kinds > KINDS_18 {
                    l.fa += LOOK_COLS + PAIR_COLS;
                }
                if kinds > KINDS_21 {
                    l.fa += TS_COLS;
                }
                Some(l)
            }
            None => None,
        }
    }

    /// Whether this layout has the look-ahead and pair columns (the fused kinds).
    #[must_use]
    pub const fn fused(&self) -> bool {
        self.kinds > KINDS_18
    }
}

/// The look-ahead columns of the fused layout (per option; filled by the caller, which has the position: `ti4_mcts::fuse::lookahead`):
/// the option opens a follow-up question of the same seat, its option count (`ln(1+n)/3`), the best planet worth among them (`/6`).
pub const LOOK_COLS: usize = 3;
/// The pair columns of the fused layout: the follow-up option's own columns (the option block up to the new-kind columns, `FA + NK_COLS`)
/// and a flag that the row is a pair. Zero on every row that is no pair.
pub const PAIR_COLS: usize = FA + NK_COLS + 1;
/// The columns of one option row before the pair columns (fused layout).
pub const BASE_ROW: usize = FA + NK_COLS + LOOK_COLS;
/// The token-split columns (docs/MCTS_TOKENSPLIT.md, layout 22), after the pair columns; zero on every option of another kind: the pools
/// after the option (tactic, fleet, strategy, `/8`), the change against the pools now (`/4`), the fleet pool after it minus the most
/// supply-counting ships in one system (`/4`, the supply headroom), the tokens on the sheet after it (`/16`), the seat's command tokens on
/// the board (`/8`, the tokens already spent), and whether the option is a gain (a `GainPool` split) rather than a redistribution.
pub const TS_COLS: usize = 3 + 3 + 1 + 1 + 1 + 1;

/// The option columns of the new kinds (docs/MCTS_NEWKINDS.md), present when a layout has more than [`BASE_KINDS`] kinds; zero on the
/// options of the old kinds.
pub const NK_COLS: usize = 4 + 1 + 5 + 2 + 11 + 1 + 1 + 1 + 1 + 1 + 1;
/// The option columns of a planet an option names (Peace Accords' annexation, Ggrocuto Rinn's ready question) and of the removal answer.
const PLANET_COLS: usize = 13;
/// The option columns of Ggrocuto Rinn's use in the action menu.
const AGENT_COLS: usize = 3;
/// The option columns of a secondary's follow question.
const SECONDARY_COLS: usize = 16;
/// The option columns of a research and of a structure placement.
const RESEARCH_COLS: usize = 9;

/// Where the values go: the numbers ([`Vals`]) or the column names ([`Names`]).
pub trait Sink {
    fn put(&mut self, v: f32, name: impl Fn() -> String);
}

/// Appends the values.
pub struct Vals<'a>(pub &'a mut Vec<f32>);

impl Sink for Vals<'_> {
    #[inline]
    fn put(&mut self, v: f32, _: impl Fn() -> String) {
        self.0.push(v);
    }
}

/// Records the column names.
#[derive(Default)]
pub struct Names(pub Vec<String>);

impl Sink for Names {
    fn put(&mut self, _: f32, name: impl Fn() -> String) {
        self.0.push(name());
    }
}

fn b(x: bool) -> f32 {
    if x { 1.0 } else { 0.0 }
}

/// One encoded decision.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Encoded {
    /// `[MAX_SYS, FS]`.
    pub sys: Vec<f32>,
    /// `[MAX_SYS]`: the system index, -1 for an empty slot.
    pub sys_id: Vec<i16>,
    /// `[MAX_SYS, ADJ_BYTES]`: row `i` bit `j` (little-endian bits) set when slot `j` is adjacent to slot `i`.
    pub adj: Vec<u8>,
    /// `[SEATS, FP]`, actor first.
    pub seat: Vec<f32>,
    /// `[SEATS]`: the faction index (`Faction as usize`), -1 for no seat.
    pub seat_fac: Vec<i16>,
    /// `[MAX_OBJ, FO]`.
    pub obj: Vec<f32>,
    /// `[MAX_OBJ]`: public objective index, secret index + 64, -1 for an empty slot.
    pub obj_id: Vec<i16>,
    /// `[FG]`.
    pub glob: Vec<f32>,
    /// The ask kind id (hash bucket of `kind::ask_name`).
    pub ask_kind: i16,
    /// `[K, FA]`.
    pub opt: Vec<f32>,
    /// `[K]`: option kind id (hash bucket of the option's variant name).
    pub opt_kind: Vec<i16>,
    /// `[K, PTRS]`: system slot, objective slot, entity id; -1 for none.
    pub opt_ptr: Vec<i16>,
    /// `[K]`: the option survives the hard filter (all true outside the activations).
    pub mask: Vec<bool>,
    /// `[K, 2]` on a fused node's record (docs/MCTS_NEWKINDS.md): per row the option of the question and the option of its follow-up
    /// (-1: none). Empty on every other record.
    pub opt_pair: Vec<i16>,
}

/// The rows of a fused node: one per pair `(first, second)`, `first` an option of `base`'s question, `second` an option (row) of the
/// follow-up's encoding `follow[f]` (`None`: the first option alone). A row is `base`'s row of `first` up to the pair columns, then the
/// follow-up row's first `FA + NK_COLS` columns and the flag 1. Pointers: `first`'s, a missing one from the follow-up option. The kind id
/// is `first`'s. Everything else is `base`'s. `fa` is the fused layout's option width.
#[must_use]
pub fn fuse_rows(base: &Encoded, pairs: &[(usize, Option<(usize, usize)>)], follow: &[Encoded], fa: usize) -> Encoded {
    let mut e = Encoded { opt: Vec::with_capacity(pairs.len() * fa), opt_kind: Vec::new(), opt_ptr: Vec::new(), mask: Vec::new(), opt_pair: Vec::new(), ..base.clone() };
    let w2 = FA + NK_COLS;
    for &(first, second) in pairs {
        let row = &base.opt[first * fa..(first + 1) * fa];
        e.opt.extend_from_slice(&row[..BASE_ROW]);
        let mut ptr = [base.opt_ptr[first * PTRS], base.opt_ptr[first * PTRS + 1], base.opt_ptr[first * PTRS + 2]];
        match second.and_then(|(f, j)| follow.get(f).map(|x| (x, j))) {
            Some((fe, j)) => {
                let fw = fe.opt.len() / fe.k().max(1);
                e.opt.extend_from_slice(&fe.opt[j * fw..j * fw + w2]);
                e.opt.push(1.0);
                for (k, p) in ptr.iter_mut().enumerate() {
                    if *p < 0 {
                        *p = fe.opt_ptr[j * PTRS + k];
                    }
                }
                e.opt_pair.extend_from_slice(&[i16::try_from(first).unwrap_or(-1), i16::try_from(j).unwrap_or(-1)]);
            }
            None => {
                e.opt.extend(std::iter::repeat_n(0.0, PAIR_COLS));
                e.opt_pair.extend_from_slice(&[i16::try_from(first).unwrap_or(-1), -1]);
            }
        }
        // The columns after the pair part (the token split's, layout 22; zero on a fused kind's rows).
        e.opt.extend_from_slice(&row[(BASE_ROW + PAIR_COLS).min(fa)..]);
        e.opt_kind.push(base.opt_kind[first]);
        e.opt_ptr.extend_from_slice(&ptr);
        e.mask.push(base.mask[first]);
    }
    e
}

impl Encoded {
    /// Options.
    #[must_use]
    pub fn k(&self) -> usize {
        self.mask.len()
    }
}

/// The actor-relative seat order: the actor, then clockwise.
#[must_use]
pub fn relative_seats(seen: &Seen<'_>, actor: Seat) -> Vec<Seat> {
    let order = seen.seating_order();
    let order = order.as_slice();
    let at = order.iter().position(|s| *s == actor).unwrap_or(0);
    (0..order.len()).map(|i| order[(at + i) % order.len()]).collect()
}

/// The hash bucket of a name (ask kinds, option kinds).
#[must_use]
pub fn bucket(name: &str) -> i16 {
    i16::try_from(kind::fnv(name) % KIND_BUCKETS).unwrap_or(0)
}

/// `Area.Variant` of an option (as [`kind::ask_name`] for asks).
#[must_use]
pub fn opt_name(o: &Opt) -> String {
    let text = format!("{o:?}");
    let (area, rest) = text.split_once('(').unwrap_or((text.as_str(), ""));
    let variant: String = rest.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
    if variant.is_empty() { area.to_owned() } else { format!("{area}.{variant}") }
}

/// The context of one encoding: the map slots, the seats, the homes, the actor's reach.
pub struct Frame {
    pub actor: Seat,
    pub seats: Vec<Seat>,
    pub systems: Vec<System>,
    /// Per seat block: the home system's slot.
    pub homes: Vec<Option<usize>>,
    /// Hop distances `[slot][slot]` (u8::MAX unreachable).
    pub dist: Vec<Vec<u8>>,
    /// Neighbour slots per slot.
    pub adj: Vec<Vec<usize>>,
    /// The actor's producers, cannons and the map's adjacency (the filter's board).
    pub board: filter::Board,
    /// Per slot: how many of the actor's ships can move into the system (`Seen::movable_into(actor, system).len()`).
    pub moves: Vec<u16>,
    /// The slot of each system index (-1: not on the map).
    slot_of: Vec<i16>,
    /// What the version-3 columns need beyond the version-2 frame (`None` for a version-2 encoding).
    pub v3: Option<V3Frame>,
    /// The version-4 reach of all four seats (`None` below version 4).
    pub v4: Option<V4Frame>,
    /// The home gate (`docs/MCTS_HOMEGATE.md`): the objective progress of a seat that cannot score (61.16) is zeroed.
    pub hgate: bool,
    /// The tree kinds of the layout ([`Layout::kinds`]).
    pub kinds: usize,
}

thread_local! {
    static HGATE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// The home gate the next encoder (or reference encode) of this thread takes. The default is the env `TI4_HGATE=1` (off when unset).
pub fn set_home_gate(on: bool) {
    HGATE.with(|g| g.set(on));
}

thread_local! {
    static GATE_CTR: std::cell::Cell<[u64; 3]> = const { std::cell::Cell::new([0; 3]) };
}

/// This thread's counters since the last call: `[encodes with the gate on, of them with some seat gated, of them with the actor (block 0) gated]`.
pub fn take_gate_counters() -> [u64; 3] {
    GATE_CTR.with(std::cell::Cell::take)
}

/// The home gate in force on this thread: [`set_home_gate`], else the env `TI4_HGATE`.
#[must_use]
pub fn home_gate() -> bool {
    static ENV: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    HGATE.with(std::cell::Cell::get) || *ENV.get_or_init(|| std::env::var_os("TI4_HGATE").is_some_and(|v| v == "1"))
}

thread_local! {
    static REACH: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// The reach features (version 4) for the next default-version encoder of this thread; the default is the env `TI4_REACH=1` (off when unset).
pub fn set_reach(on: bool) {
    REACH.with(|g| g.set(on));
}

/// Whether the reach features are asked for on this thread: [`set_reach`], else the env `TI4_REACH`.
#[must_use]
pub fn reach_on() -> bool {
    static ENV: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    REACH.with(std::cell::Cell::get) || *ENV.get_or_init(|| std::env::var_os("TI4_REACH").is_some_and(|v| v == "1"))
}

/// The feature version `encode`, `Encoder::default` and the recorders write when no version is named: [`FEATURE_VERSION`] (3), or 4 with the reach flag.
#[must_use]
pub fn default_version() -> u32 {
    if reach_on() { FEATURE_VERSION_4 } else { FEATURE_VERSION }
}

/// What a [`Frame`] keeps of the map between the decisions of one table: valid while the map's systems and their adjacency
/// are the same (checked on every use).
#[derive(Default, Clone)]
pub struct MapCache {
    systems: Vec<System>,
    adjacent: Vec<ti4_engine_core::SysSet>,
    adj: Vec<Vec<usize>>,
    dist: Vec<Vec<u8>>,
    slot_of: Vec<i16>,
    /// The home slot per faction asked so far.
    homes: Vec<(Faction, Option<usize>)>,
}

impl MapCache {
    fn build(systems: Vec<System>, adjacent: Vec<ti4_engine_core::SysSet>) -> Self {
        let mut slots = systems.clone();
        slots.truncate(MAX_SYS);
        let top = slots.iter().map(|s| s.index() + 1).max().unwrap_or(0);
        let mut slot_of = vec![-1i16; top];
        for (i, s) in slots.iter().enumerate() {
            slot_of[s.index()] = i as i16;
        }
        let slot = |s: System| slot_of.get(s.index()).copied().filter(|x| *x >= 0).map(|x| x as usize);
        let n = slots.len();
        let adj: Vec<Vec<usize>> = (0..n).map(|i| adjacent[i].iter().filter_map(System::from_index).filter_map(slot).collect()).collect();
        let dist = distances(&adj);
        Self { systems, adjacent, adj, dist, slot_of, homes: Vec::new() }
    }

    fn home(&mut self, faction: Faction) -> Option<usize> {
        if let Some((_, h)) = self.homes.iter().find(|(f, _)| *f == faction) {
            return *h;
        }
        let h = self.systems.iter().take(MAX_SYS).position(|s| is_home_of(*s, Some(faction)));
        self.homes.push((faction, h));
        h
    }
}

fn is_home_of(s: System, faction: Option<Faction>) -> bool {
    s.data().planets.iter().any(|p| p.data().homeworld_of.is_some_and(|t| faction.is_some_and(|f| t.factions().contains(&f))))
}

fn distances(adj: &[Vec<usize>]) -> Vec<Vec<u8>> {
    let n = adj.len();
    let mut dist = vec![vec![u8::MAX; n]; n];
    for (from, row) in dist.iter_mut().enumerate() {
        row[from] = 0;
        let mut frontier = vec![from];
        let mut d = 0u8;
        while !frontier.is_empty() && d < 16 {
            d += 1;
            let mut next = Vec::new();
            for &i in &frontier {
                for &j in &adj[i] {
                    if row[j] == u8::MAX {
                        row[j] = d;
                        next.push(j);
                    }
                }
            }
            frontier = next;
        }
    }
    dist
}

impl Frame {
    /// The reference frame of the latest version: everything computed from `seen`, the reach by `movable_into` per system.
    #[must_use]
    pub fn new(seen: &Seen<'_>, actor: Seat) -> Self {
        Self::new_v(seen, actor, default_version())
    }

    /// [`Frame::new`] for a feature version (2 or 3).
    #[must_use]
    pub fn new_v(seen: &Seen<'_>, actor: Seat, version: u32) -> Self {
        let systems = seen.map_systems();
        let adjacent = seen.adjacent_of_each(&systems);
        let mut cache = MapCache::build(systems, adjacent);
        let mut f = Self::assemble(seen, actor, &mut cache);
        f.moves = f.systems.iter().map(|s| u16::try_from(seen.movable_into(actor, *s).len()).unwrap_or(u16::MAX)).collect();
        if version >= 3 {
            f.v3 = Some(V3Frame::new(seen, &f));
        }
        if version >= 4 {
            f.v4 = Some(V4Frame::new(seen, &f, version >= 5));
        }
        f
    }

    /// The same frame from a cache of the map, the reach counted for all systems at once (`Seen::movable_counts`).
    #[must_use]
    pub fn cached(seen: &Seen<'_>, actor: Seat, cache: &mut MapCache) -> Self {
        Self::cached_v(seen, actor, cache, default_version())
    }

    /// [`Frame::cached`] for a feature version (2 or 3).
    #[must_use]
    pub fn cached_v(seen: &Seen<'_>, actor: Seat, cache: &mut MapCache, version: u32) -> Self {
        let systems = seen.map_systems();
        let adjacent = seen.adjacent_of_each(&systems);
        if cache.systems != systems || cache.adjacent != adjacent {
            *cache = MapCache::build(systems, adjacent);
        }
        let mut f = Self::assemble(seen, actor, cache);
        // Through the thread's reach cache when it is on (the same counts: `reach_cache::movable_counts`).
        f.moves = crate::reach_cache::movable_counts(seen, actor, &f.systems);
        if version >= 3 {
            f.v3 = Some(V3Frame::new(seen, &f));
        }
        if version >= 4 {
            f.v4 = Some(V4Frame::new(seen, &f, version >= 5));
        }
        f
    }

    fn assemble(seen: &Seen<'_>, actor: Seat, cache: &mut MapCache) -> Self {
        let seats = relative_seats(seen, actor);
        let board = filter::Board::of_map(seen, actor, cache.systems.clone(), cache.adjacent.clone());
        let mut systems = cache.systems.clone();
        systems.truncate(MAX_SYS);
        let homes = seats.iter().map(|seat| seen.seat(*seat).map(|v| v.faction).and_then(|f| cache.home(f))).collect();
        Self { actor, seats, systems, homes, dist: cache.dist.clone(), adj: cache.adj.clone(), board, moves: Vec::new(), slot_of: cache.slot_of.clone(), v3: None, v4: None, hgate: home_gate(), kinds: BASE_KINDS }
    }

    /// The widths of this frame's version.
    #[must_use]
    pub fn layout(&self) -> Layout {
        let v = if let Some(v4) = &self.v4 { if v4.is_full() { 5 } else { 4 } } else if self.v3.is_some() { 3 } else { 2 };
        Layout::with_kinds(v, self.kinds).expect("a known version")
    }

    /// The block of a seat (0 = the actor); `None` for a seat not at the table.
    #[must_use]
    pub fn rel(&self, seat: Seat) -> Option<usize> {
        self.seats.iter().position(|s| *s == seat).filter(|r| *r < SEATS)
    }

    #[must_use]
    pub fn slot(&self, system: System) -> Option<usize> {
        self.slot_of.get(system.index()).copied().filter(|x| *x >= 0).map(|x| x as usize)
    }

    /// Whether some ship of the actor can move into `system` (0 off the map).
    #[must_use]
    pub fn movable(&self, system: System) -> bool {
        self.slot(system).and_then(|i| self.moves.get(i)).is_some_and(|n| *n > 0)
    }
}

fn mecatol(system: System) -> bool {
    system.data().planets.contains(&Planet::MecatolRex)
}

/// Write the system token of `system` (or an empty slot).
fn system_block(s: &mut impl Sink, seen: &Seen<'_>, f: &Frame, slot: usize, system: Option<System>, onboard: &mut [[u32; 11]; SEATS], acc: &mut Acc) {
    let Some(system) = system else {
        for _ in 0..f.layout().fs {
            s.put(0.0, &|| "empty".into());
        }
        return;
    };
    s.put(1.0, &|| "present".into());
    let view = seen.system(system);
    let planets = view.planets();
    // Units per seat block.
    let mut space = [[0u32; 11]; SEATS];
    let mut ground = [[0u32; 4]; SEATS];
    let mut damaged = [0u32; SEATS];
    let mut count = |p: &Piece, on_planet: bool, space: &mut [[u32; 11]; SEATS], ground: &mut [[u32; 4]; SEATS]| {
        if let Some(r) = f.rel(p.owner()) {
            let base = p.kind().data().base_type as usize;
            onboard[r][base] += 1;
            if on_planet {
                if let Some(g) = GROUND.iter().position(|x| *x as usize == base) {
                    ground[r][g] += 1;
                }
            } else {
                space[r][base] += 1;
            }
            damaged[r] += u32::from(p.sustained());
        }
    };
    for p in view.units() {
        count(p, false, &mut space, &mut ground);
    }
    for planet in planets.as_slice() {
        for p in view.planet(*planet).units {
            count(p, true, &mut space, &mut ground);
        }
    }
    for r in 0..SEATS {
        for (i, base) in BASES.iter().enumerate() {
            s.put(space[r][i] as f32 / 4.0, &|| format!("p{r}_space_{base:?}"));
        }
        for (i, base) in GROUND.iter().enumerate() {
            s.put(ground[r][i] as f32 / 4.0, &|| format!("p{r}_ground_{base:?}"));
        }
        s.put(damaged[r] as f32 / 2.0, &|| format!("p{r}_damaged"));
        s.put(b(f.seats.get(r).is_some_and(|seat| view.has_token(*seat))), &|| format!("p{r}_token"));
    }
    // Planets.
    let (mut res, mut inf) = (0u32, 0u32);
    let mut ctl = [[0u32; 3]; SEATS];
    let (mut free, mut my_exhausted) = (0u32, 0u32);
    let mut traits = [0u32; 3];
    let (mut skip, mut legendary) = (false, false);
    for planet in planets.as_slice() {
        let d = planet.data();
        let pv = view.planet(*planet);
        res += u32::from(d.resources);
        inf += u32::from(d.influence);
        match pv.control.and_then(|c| f.rel(c)) {
            Some(r) => {
                ctl[r][0] += 1;
                ctl[r][1] += u32::from(d.resources);
                ctl[r][2] += u32::from(d.influence);
                if r == 0 && pv.exhausted {
                    my_exhausted += 1;
                }
            }
            None => free += u32::from(pv.control.is_none()),
        }
        for (i, t) in [PlanetTrait::Cultural, PlanetTrait::Hazardous, PlanetTrait::Industrial].iter().enumerate() {
            traits[i] += u32::from(d.traits.contains(t));
        }
        skip |= !d.specialties.is_empty();
        legendary |= d.legendary;
    }
    s.put(planets.len() as f32 / 3.0, &|| "planets".into());
    s.put(res as f32 / 6.0, &|| "resources".into());
    s.put(inf as f32 / 6.0, &|| "influence".into());
    for (r, c) in ctl.iter().enumerate() {
        s.put(c[0] as f32 / 3.0, &|| format!("p{r}_planets"));
        s.put(c[1] as f32 / 6.0, &|| format!("p{r}_resources"));
        s.put(c[2] as f32 / 6.0, &|| format!("p{r}_influence"));
    }
    s.put(free as f32 / 3.0, &|| "uncontrolled".into());
    s.put(my_exhausted as f32 / 3.0, &|| "my_exhausted".into());
    for (i, t) in ["cultural", "hazardous", "industrial"].iter().enumerate() {
        s.put(traits[i] as f32 / 3.0, &|| format!("trait_{t}"));
    }
    s.put(b(skip), &|| "tech_skip".into());
    s.put(b(legendary), &|| "legendary".into());
    // The tile.
    let data = system.data();
    s.put(data.wormholes.len() as f32 / 2.0, &|| "wormholes".into());
    s.put(b(data.anomalies.asteroid_field), &|| "asteroid_field".into());
    s.put(b(data.anomalies.gravity_rift), &|| "gravity_rift".into());
    s.put(b(data.anomalies.nebula), &|| "nebula".into());
    s.put(b(data.anomalies.supernova), &|| "supernova".into());
    s.put(b(data.hyperlane), &|| "hyperlane".into());
    let is_mecatol = mecatol(system);
    s.put(b(is_mecatol), &|| "mecatol".into());
    s.put(b(is_mecatol && !seen.custodians_removed()), &|| "custodians".into());
    for r in 0..SEATS {
        s.put(b(f.homes.get(r).copied().flatten() == Some(slot)), &|| format!("home_of_p{r}"));
    }
    for r in 0..SEATS {
        let d = f.homes.get(r).copied().flatten().and_then(|h| f.dist.get(h).and_then(|row| row.get(slot)).copied()).unwrap_or(u8::MAX);
        s.put(if d == u8::MAX { 1.0 } else { f32::from(d.min(8)) / 8.0 }, &|| format!("dist_home_p{r}"));
    }
    // The actor's reach and the filter's reasons.
    let movable = f.moves.get(slot).copied().unwrap_or(0);
    s.put(f32::from(movable) / 8.0, &|| "my_movable".into());
    let why = f.board.reasons_moving(system, movable > 0);
    s.put(b(why & filter::MOVE != 0), &|| "can_move_in".into());
    s.put(b(why & filter::PRODUCE != 0), &|| "can_produce".into());
    s.put(b(why & filter::SHOOT != 0), &|| "can_shoot".into());
    s.put(b(seen.active_system() == Some(system)), &|| "active".into());
    if let Some(v) = &f.v3 {
        v3::system_extras(s, seen, f, v, slot, system, acc);
        if let Some(v4) = f.v4.as_ref().filter(|v| v.is_full()) {
            v4::system_extras(s, v4, slot);
        }
    }
}

fn seat_block(s: &mut impl Sink, seen: &Seen<'_>, f: &Frame, r: usize, onboard: &[u32; 11], acc: &Acc) {
    let Some(v) = f.seats.get(r).and_then(|seat| seen.seat(*seat)) else {
        for _ in 0..f.layout().fp {
            s.put(0.0, &|| format!("empty_p{r}"));
        }
        return;
    };
    let other = !FACTIONS.contains(&v.faction);
    for fac in FACTIONS {
        s.put(b(v.faction == fac), &|| format!("faction_{fac:?}"));
    }
    s.put(b(other), &|| "faction_other".into());
    s.put(v.victory_points as f32 / 10.0, &|| "vp".into());
    s.put(v.trade_goods as f32 / 10.0, &|| "trade_goods".into());
    s.put(v.commodities as f32 / 4.0, &|| "commodities".into());
    s.put(v.tactic_tokens as f32 / 8.0, &|| "tactic_tokens".into());
    s.put(v.fleet_tokens as f32 / 8.0, &|| "fleet_tokens".into());
    s.put(v.strategic_tokens as f32 / 8.0, &|| "strategy_tokens".into());
    s.put(v.action_cards_held as f32 / 7.0, &|| "action_cards_held".into());
    s.put(v.secret_objectives_held as f32 / 3.0, &|| "secrets_held".into());
    s.put(b(v.passed), &|| "passed".into());
    s.put(b(seen.speaker() == v.seat), &|| "speaker".into());
    s.put(b(seen.active() == Some(v.seat)), &|| "active".into());
    let order = seen.initiative_order();
    let rank = order.as_slice().iter().position(|x| *x == v.seat);
    s.put(rank.map_or(1.0, |i| i as f32 / 8.0), &|| "initiative_rank".into());
    for i in 1..=8u8 {
        let held = v.strategy_cards.iter().any(|c| c.data().initiative == i);
        s.put(b(held), &|| format!("holds_card_{i}"));
    }
    for i in 1..=8u8 {
        let used = v.strategy_cards.iter().any(|c| c.data().initiative == i && v.exhausted_strategy_cards.contains(*c));
        s.put(b(used), &|| format!("used_card_{i}"));
    }
    for t in TECH_TYPES {
        let n = v.technologies.iter().filter(|x| x.data().types.contains(&t)).count();
        s.put(n as f32 / 6.0, &|| format!("techs_{t:?}"));
    }
    for t in Technology::ALL {
        s.put(b(v.technologies.contains(t)), &|| format!("tech_{t:?}"));
    }
    let planets = seen.controlled_planets(v.seat);
    let (mut res, mut inf) = (0u32, 0u32);
    for (_, p) in planets.as_slice() {
        res += u32::from(p.data().resources);
        inf += u32::from(p.data().influence);
    }
    s.put(planets.len() as f32 / 10.0, &|| "planets".into());
    s.put(res as f32 / 20.0, &|| "resources".into());
    s.put(inf as f32 / 20.0, &|| "influence".into());
    for (i, base) in BASES.iter().enumerate() {
        s.put(onboard[i] as f32 / 10.0, &|| format!("on_board_{base:?}"));
    }
    s.put(v.relics.len() as f32 / 2.0, &|| "relics".into());
    s.put(v.exploration_cards.len() as f32 / 3.0, &|| "exploration_cards".into());
    if f.v3.is_some() {
        v3::seat_extras(s, seen, f, r, &v, acc);
        if let Some(v4) = &f.v4 {
            v4::seat_extras(s, v4, f, r, seen);
        }
    }
}

/// One objective slot: `(objective, mine-secret)`.
fn objective_block(s: &mut impl Sink, seen: &Seen<'_>, f: &Frame, obj: Option<ObjectiveRef>, progress: &[Vec<Progress>]) {
    let Some(o) = obj else {
        for _ in 0..f.layout().fo {
            s.put(0.0, &|| "empty".into());
        }
        return;
    };
    let (public, stage, vp) = match o {
        ObjectiveRef::Public(p) => (true, p.data().points, p.data().points),
        ObjectiveRef::Secret(_) => (false, 0, 1),
    };
    s.put(1.0, &|| "present".into());
    s.put(b(public), &|| "public".into());
    s.put(b(!public), &|| "secret".into());
    s.put(b(stage == 1), &|| "stage_1".into());
    s.put(b(stage == 2), &|| "stage_2".into());
    s.put(f32::from(vp) / 3.0, &|| "vp".into());
    for r in 0..SEATS {
        let scored = f.seats.get(r).is_some_and(|seat| {
            let set = seen.scored_by(*seat);
            match o {
                ObjectiveRef::Public(p) => set.public.contains(p),
                ObjectiveRef::Secret(x) => set.secret.contains(x),
            }
        });
        s.put(b(scored), &|| format!("scored_p{r}"));
    }
    for r in 0..SEATS {
        let row = progress.get(r).and_then(|rows| rows.iter().find(|x| x.objective == o));
        s.put(row.map_or(0.0, |x| x.ratio), &|| format!("progress_p{r}"));
        s.put(b(row.is_some_and(|x| x.satisfied)), &|| format!("satisfied_p{r}"));
    }
    if f.v3.is_some() {
        v3::objective_extras(s, o, progress);
    }
}

fn global_block(s: &mut impl Sink, seen: &Seen<'_>, f: Option<&Frame>, choice: &Choice) {
    s.put(seen.round() as f32 / 10.0, &|| "round".into());
    for ph in [Phase::Strategy, Phase::Action, Phase::Status, Phase::Agenda] {
        s.put(b(seen.phase() == ph), &|| format!("phase_{ph:?}"));
    }
    s.put(b(seen.custodians_removed()), &|| "custodians_removed".into());
    s.put(seen.revealed_objectives().len() as f32 / 10.0, &|| "revealed_objectives".into());
    // The kind of the ask as the layout knows it (no thread scope: the encoding describes the ask). A kind beyond the layout's is a
    // delegated ask, as for the nets before it.
    let kinds = f.map_or(BASE_KINDS, |f| f.kinds);
    let tk = kind::choice_tree_kind(choice).filter(|k| k.index() < kinds);
    for k in &TreeKind::ALL[..BASE_KINDS] {
        s.put(b(tk == Some(*k)), &|| format!("ask_{}", k.name()));
    }
    s.put(b(tk.is_none()), &|| "ask_delegated".into());
    s.put((choice.opts.len() as f32).ln_1p() / 4.0, &|| "log_options".into());
    s.put(b(seen.active() == Some(choice.actor)), &|| "actor_is_active".into());
    if let Some(f) = f.filter(|f| f.v3.is_some()) {
        v3::global_extras(s, seen, f);
        if f.v4.is_some() {
            v4::global_extras(s);
        }
    }
    for k in &TreeKind::ALL[BASE_KINDS..kinds] {
        s.put(b(tk == Some(*k)), &|| format!("ask_{}", k.name()));
    }
}

#[allow(clippy::too_many_arguments)]
fn option_block(s: &mut impl Sink, seen: &Seen<'_>, f: &Frame, ask: &Ask, full: Option<TreeKind>, o: &Opt, keep: bool, why: u8, ptr: &mut [i16; PTRS], objs: &[ObjectiveRef], look: [f32; LOOK_COLS]) {
    s.put(b(o.is_decline()), &|| "decline".into());
    s.put(b(matches!(o, Opt::Done)), &|| "done".into());
    s.put(b(keep), &|| "kept".into());
    s.put(b(why & filter::MOVE != 0), &|| "why_move".into());
    s.put(b(why & filter::PRODUCE != 0), &|| "why_produce".into());
    s.put(b(why & filter::SHOOT != 0), &|| "why_shoot".into());
    // A question of a new kind under a layout that knows it (docs/MCTS_NEWKINDS.md): its options also name their systems and planets.
    let nk = f.kinds > BASE_KINDS && full.is_some_and(|k| k.is_new() && k.index() < f.kinds);
    // Rules version 37 (docs/MCTS_SABOTAGE2.md): a cancel of the window of a played card's announcement (the Sabotage slot, Instinct
    // Training, the Watcher) describes the card's declarations in the generic columns: the system pointer, the planet columns, the seat,
    // unit and count of the new-kind columns, `nk_action_card`, the card in the entity pointer. Nothing below 37 (nothing declared).
    let decl = if nk && full == Some(TreeKind::Window) { declared_of(seen, ask, o) } else { None };
    // The system the option is about.
    let system = match o {
        _ if decl.as_ref().is_some_and(|a| a.declared.system.or_else(|| a.declared.planet.and_then(|p| p.data().system)).is_some()) => {
            decl.as_ref().and_then(|a| a.declared.system.or_else(|| a.declared.planet.and_then(|p| p.data().system)))
        }
        Opt::Tactical(tactical::Opt::Move { origin, .. }) => Some(*origin),
        _ if nk => filter::system_of(o).or_else(|| nk_system(o)),
        _ => filter::system_of(o),
    };
    let slot = system.and_then(|x| f.slot(x));
    ptr[0] = slot.map_or(-1, |x| x as i16);
    s.put(b(slot.is_some()), &|| "has_system".into());
    // Movement.
    let mv = match o {
        Opt::Tactical(tactical::Opt::Move { kind, damaged, capacity, gd, ionian, route, .. }) => Some((*kind, *damaged, *capacity, *gd, *ionian, *route)),
        _ => None,
    };
    s.put(mv.map_or(0.0, |m| f32::from(m.2.max(0)) / 6.0), &|| "move_capacity".into());
    s.put(b(mv.is_some_and(|m| m.1)), &|| "move_damaged".into());
    s.put(b(mv.is_some_and(|m| m.3)), &|| "move_gravity_drive".into());
    s.put(b(mv.is_some_and(|m| m.4)), &|| "move_ionian".into());
    s.put(b(mv.is_some_and(|m| m.5 > 0)), &|| "move_route".into());
    for base in BASES {
        s.put(b(mv.is_some_and(|m| m.0.data().base_type == base)), &|| format!("move_{base:?}"));
    }
    s.put(mv.map_or(0.0, |m| f32::from(m.0.data().movement.unwrap_or(0)) / 4.0), &|| "move_value".into());
    if let Some(m) = mv {
        ptr[2] = m.0.index() as i16;
    }
    // The action menu and the closing menu.
    let t = match o {
        Opt::Turn(t) => Some(*t),
        _ => None,
    };
    let is = |p: fn(&turn::Opt) -> bool| b(t.as_ref().is_some_and(p));
    s.put(is(|t| matches!(t, turn::Opt::Pass)), &|| "turn_pass".into());
    s.put(is(|t| matches!(t, turn::Opt::Tactical)), &|| "turn_tactical".into());
    s.put(is(|t| matches!(t, turn::Opt::Strategic { .. })), &|| "turn_strategic".into());
    s.put(is(|t| matches!(t, turn::Opt::EndTurn)), &|| "turn_end".into());
    s.put(is(|t| matches!(t, turn::Opt::Leader(_) | turn::Opt::Borrowed(_))), &|| "turn_leader".into());
    s.put(is(|t| matches!(t, turn::Opt::Tech(_))), &|| "turn_tech".into());
    s.put(is(|t| matches!(t, turn::Opt::UseRelic(_) | turn::Opt::Purge(_) | turn::Opt::Device(_))), &|| "turn_relic".into());
    s.put(is(|t| matches!(t, turn::Opt::Play { .. } | turn::Opt::Salvaged(_))), &|| "turn_action_card".into());
    s.put(is(|t| matches!(t, turn::Opt::Open { .. })), &|| "turn_trade".into());
    s.put(is(|t| matches!(t, turn::Opt::Faction(_))), &|| "turn_faction".into());
    s.put(is(|t| matches!(t, turn::Opt::Lent(_) | turn::Opt::Token(_))), &|| "turn_other".into());
    let card = match o {
        Opt::Turn(turn::Opt::Strategic { card, .. }) | Opt::Strategy(strategy::Opt::Card(card)) => Some(*card),
        _ => None,
    };
    s.put(card.map_or(0.0, |c| f32::from(c.data().initiative) / 8.0), &|| "card_initiative".into());
    if let Some(c) = card {
        ptr[2] = c.index() as i16;
    }
    // The draft.
    let drafted = matches!(o, Opt::Strategy(strategy::Opt::Card(_)));
    s.put(b(drafted), &|| "draft_card".into());
    s.put(card.filter(|_| drafted).map_or(0.0, |c| seen.strategy_card_goods(c) as f32 / 3.0), &|| "draft_card_goods".into());
    // Scoring.
    let scored = match o {
        Opt::Objectives(objectives::Opt::Score(r)) => Some(*r),
        Opt::Strategy(strategy::Opt::Objective(p)) => Some(ObjectiveRef::Public(*p)),
        _ => None,
    };
    if let Some(r) = scored {
        ptr[1] = objs.iter().position(|x| *x == r).map_or(-1, |i| i as i16);
    }
    s.put(b(scored.is_some()), &|| "score".into());
    s.put(scored.map_or(0.0, |r| match r {
        ObjectiveRef::Public(p) => f32::from(p.data().points) / 3.0,
        ObjectiveRef::Secret(_) => 1.0 / 3.0,
    }), &|| "score_vp".into());
    let declared_planet = decl.as_ref().and_then(|a| {
        let planet = a.declared.planet?;
        Some(Opt::Cards(cards::Opt::Spot(a.declared.system.or(planet.data().system)?, planet)))
    });
    planet_cols(s, seen, f, declared_planet.as_ref().unwrap_or(o), ptr, nk);
    agent_cols(s, seen, f, o);
    secondary_cols(s, seen, f, ask, o);
    research_cols(s, o);
    if f.kinds > BASE_KINDS {
        nk_cols(s, f, ask, o, nk, decl.as_ref());
    }
    if let Some(a) = &decl {
        ptr[2] = a.card.index() as i16;
    }
    if f.kinds > KINDS_18 {
        s.put(look[0], &|| "look_follow".into());
        s.put(look[1], &|| "look_targets".into());
        s.put(look[2], &|| "look_best".into());
        // The pair part: zero here; `fuse_rows` fills it on a fused node's pair rows (the names are set by `column_names_vk`).
        for i in 0..PAIR_COLS {
            s.put(0.0, &|| format!("pair_{i}"));
        }
    }
    if f.kinds > KINDS_21 {
        ts_cols(s, seen, f, o, full == Some(TreeKind::TokenSplit));
    }
}

/// The pools a token-split option leaves (`None`: not a token allocation): a redistribution's final split, or the pools now plus a gain
/// split (the second value: a gain).
#[must_use]
pub fn token_split_after(seen: &Seen<'_>, actor: Seat, o: &Opt) -> Option<([i32; 3], bool)> {
    let now = token_pools(seen, actor);
    match o {
        Opt::Strategy(strategy::Opt::Split { tactic, fleet, strategic }) => Some(([i32::from(*tactic), i32::from(*fleet), i32::from(*strategic)], false)),
        Opt::Strategy(strategy::Opt::Gain { tactic, fleet, strategic }) => Some(([now[0] + i32::from(*tactic), now[1] + i32::from(*fleet), now[2] + i32::from(*strategic)], true)),
        _ => None,
    }
}

/// The seat's pools now: tactic, fleet, strategy.
#[must_use]
pub fn token_pools(seen: &Seen<'_>, seat: Seat) -> [i32; 3] {
    seen.seat(seat).map_or([0; 3], |v| [v.tactic_tokens, v.fleet_tokens, v.strategic_tokens])
}

/// The most supply-counting ships of the seat in one system (what the fleet pool must cover).
#[must_use]
pub fn max_supply(seen: &Seen<'_>, f: &Frame, seat: Seat) -> i32 {
    f.systems.iter().map(|x| seen.system(*x).units().iter().filter(|p| p.owner() == seat && ti4_engine_core::query::fleet::counts_against_supply(p.kind())).count()).max().unwrap_or(0) as i32
}

/// [`max_supply`] over every system of the map (no frame).
#[must_use]
pub fn max_supply_seen(seen: &Seen<'_>, seat: Seat) -> i32 {
    ti4_engine_core::generated::System::ALL
        .iter()
        .map(|x| seen.system(*x).units().iter().filter(|p| p.owner() == seat && ti4_engine_core::query::fleet::counts_against_supply(p.kind())).count())
        .max()
        .unwrap_or(0) as i32
}

/// [`TS_COLS`] columns, zero unless `ts` (an option of a token-split question).
fn ts_cols(s: &mut impl Sink, seen: &Seen<'_>, f: &Frame, o: &Opt, ts: bool) {
    let after = if ts { token_split_after(seen, f.actor, o) } else { None };
    let now = token_pools(seen, f.actor);
    let pools = after.map_or([0; 3], |a| a.0);
    for (i, name) in ["tactic", "fleet", "strategy"].into_iter().enumerate() {
        s.put(if after.is_some() { pools[i] as f32 / 8.0 } else { 0.0 }, &|| format!("ts_{name}"));
    }
    for (i, name) in ["tactic", "fleet", "strategy"].into_iter().enumerate() {
        s.put(if after.is_some() { (pools[i] - now[i]) as f32 / 4.0 } else { 0.0 }, &|| format!("ts_delta_{name}"));
    }
    s.put(if after.is_some() { (pools[1] - max_supply(seen, f, f.actor)) as f32 / 4.0 } else { 0.0 }, &|| "ts_supply_headroom".into());
    s.put(if after.is_some() { pools.iter().sum::<i32>() as f32 / 16.0 } else { 0.0 }, &|| "ts_sheet".into());
    let spent = if after.is_some() { f.systems.iter().filter(|x| seen.system(**x).tokens().contains(f.actor)).count() } else { 0 };
    s.put(spent as f32 / 8.0, &|| "ts_spent".into());
    s.put(b(after.is_some_and(|a| a.1)), &|| "ts_gain".into());
}

/// The played card and its declarations a cancel option of its announcement's window describes (`ask` the window of `ACTION_CARD_PLAYED`,
/// `o` one of its abilities: the Sabotage slot, Instinct Training, the Watcher); `None` below rules 37 or when nothing was declared.
#[must_use]
pub fn declared_of(seen: &Seen<'_>, ask: &Ask, o: &Opt) -> Option<Announced> {
    use ti4_engine_core::choice::reaction;
    let window = matches!(ask, Ask::Reaction(reaction::Ask::Window { event: ti4_engine_core::state::EventKind::ActionCardPlayed, .. }));
    (window && matches!(o, Opt::Reaction(reaction::Opt::Ability(_)))).then(|| seen.announced()).flatten()
}

/// The planet an option names, of any question (the look-ahead's best-target score, `ti4_mcts::fuse::lookahead`).
#[must_use]
pub fn named_planet(o: &Opt) -> Option<Planet> {
    match o {
        Opt::Cards(cards::Opt::Spot(_, planet) | cards::Opt::Troop { planet, .. })
        | Opt::Legendary(legendary::Opt::Take(_, planet) | legendary::Opt::OnPlanet(planet, _))
        | Opt::Strategy(strategy::Opt::Infantry { planet: Some(planet), .. } | strategy::Opt::Annex(_, planet) | strategy::Opt::Structure { planet, .. } | strategy::Opt::Ready(planet, _))
        | Opt::Relic(relic::Opt::Planet(planet, _) | relic::Opt::Destroy(planet, _) | relic::Opt::Attach(planet, _))
        | Opt::Leaders(leaders::Opt::Planet(planet, _) | leaders::Opt::HeroPlanet(planet, _) | leaders::Opt::Devour(_, planet) | leaders::Opt::YinSpot(_, planet)) => Some(*planet),
        _ => None,
    }
}

/// The system an option of a new kind names beyond [`filter::system_of`] (retreats, card and legendary targets).
fn nk_system(o: &Opt) -> Option<System> {
    match o {
        Opt::Combat(combat::Opt::RetreatTo { system, .. } | combat::Opt::Withdraw { system, .. })
        | Opt::Cards(cards::Opt::System(system) | cards::Opt::Ship { system, .. })
        | Opt::Legendary(legendary::Opt::InSystem(system) | legendary::Opt::Ship(_, system))
        | Opt::Leaders(leaders::Opt::System(system)) => Some(*system),
        _ => None,
    }
}

/// [`NK_COLS`] columns (docs/MCTS_NEWKINDS.md), zero unless `nk`: the seat an option names (relative one-hot), its technology (colour,
/// prerequisites; for Rin's swap also the held technology's prerequisites), its unit (base type one-hot, whether the actor's), a count
/// (ships already in a retreat's system, a number), an action card, a yes answer, Doctor Sucaban's exhaust and whether the actor is the
/// researcher.
fn nk_cols(s: &mut impl Sink, f: &Frame, ask: &Ask, o: &Opt, nk: bool, decl: Option<&Announced>) {
    let seat = if let Some(a) = decl {
        a.declared.target
    } else if nk {
        match o {
            Opt::Cards(cards::Opt::Seat(x) | cards::Opt::Steal { from: x, .. } | cards::Opt::Perform { holder: Some(x), .. })
            | Opt::Relic(relic::Opt::Builder(x)) => Some(*x),
            _ => None,
        }
    } else {
        None
    };
    let r = seat.and_then(|x| f.rel(x));
    for i in 0..SEATS {
        s.put(b(r == Some(i)), &|| format!("nk_seat_r{i}"));
    }
    let tech = if nk {
        match o {
            Opt::Cards(cards::Opt::Tech(t) | cards::Opt::Steal { tech: t, .. }) | Opt::Leaders(leaders::Opt::Trade(t)) | Opt::Relic(relic::Opt::Tech(t)) => Some(*t),
            _ => None,
        }
    } else {
        None
    };
    let pre = |t: Technology| {
        let p = t.data().prerequisites;
        (u32::from(p.blue) + u32::from(p.green) + u32::from(p.red) + u32::from(p.yellow)) as f32 / 3.0
    };
    s.put(b(tech.is_some()), &|| "nk_tech".into());
    for t in TECH_TYPES {
        s.put(b(tech.is_some_and(|x| x.data().types.contains(&t))), &|| format!("nk_tech_{t:?}"));
    }
    s.put(tech.map_or(0.0, pre), &|| "nk_tech_prerequisites".into());
    let held = match ask {
        Ask::Leaders(leaders::Ask::JolnarSwap { held }) if nk => Some(*held),
        _ => None,
    };
    s.put(held.map_or(0.0, pre), &|| "nk_held_prerequisites".into());
    let (unit, mine) = if let Some(a) = decl {
        a.declared.units.as_slice().first().map_or((None, None), |t| (Some(t.unit), Some(t.owner == f.actor)))
    } else if nk {
        match o {
            Opt::Cards(cards::Opt::Ship { kind, owner, .. }) => (Some(*kind), Some(*owner == f.actor)),
            Opt::Cards(cards::Opt::Troop { kind, .. } | cards::Opt::Kind(kind)) | Opt::Legendary(legendary::Opt::Ship(kind, _)) => (Some(*kind), None),
            _ => (None, None),
        }
    } else {
        (None, None)
    };
    for base in BASES {
        s.put(b(unit.is_some_and(|u| u.data().base_type == base)), &|| format!("nk_unit_{base:?}"));
    }
    s.put(b(mine == Some(true)), &|| "nk_unit_mine".into());
    let count = if let Some(a) = decl {
        a.declared.units.as_slice().iter().map(|t| t.count).sum::<u32>() as f32 / 4.0
    } else if nk {
        match o {
            Opt::Combat(combat::Opt::RetreatTo { there, .. } | combat::Opt::Withdraw { there, .. }) => f32::from(*there) / 4.0,
            Opt::Cards(cards::Opt::Count(n)) => f32::from(*n) / 4.0,
            _ => 0.0,
        }
    } else {
        0.0
    };
    s.put(count, &|| "nk_count".into());
    let card = decl.is_some() || nk && matches!(o, Opt::Cards(cards::Opt::Card(_)) | Opt::Relic(relic::Opt::Take(..)) | Opt::Legendary(legendary::Opt::Salvage(_)));
    s.put(b(card), &|| "nk_action_card".into());
    let yes = nk && matches!(o, Opt::Cards(cards::Opt::Answer(true)) | Opt::Relic(relic::Opt::Purge) | Opt::Strategy(strategy::Opt::Exhaust));
    s.put(b(yes), &|| "nk_yes".into());
    s.put(b(nk && matches!(o, Opt::Strategy(strategy::Opt::Exhaust))), &|| "nk_sucaban_exhaust".into());
    let researcher = match ask {
        Ask::Strategy(strategy::Ask::SucabanOffer { researcher, .. }) if nk => Some(*researcher == f.actor),
        Ask::Strategy(strategy::Ask::SucabanTrade) if nk => Some(true),
        _ => None,
    };
    s.put(b(researcher == Some(true)), &|| "nk_researcher_self".into());
}

/// The actor's ready resources and influence, and the resources + influence of its exhausted planets.
fn spend_of(seen: &Seen<'_>, actor: Seat) -> (u32, u32, u32) {
    let (mut res, mut inf, mut exhausted) = (0u32, 0u32, 0u32);
    for (_, p) in seen.controlled_planets(actor).as_slice() {
        let d = p.data();
        if seen.planet_is_ready(*p) {
            res += u32::from(d.resources);
            inf += u32::from(d.influence);
        } else {
            exhausted += u32::from(d.resources) + u32::from(d.influence);
        }
    }
    (res, inf, exhausted)
}

/// [`SECONDARY_COLS`] columns on the answers of a follow question (`Strategy(Follow)`, `Strategy(CrisisPact)`): which answer (follow, skip,
/// a token-free waiver or another way), the card (initiative one-hot), whether following costs a strategy token, the tokens left after it,
/// what the actor can spend (ready resources, influence) and the worth of its exhausted planets (Diplomacy's readying).
fn secondary_cols(s: &mut impl Sink, seen: &Seen<'_>, f: &Frame, ask: &Ask, o: &Opt) {
    let (card, costs) = match ask {
        Ask::Strategy(strategy::Ask::Follow { card, costs_token, .. }) => (Some(*card), *costs_token),
        Ask::Strategy(strategy::Ask::CrisisPact { card }) => (Some(*card), false),
        _ => (None, false),
    };
    let on = card.is_some();
    let follow = on && matches!(o, Opt::Strategy(strategy::Opt::Follow));
    let skip = on && matches!(o, Opt::Strategy(strategy::Opt::Skip));
    let other = on && !follow && !skip && !o.is_decline();
    let tokens = seen.seat(f.actor).map_or(0, |v| v.strategic_tokens);
    let after = if follow && costs { tokens.saturating_sub(1) } else { tokens };
    let (res, inf, exhausted) = if on { spend_of(seen, f.actor) } else { (0, 0, 0) };
    s.put(b(follow), &|| "follow_yes".into());
    s.put(b(skip || (on && o.is_decline())), &|| "follow_skip".into());
    s.put(b(other), &|| "follow_other".into());
    s.put(b(on && costs), &|| "follow_costs_token".into());
    s.put(if on { after as f32 / 4.0 } else { 0.0 }, &|| "follow_tokens_after".into());
    s.put(res as f32 / 10.0, &|| "follow_ready_resources".into());
    s.put(inf as f32 / 10.0, &|| "follow_ready_influence".into());
    s.put(exhausted as f32 / 10.0, &|| "follow_exhausted_worth".into());
    for i in 1..=8u8 {
        s.put(b(card.is_some_and(|c| c.data().initiative == i)), &|| format!("follow_card_{i}"));
    }
}

/// [`RESEARCH_COLS`] columns: a research option's technology (colour one-hot, unit upgrade, prerequisite count) and a structure placement
/// (PDS or space dock; its planet is in the planet columns).
fn research_cols(s: &mut impl Sink, o: &Opt) {
    let tech = match o {
        Opt::Strategy(strategy::Opt::Research(t)) => Some(*t),
        _ => None,
    };
    s.put(b(tech.is_some()), &|| "research".into());
    for t in TECH_TYPES {
        s.put(b(tech.is_some_and(|x| x.data().types.contains(&t))), &|| format!("research_{t:?}"));
    }
    let pre = tech.map_or(0u32, |t| {
        let p = t.data().prerequisites;
        u32::from(p.blue) + u32::from(p.green) + u32::from(p.red) + u32::from(p.yellow)
    });
    s.put(pre as f32 / 3.0, &|| "research_prerequisites".into());
    let structure = match o {
        Opt::Strategy(strategy::Opt::Structure { pds, .. }) => Some(*pds),
        _ => None,
    };
    s.put(b(structure.is_some()), &|| "structure".into());
    s.put(b(structure == Some(true)), &|| "structure_pds".into());
}

/// The planet an option names and its system: Peace Accords' `Annex`, a leader's `Planet` (Ggrocuto Rinn's ready question); with `nk`
/// (a question of a new kind, docs/MCTS_NEWKINDS.md) also the planets of card, legendary, relic and Doctor Sucaban options.
fn option_planet(f: &Frame, o: &Opt, nk: bool) -> Option<(Option<System>, Planet)> {
    let on_map = |planet: &Planet| f.systems.iter().copied().find(|x| x.data().planets.contains(planet));
    if nk {
        let named = match o {
            Opt::Cards(cards::Opt::Spot(system, planet) | cards::Opt::Troop { system, planet, .. })
            | Opt::Legendary(legendary::Opt::Take(system, planet))
            | Opt::Strategy(strategy::Opt::Infantry { system, planet: Some(planet) }) => Some((Some(*system), *planet)),
            Opt::Legendary(legendary::Opt::OnPlanet(planet, at)) => Some((at.0.or_else(|| on_map(planet)), *planet)),
            Opt::Relic(relic::Opt::Planet(planet, shown) | relic::Opt::Destroy(planet, shown) | relic::Opt::Attach(planet, shown)) => {
                Some((shown.system.or_else(|| on_map(planet)), *planet))
            }
            _ => None,
        };
        if named.is_some() {
            return named;
        }
    }
    match o {
        Opt::Strategy(strategy::Opt::Annex(system, planet) | strategy::Opt::Structure { system, planet, .. }) => Some((Some(*system), *planet)),
        Opt::Leaders(leaders::Opt::Planet(planet, shown)) => {
            Some((shown.system.or_else(|| f.systems.iter().copied().find(|x| x.data().planets.contains(planet))), *planet))
        }
        _ => None,
    }
}

/// [`PLANET_COLS`] columns: the named planet's printed worth, its controller, whether it is exhausted, the ground forces on it; and the
/// answers of the removal question. The planet's system becomes the option's system pointer.
fn planet_cols(s: &mut impl Sink, seen: &Seen<'_>, f: &Frame, o: &Opt, ptr: &mut [i16; PTRS], nk: bool) {
    let named = option_planet(f, o, nk);
    if let Some(slot) = named.and_then(|(system, _)| system).and_then(|x| f.slot(x)) {
        ptr[0] = slot as i16;
    }
    let d = named.map(|(_, p)| p.data());
    let view = named.and_then(|(system, p)| system.map(|x| (seen.system(x), p)));
    let pv = view.as_ref().map(|(v, p)| v.planet(*p));
    let control = pv.as_ref().and_then(|v| v.control);
    let (mut mine_inf, mut rival_ground) = (0u32, 0u32);
    if let Some(v) = &pv {
        for u in v.units {
            if u.owner() == f.actor {
                mine_inf += u32::from(u.kind().data().base_type == UnitBaseType::Infantry);
            } else if GROUND.contains(&u.kind().data().base_type) {
                rival_ground += 1;
            }
        }
    }
    s.put(b(named.is_some()), &|| "planet".into());
    s.put(d.map_or(0.0, |d| f32::from(d.resources) / 4.0), &|| "planet_resources".into());
    s.put(d.map_or(0.0, |d| f32::from(d.influence) / 4.0), &|| "planet_influence".into());
    s.put(b(d.is_some_and(|d| !d.specialties.is_empty())), &|| "planet_tech_skip".into());
    s.put(b(d.is_some_and(|d| d.legendary)), &|| "planet_legendary".into());
    s.put(b(named.is_some() && control == Some(f.actor)), &|| "planet_mine".into());
    s.put(b(control.is_some_and(|c| c != f.actor)), &|| "planet_rival".into());
    s.put(b(named.is_some() && control.is_none()), &|| "planet_uncontrolled".into());
    s.put(b(named.is_some_and(|(_, p)| !seen.planet_is_ready(p))), &|| "planet_exhausted".into());
    s.put(mine_inf as f32 / 4.0, &|| "planet_my_infantry".into());
    s.put(rival_ground as f32 / 4.0, &|| "planet_rival_ground".into());
    s.put(b(matches!(o, Opt::Leaders(leaders::Opt::Remove))), &|| "infantry_remove".into());
    s.put(b(matches!(o, Opt::Leaders(leaders::Opt::Keep))), &|| "infantry_keep".into());
}

/// [`AGENT_COLS`] columns on Ggrocuto Rinn's action-menu option: what readying a planet is worth to the actor (its best exhausted planet,
/// how many of its planets are exhausted) and how many rival planets it could ready instead (a gift).
fn agent_cols(s: &mut impl Sink, seen: &Seen<'_>, f: &Frame, o: &Opt) {
    let agent = matches!(o, Opt::Turn(turn::Opt::Leader(Leader::GgrocutoRinn)));
    let (mut best, mut own, mut rival) = (0u32, 0u32, 0u32);
    if agent {
        for (r, seat) in f.seats.iter().enumerate() {
            for (_, p) in seen.controlled_planets(*seat).as_slice() {
                if seen.planet_is_ready(*p) {
                    continue;
                }
                if r == 0 {
                    own += 1;
                    best = best.max(u32::from(p.data().resources) + u32::from(p.data().influence));
                } else {
                    rival += 1;
                }
            }
        }
    }
    s.put(best as f32 / 6.0, &|| "agent_best_ready".into());
    s.put(own as f32 / 4.0, &|| "agent_own_exhausted".into());
    s.put(rival as f32 / 4.0, &|| "agent_rival_exhausted".into());
}

/// One objective's progress of one seat: the version-2 ratio and flag, and what version 3 adds (`have`, `threshold`, whether it is bought).
#[derive(Debug, Clone, Copy)]
pub struct Progress {
    pub objective: ObjectiveRef,
    pub ratio: f32,
    pub satisfied: bool,
    pub have: i64,
    pub threshold: i64,
    pub bought: bool,
    /// Zeroed by the home gate: the seat cannot score (its progress, satisfied, gap columns read 0).
    pub gated: bool,
}

pub fn progress_rows(seen: &Seen<'_>, f: &Frame) -> Vec<Vec<Progress>> {
    let ratio = |have: i64, threshold: i64| if threshold <= 0 { 1.0 } else { (have as f32 / threshold as f32).clamp(0.0, 1.0) };
    let row = |p: ProgressRow| Progress {
        objective: p.objective,
        ratio: ratio(p.have, p.threshold),
        satisfied: p.satisfied,
        have: p.have,
        threshold: p.threshold,
        bought: matches!(p.family, RowFamily::Cost(_)),
        gated: false,
    };
    let bars: Vec<bool> = if f.hgate { (0..SEATS).map(|r| f.seats.get(r).is_some_and(|seat| seen.home_bars_scoring(*seat))).collect() } else { Vec::new() };
    if f.hgate {
        GATE_CTR.with(|c| {
            let mut x = c.get();
            x[0] += 1;
            x[1] += u64::from(bars.iter().any(|b| *b));
            x[2] += u64::from(bars.first().copied().unwrap_or(false));
            c.set(x);
        });
    }
    (0..SEATS)
        .map(|r| {
            let Some(seat) = f.seats.get(r) else { return Vec::new() };
            let mut rows: Vec<Progress> = seen.revealed_objective_progress(*seat, Imagined::NONE).unwrap_or_default().into_iter().map(row).collect();
            if r == 0 {
                rows.extend(seen.my_secret_progress(Imagined::NONE).unwrap_or_default().into_iter().map(row));
            }
            if bars.get(r).copied().unwrap_or(false) {
                for x in &mut rows {
                    (x.ratio, x.satisfied, x.gated) = (0.0, false, true);
                }
            }
            rows
        })
        .collect()
}

/// The objective slots: the revealed ones in reveal order, then the actor's secrets in hand.
#[must_use]
pub fn objective_slots(seen: &Seen<'_>) -> Vec<ObjectiveRef> {
    let mut out: Vec<ObjectiveRef> = seen.revealed_objectives().to_vec();
    for s in seen.my_secrets() {
        let r = ObjectiveRef::Secret(*s);
        if !out.contains(&r) {
            out.push(r);
        }
    }
    out.truncate(MAX_OBJ);
    out
}

/// An encoder that keeps what does not change between the decisions of one table (lane L4's encode speed-up). Gives exactly
/// the output of [`encode`] (of the same feature version).
pub struct Encoder {
    map: MapCache,
    version: u32,
    hgate: bool,
    kinds: usize,
}

impl Default for Encoder {
    /// An encoder of the latest feature version.
    fn default() -> Self {
        Self::with_version(default_version())
    }
}

impl Encoder {
    /// An encoder of a feature version (2 or 3).
    #[must_use]
    pub fn with_version(version: u32) -> Self {
        Self { map: MapCache::default(), version, hgate: home_gate(), kinds: BASE_KINDS }
    }

    /// This encoder with `kinds` tree kinds in its layout ([`Layout::with_kinds`]; a net's `dims.kinds`).
    #[must_use]
    pub const fn with_kinds(mut self, kinds: usize) -> Self {
        self.kinds = kinds;
        self
    }

    /// The tree kinds of this encoder's layout.
    #[must_use]
    pub const fn kinds(&self) -> usize {
        self.kinds
    }

    /// This encoder with the home gate on or off (default: [`home_gate`] at construction).
    #[must_use]
    pub const fn with_home_gate(mut self, on: bool) -> Self {
        self.hgate = on;
        self
    }

    /// The feature version this encoder writes.
    #[must_use]
    pub const fn version(&self) -> u32 {
        self.version
    }

    /// [`encode`].
    #[must_use]
    pub fn encode(&mut self, seen: &Seen<'_>, choice: &Choice) -> Encoded {
        let mut e = Encoded::default();
        self.encode_into(seen, choice, &mut e);
        e
    }

    /// [`encode_into`].
    pub fn encode_into(&mut self, seen: &Seen<'_>, choice: &Choice, e: &mut Encoded) {
        self.encode_into_look(seen, choice, e, None);
    }

    /// [`Self::encode_into`] with the look-ahead columns of the fused layout per option (`None`: zero; ignored by the other layouts).
    pub fn encode_into_look(&mut self, seen: &Seen<'_>, choice: &Choice, e: &mut Encoded, look: Option<&[[f32; LOOK_COLS]]>) {
        let mut f = Frame::cached_v(seen, choice.actor, &mut self.map, self.version);
        f.hgate = self.hgate;
        f.kinds = self.kinds;
        encode_frame_look(seen, choice, &f, e, look);
    }
}

/// Encode `choice` for its actor, in the latest feature version. `seen` must be bound to `choice.actor`.
#[must_use]
pub fn encode(seen: &Seen<'_>, choice: &Choice) -> Encoded {
    encode_v(seen, choice, default_version())
}

/// [`encode`] in a given feature version (2 or 3).
#[must_use]
pub fn encode_v(seen: &Seen<'_>, choice: &Choice, version: u32) -> Encoded {
    let mut e = Encoded::default();
    encode_into_v(seen, choice, &mut e, version);
    e
}

/// [`encode`] into reused buffers.
pub fn encode_into(seen: &Seen<'_>, choice: &Choice, e: &mut Encoded) {
    encode_into_v(seen, choice, e, default_version());
}

/// [`encode_into`] in a given feature version.
pub fn encode_into_v(seen: &Seen<'_>, choice: &Choice, e: &mut Encoded, version: u32) {
    let f = Frame::new_v(seen, choice.actor, version);
    encode_frame(seen, choice, &f, e);
}

/// The encoding on a frame already built (the version is the frame's: version 3 when it has the version-3 frame).
fn encode_frame(seen: &Seen<'_>, choice: &Choice, f: &Frame, e: &mut Encoded) {
    encode_frame_look(seen, choice, f, e, None);
}

fn encode_frame_look(seen: &Seen<'_>, choice: &Choice, f: &Frame, e: &mut Encoded, look: Option<&[[f32; LOOK_COLS]]>) {
    debug_assert_eq!(seen.me(), choice.actor, "the view must be the actor's");
    e.sys.clear();
    e.sys_id.clear();
    e.adj.clear();
    let mut acc = Acc::default();
    let mut onboard = [[0u32; 11]; SEATS];
    for slot in 0..MAX_SYS {
        let system = f.systems.get(slot).copied();
        system_block(&mut Vals(&mut e.sys), seen, f, slot, system, &mut onboard, &mut acc);
        e.sys_id.push(system.map_or(-1, |x| x.index() as i16));
        let mut row = [0u8; ADJ_BYTES];
        for &j in f.adj.get(slot).map_or(&[][..], Vec::as_slice) {
            row[j / 8] |= 1 << (j % 8);
        }
        e.adj.extend_from_slice(&row);
    }
    e.seat.clear();
    e.seat_fac.clear();
    for (r, board) in onboard.iter().enumerate() {
        seat_block(&mut Vals(&mut e.seat), seen, f, r, board, &acc);
        e.seat_fac.push(f.seats.get(r).and_then(|x| seen.seat(*x)).map_or(-1, |v| v.faction as i16));
    }
    let objs = objective_slots(seen);
    let progress = progress_rows(seen, f);
    e.obj.clear();
    e.obj_id.clear();
    for slot in 0..MAX_OBJ {
        let o = objs.get(slot).copied();
        objective_block(&mut Vals(&mut e.obj), seen, f, o, &progress);
        e.obj_id.push(o.map_or(-1, |o| match o {
            ObjectiveRef::Public(p) => p.index() as i16,
            ObjectiveRef::Secret(s) => s.index() as i16 + 64,
        }));
    }
    e.glob.clear();
    global_block(&mut Vals(&mut e.glob), seen, Some(f), choice);
    e.ask_kind = bucket(&kind::ask_name(&choice.ask));
    let kept = filter::is_activation(&choice.ask).then(|| filter::activate_with(choice, &f.board, |system| f.movable(system)));
    let full = kind::choice_tree_kind(choice);
    e.opt_pair.clear();
    e.opt.clear();
    e.opt_kind.clear();
    e.opt_ptr.clear();
    e.mask.clear();
    for (i, o) in choice.opts.iter().enumerate() {
        let keep = kept.as_ref().is_none_or(|k| k.keep[i]);
        let why = kept.as_ref().map_or(0, |k| k.why[i]);
        let mut ptr = [-1i16; PTRS];
        let lk = look.and_then(|l| l.get(i).copied()).unwrap_or([0.0; LOOK_COLS]);
        option_block(&mut Vals(&mut e.opt), seen, f, &choice.ask, full, o, keep, why, &mut ptr, &objs, lk);
        e.opt_kind.push(bucket(&opt_name(o)));
        e.opt_ptr.extend_from_slice(&ptr);
        e.mask.push(keep);
    }
}

/// The column names of the five blocks (latest version), from an encoding of a real decision: `(system, seat, objective, global, option)`.
#[must_use]
pub fn column_names(seen: &Seen<'_>, choice: &Choice) -> [Vec<String>; 5] {
    column_names_v(seen, choice, default_version())
}

/// [`column_names`] of a feature version.
#[must_use]
pub fn column_names_v(seen: &Seen<'_>, choice: &Choice, version: u32) -> [Vec<String>; 5] {
    column_names_vk(seen, choice, version, BASE_KINDS)
}

/// [`column_names_v`] of a layout with `kinds` tree kinds.
#[must_use]
pub fn column_names_vk(seen: &Seen<'_>, choice: &Choice, version: u32, kinds: usize) -> [Vec<String>; 5] {
    let mut f = Frame::new_v(seen, choice.actor, version);
    f.kinds = kinds;
    let mut sys = Names::default();
    system_block(&mut sys, seen, &f, 0, f.systems.first().copied(), &mut [[0; 11]; SEATS], &mut Acc::default());
    let mut seat = Names::default();
    seat_block(&mut seat, seen, &f, 0, &[0; 11], &Acc::default());
    let mut obj = Names::default();
    // A public objective that is surely present: the names do not depend on the card.
    objective_block(&mut obj, seen, &f, Some(ObjectiveRef::Public(ti4_engine_core::generated::PublicObjective::ALL[0])), &[]);
    let mut glob = Names::default();
    global_block(&mut glob, seen, Some(&f), choice);
    let mut opt = Names::default();
    let mut ptr = [-1i16; PTRS];
    option_block(&mut opt, seen, &f, &choice.ask, kind::choice_tree_kind(choice), &Opt::Done, true, 0, &mut ptr, &[], [0.0; LOOK_COLS]);
    let mut opt = opt.0;
    if f.kinds > KINDS_18 {
        // The pair part names the follow-up option's columns.
        let base: Vec<String> = opt[..FA + NK_COLS].iter().map(|n| format!("pair_{n}")).collect();
        let tail: Vec<String> = opt[(BASE_ROW + PAIR_COLS).min(opt.len())..].to_vec();
        opt.truncate(BASE_ROW);
        opt.extend(base);
        opt.push("pair_has_second".into());
        opt.extend(tail);
    }
    [sys.0, seat.0, obj.0, glob.0, opt]
}
