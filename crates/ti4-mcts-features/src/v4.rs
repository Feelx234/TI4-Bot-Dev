//! Feature version 4: the real movement reach of ALL four seats (docs/MCTS_REACH_FEATURES.md).
//!
//! Appended after the version-3 columns of the system, seat and global blocks (the objective and option blocks are the version-3 ones), so a
//! version-4 record starts with the version-3 record of the same state, bit for bit. The data is the engine's own "who can go here" answer
//! (the web's system overview, `ti4-engine::reach_query`): for each seat as if it activated the system now (turn order ignored, tactic
//! token ignored), with the real move values, anomalies, gravity rifts, blockades, wormholes, Gravity Drive and the Ionian Fuel Refinery
//! (`Seen::movable_each`, all systems at once, one fleet and one rules template per seat). Only the ships on the map are read (public).
//!
//! | block | columns |
//! |---|---|
//! Two variants. VERSION 4 (lite, recommended) has no system columns and the seat columns without the three target counts (13), and asks the
//! engine only for the four homes and Mecatol. VERSION 5 (full) is the table below, asked for every system.
//!
//! | system ([`XS`] = 16, version 5) | per seat (4): `ln(1+n)` ships that can move in, `ln(1+hits*hp)` of those ships, `ln(1+units)` ground forces they could land (cargo capacity of the ships, ground forces standing in their origin systems), the win margin of the seat there against the strongest other seat present |
//! | seat ([`XP`] = 16) | threat to this seat's home (7): rival ships that reach / are already in it, summed and best-single strength, the home garrison, the margin of the best single rival, planets of the home system not held, enemy ground there; retake (3): own reach strength, own landable ground, own margin, all 0 while the home is held; Mecatol (3): own reach count, strength, margin; targets (3): systems with a free planet in reach, with a rival planet that the seat would win, own planet systems a rival would win |
//! | global ([`XG`] = 1) | presence flag: 1 on every version-4 record (an old record zero-filled in these columns has 0) |

use ti4_engine_core::generated::Planet;
use ti4_engine_core::query::fleet;
use ti4_engine_core::seen::Seen;

use crate::encode::{Frame, Sink, SEATS};

/// Version-4 columns appended to a system token.
pub const XS: usize = 4 * SEATS;
/// Version-4 columns appended to a seat token.
pub const XP: usize = 16;
/// Version-4 (lite) columns appended to a seat token: the seat block without the three target counts.
pub const XP_LITE: usize = 13;
/// Version-4 columns appended to the global token.
pub const XG: usize = 1;

/// Per seat block and slot: what the seat could bring into the slot, and what stands there.
#[derive(Debug, Clone, Copy, Default)]
struct Cell {
    /// Ships that can move in (origin = slot excluded).
    n: u16,
    /// Expected hits and hit points of those ships.
    hits: f32,
    hp: f32,
    /// Ground forces that could be landed: `min(cargo capacity, ground forces at the origins)`.
    landable: f32,
    /// Standing in the slot: space hits / hp, ground forces.
    here_hits: f32,
    here_hp: f32,
    here_ground: f32,
}


/// What one seat could bring into one destination, straight from the engine's reach (nothing of the state around): the cacheable part.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct ReachCell {
    /// Ships that can move in.
    pub n: u16,
    /// Their summed expected hits and hit points (accumulated in the engine's order).
    pub hits: f32,
    pub hp: f32,
    /// Their summed cargo capacity.
    pub cargo: i64,
    /// The frame slots (bit `min(slot, 63)`) the ships start in.
    pub origins: u64,
}

/// One seat's reach into each destination of `slots` (indexes of the frame's systems), computed by the engine.
fn seat_table(seen: &Seen<'_>, f: &Frame, seat: ti4_engine_core::ids::Seat, slots: &[usize], dests: &[ti4_engine_core::generated::System]) -> Vec<ReachCell> {
    let mut table = vec![ReachCell::default(); slots.len()];
    seen.movable_each(seat, dests, |i, origin, kind, capacity| {
        let c = &mut table[i];
        c.n += 1;
        c.hits += hits_of(kind);
        c.hp += hull(kind);
        c.cargo += capacity;
        if let Some(o) = f.slot(origin) {
            c.origins |= 1u64 << o.min(63);
        }
    });
    table
}

/// The reach tables of the four seat blocks (a seat not at the table: empty), through the thread's [`crate::reach_cache`] when it is on.
fn reach_tables(seen: &Seen<'_>, f: &Frame, slots: &[usize], full: bool) -> Vec<std::rc::Rc<[ReachCell]>> {
    let dests: Vec<_> = slots.iter().map(|s| f.systems[*s]).collect();
    let layout = crate::reach_cache::layout_id(&f.systems, slots);
    let mut facts = None;
    (0..SEATS)
        .map(|r| {
            let Some(seat) = f.seats.get(r).copied() else { return std::rc::Rc::from(vec![ReachCell::default(); slots.len()]) };
            crate::reach_cache::table(seen, seat, layout, full, &mut facts, || seat_table(seen, f, seat, slots, &dests))
        })
        .collect()
}

/// What the version-4 columns need from the whole map, computed once per record.
#[derive(Debug, Clone, Default)]
pub struct V4Frame {
    cells: Vec<[Cell; SEATS]>,
    /// Per slot and seat block: the win margin of the seat there, in `[-1, 1]`.
    win: Vec<[f32; SEATS]>,
    /// Per slot: seat blocks that control a planet there, and whether a planet is free.
    held: Vec<(u8, bool)>,
    /// The full variant (version 5: every system) or the lite one (version 4: the homes and Mecatol only).
    full: bool,
    /// Each seat block's reach table (the cacheable part).
    tables: Vec<std::rc::Rc<[ReachCell]>>,
}

fn hits_of(u: ti4_engine_core::generated::Unit) -> f32 {
    u.data().combat.map_or(0.0, |r| if r.hits_on == 0 { 0.0 } else { f32::from(r.dice) * f32::from(11u8.saturating_sub(r.hits_on)) / 10.0 })
}

fn hull(u: ti4_engine_core::generated::Unit) -> f32 {
    1.0 + f32::from(u8::from(u.data().sustain_damage))
}

fn margin(att: f32, def: f32) -> f32 {
    (((att + 0.25) / (def + 0.25)).ln() / 4.0).clamp(-1.0, 1.0)
}

fn soft(x: f32, cap: f32) -> f32 {
    x.ln_1p() / cap.ln_1p()
}

impl V4Frame {
    #[must_use]
    pub fn new(seen: &Seen<'_>, f: &Frame, full: bool) -> Self {
        let n = f.systems.len();
        let mut cells = vec![[Cell::default(); SEATS]; n];
        let mut held = vec![(0u8, false); n];
        for (slot, system) in f.systems.iter().enumerate() {
            let view = seen.system(*system);
            for p in view.units() {
                let kind = p.kind();
                if let Some(r) = f.rel(p.owner()).filter(|_| !fleet::is_ground_force(kind) && !kind.data().structure) {
                    cells[slot][r].here_hits += hits_of(kind);
                    cells[slot][r].here_hp += 1.0 + f32::from(u8::from(kind.data().sustain_damage && !p.sustained()));
                }
            }
            for planet in view.planets().as_slice() {
                let pv = view.planet(*planet);
                match pv.control {
                    Some(c) => {
                        if let Some(r) = f.rel(c) {
                            held[slot].0 |= 1 << r;
                        }
                    }
                    None => held[slot].1 = true,
                }
                for p in pv.units {
                    if let Some(r) = f.rel(p.owner()).filter(|_| fleet::is_ground_force(p.kind())) {
                        cells[slot][r].here_ground += 1.0;
                    }
                }
            }
        }
        // The reach: for each seat, every system at once (the lite variant: the homes and Mecatol only).
        let mut slots: Vec<usize> = if full {
            (0..n).collect()
        } else {
            let mut s: Vec<usize> = f.homes.iter().take(SEATS).flatten().copied().collect();
            s.extend(f.systems.iter().position(|sys| sys.data().planets.contains(&Planet::MecatolRex)));
            s.sort_unstable();
            s.dedup();
            s
        };
        slots.retain(|s| *s < n);
        let tables = reach_tables(seen, f, &slots, full);
        let mut cargo = vec![[0i64; SEATS]; n];
        let mut origins = vec![[0u64; SEATS]; n];
        for (r, table) in tables.iter().enumerate() {
            for (i, rc) in table.iter().enumerate() {
                let d = slots[i];
                let c = &mut cells[d][r];
                c.n = rc.n;
                c.hits = rc.hits;
                c.hp = rc.hp;
                cargo[d][r] = rc.cargo;
                origins[d][r] = rc.origins;
            }
        }
        // Landable ground forces: the cargo space of the ships, the ground forces that stand where they start.
        for &d in &slots {
            for r in 0..SEATS {
                let mut avail = 0.0;
                let mut bits = origins[d][r];
                while bits != 0 {
                    let o = bits.trailing_zeros() as usize;
                    bits &= bits - 1;
                    avail += cells[o][r].here_ground;
                }
                cells[d][r].landable = avail.min(cargo[d][r] as f32);
            }
        }
        let win = (0..n)
            .map(|d| {
                if !slots.contains(&d) {
                    return [0.0; SEATS];
                }
                std::array::from_fn(|r| {
                    let me = &cells[d][r];
                    let att = (me.hits + me.here_hits) * (me.hp + me.here_hp);
                    let (mut def_space, mut def_ground) = (0.0f32, 0.0f32);
                    for o in cells[d].iter().enumerate().filter(|(q, _)| *q != r).map(|(_, o)| o) {
                        def_space = def_space.max(o.here_hits * o.here_hp);
                        def_ground = def_ground.max(o.here_ground);
                    }
                    let space = if def_space > 0.0 { margin(att, def_space) } else { 1.0 };
                    let ground = if def_ground > 0.0 { margin(me.landable + me.here_ground, def_ground) } else { 1.0 };
                    space.min(ground)
                })
            })
            .collect();
        Self { cells, win, held, full, tables }
    }

    /// A digest of seat block `r`'s reach table (what the engine's reach gave for that seat; for the redundancy measurements).
    #[must_use]
    pub fn table_digest(&self, r: usize) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        for c in self.tables.get(r).map_or(&[][..], |t| &t[..]) {
            (c.n, c.hits.to_bits(), c.hp.to_bits(), c.cargo, c.origins).hash(&mut h);
        }
        h.finish()
    }

    #[must_use]
    pub const fn is_full(&self) -> bool {
        self.full
    }

    fn cell(&self, slot: usize, r: usize) -> Cell {
        self.cells.get(slot).map_or_else(Cell::default, |c| c[r])
    }

    fn win(&self, slot: usize, r: usize) -> f32 {
        self.win.get(slot).map_or(0.0, |w| w[r])
    }

    /// Whether seat block `r` would reach and win at the slot.
    fn threatens(&self, slot: usize, r: usize) -> bool {
        self.cell(slot, r).n > 0 && self.win(slot, r) > 0.0
    }
}

/// The per-system columns ([`XS`]).
pub fn system_extras(s: &mut impl Sink, v: &V4Frame, slot: usize) {
    for r in 0..SEATS {
        let c = v.cell(slot, r);
        s.put(soft(f32::from(c.n), 8.0), &|| format!("p{r}_reach_ships"));
    }
    for r in 0..SEATS {
        let c = v.cell(slot, r);
        s.put(soft(c.hits * c.hp, 40.0), &|| format!("p{r}_reach_strength"));
    }
    for r in 0..SEATS {
        s.put(soft(v.cell(slot, r).landable, 8.0), &|| format!("p{r}_reach_ground"));
    }
    for r in 0..SEATS {
        s.put(v.win(slot, r), &|| format!("p{r}_reach_win"));
    }
}

/// The per-seat columns ([`XP`]).
pub fn seat_extras(s: &mut impl Sink, v: &V4Frame, f: &Frame, r: usize, seen: &Seen<'_>) {
    let home = f.homes.get(r).copied().flatten();
    let me_home = home.map(|h| v.cell(h, r)).unwrap_or_default();
    // Threat to the home: rival ships that reach it or already stand in it.
    let (mut n, mut sum, mut best) = (0f32, 0f32, 0f32);
    let (mut lost, mut enemy_ground) = (0f32, 0f32);
    if let Some(h) = home {
        for q in (0..SEATS).filter(|q| *q != r) {
            let c = v.cell(h, q);
            n += f32::from(c.n) + c.here_hits.min(1.0).ceil();
            let att = (c.hits + c.here_hits) * (c.hp + c.here_hp);
            sum += att;
            best = best.max(att);
            enemy_ground = enemy_ground.max(c.here_ground);
        }
        if let (Some(system), Some(seat)) = (f.systems.get(h), f.seats.get(r)) {
            let view = seen.system(*system);
            lost = view.planets().as_slice().iter().filter(|p| view.planet(**p).control != Some(*seat)).count() as f32;
        }
    }
    let garrison = (me_home.here_hits * me_home.here_hp) + me_home.here_ground;
    s.put(soft(n, 8.0), &|| "home_threat_ships".into());
    s.put(soft(sum, 40.0), &|| "home_threat_sum".into());
    s.put(soft(best, 40.0), &|| "home_threat_best".into());
    s.put(soft(garrison, 40.0), &|| "home_garrison".into());
    s.put(margin(best, garrison), &|| "home_threat_margin".into());
    s.put(lost / 3.0, &|| "home_planets_not_held".into());
    s.put(soft(enemy_ground, 8.0), &|| "home_enemy_ground".into());
    // Retake: only while a home planet is not held.
    let retake = lost > 0.0;
    s.put(if retake { soft(me_home.hits * me_home.hp, 40.0) } else { 0.0 }, &|| "retake_strength".into());
    s.put(if retake { soft(me_home.landable, 8.0) } else { 0.0 }, &|| "retake_ground".into());
    s.put(if retake { home.map_or(0.0, |h| v.win(h, r)) } else { 0.0 }, &|| "retake_margin".into());
    // Mecatol.
    let mec = f.systems.iter().position(|sys| sys.data().planets.contains(&Planet::MecatolRex));
    let mc = mec.map(|m| v.cell(m, r)).unwrap_or_default();
    s.put(soft(f32::from(mc.n), 8.0), &|| "mecatol_reach_ships".into());
    s.put(soft(mc.hits * mc.hp, 40.0), &|| "mecatol_reach_strength".into());
    s.put(mec.map_or(0.0, |m| v.win(m, r)), &|| "mecatol_reach_win".into());
    // Targets over the systems with planets.
    let (mut free, mut rival, mut own_threat) = (0f32, 0f32, 0f32);
    for (slot, (mask, any_free)) in v.held.iter().enumerate() {
        let rival_planet = mask & !(1u8 << r) != 0;
        if *any_free && v.cell(slot, r).n > 0 {
            free += 1.0;
        }
        if rival_planet && v.threatens(slot, r) {
            rival += 1.0;
        }
        if mask & (1u8 << r) != 0 && (0..SEATS).any(|q| q != r && v.threatens(slot, q)) {
            own_threat += 1.0;
        }
    }
    if v.full {
        s.put(free / 8.0, &|| "targets_free_in_reach".into());
        s.put(rival / 8.0, &|| "targets_rival_winnable".into());
        s.put(own_threat / 8.0, &|| "own_systems_threatened".into());
    }
}

/// The global columns ([`XG`]).
pub fn global_extras(s: &mut impl Sink) {
    s.put(1.0, &|| "reach_present".into());
}
