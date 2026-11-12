//! Helpers shared by the weird heads of `docs/MCTS_GOALHEADS.md` (read-only views of the typed state).

use ti4_engine_core::Seat;
use ti4_engine_core::choice::{Choice, Opt, strategy, turn};
use ti4_engine_core::generated::{StrategyCard, Unit, UnitBaseType};
use ti4_engine_core::seen::Seen;

/// The base type of a unit kind.
#[must_use]
pub fn base(kind: Unit) -> UnitBaseType {
    kind.data().base_type
}

/// The strategy card an option of a Draft or Menu question names.
#[must_use]
pub fn option_card(choice: &Choice, option: usize) -> Option<StrategyCard> {
    match choice.opts.as_slice().get(option)? {
        Opt::Turn(turn::Opt::Strategic { card, .. }) | Opt::Strategy(strategy::Opt::Card(card)) => Some(*card),
        _ => None,
    }
}

/// Whether option `option` of a Menu question is "pass".
#[must_use]
pub fn is_pass(choice: &Choice, option: usize) -> bool {
    matches!(choice.opts.as_slice().get(option), Some(Opt::Turn(turn::Opt::Pass)))
}

/// Number of units of base type `b` owned by `seat` in the space areas of the whole map.
#[must_use]
pub fn ships_of(seen: &Seen<'_>, seat: Seat, b: UnitBaseType) -> usize {
    seen.map_systems().into_iter().map(|s| seen.system(s).units().iter().filter(|p| p.owner() == seat && base(p.kind()) == b).count()).sum()
}

/// Number of units of base type `b` owned by `seat` on planets of the whole map (structures, ground forces).
#[must_use]
pub fn planet_units_of(seen: &Seen<'_>, seat: Seat, b: UnitBaseType) -> usize {
    let mut n = 0;
    for s in seen.map_systems() {
        let sv = seen.system(s);
        for p in sv.planets().as_slice() {
            n += sv.planet(*p).units.iter().filter(|u| u.owner() == seat && base(u.kind()) == b).count();
        }
    }
    n
}

/// The other seats.
#[must_use]
pub fn enemies(seen: &Seen<'_>, seat: Seat) -> Vec<Seat> {
    seen.players().iter().copied().filter(|s| *s != seat).collect()
}

/// What a seat has on the board: counts per base type (space, planets), per-system hull weight, structures.
pub struct Census {
    pub space: [u32; 11],
    pub ground: [u32; 11],
    /// (system index, hull weight of the seat's ships there).
    pub stacks: Vec<(usize, f32)>,
}

/// The hull weight of a base type in a doom stack.
#[must_use]
pub fn hull_weight(b: UnitBaseType) -> f32 {
    match b {
        UnitBaseType::Warsun => 5.0,
        UnitBaseType::Flagship => 4.0,
        UnitBaseType::Dreadnought => 3.0,
        UnitBaseType::Carrier | UnitBaseType::Cruiser => 1.0,
        UnitBaseType::Destroyer => 0.7,
        UnitBaseType::Fighter => 0.3,
        _ => 0.0,
    }
}

/// The seat's pieces on the whole map.
#[must_use]
pub fn census(seen: &Seen<'_>, seat: Seat) -> Census {
    let mut c = Census { space: [0; 11], ground: [0; 11], stacks: Vec::new() };
    for s in seen.map_systems() {
        let sv = seen.system(s);
        let mut w = 0.0;
        for p in sv.units().iter().filter(|p| p.owner() == seat) {
            let b = base(p.kind());
            c.space[b as usize] += 1;
            w += hull_weight(b);
        }
        if w > 0.0 {
            c.stacks.push((s.index(), w));
        }
        for pl in sv.planets().as_slice() {
            for u in sv.planet(*pl).units.iter().filter(|u| u.owner() == seat) {
                c.ground[base(u.kind()) as usize] += 1;
            }
        }
    }
    c
}

/// Hop distance from every system to the nearest system holding a unit of an enemy of `seat` (indexed by system index; `u32::MAX` unreached).
#[must_use]
pub fn enemy_distance(seen: &Seen<'_>, seat: Seat) -> Vec<u32> {
    let systems = seen.map_systems();
    let n = ti4_engine_core::generated::System::COUNT;
    let mut dist = vec![u32::MAX; n];
    let mut queue = std::collections::VecDeque::new();
    for s in &systems {
        let sv = seen.system(*s);
        let enemy_here = sv.units().iter().any(|p| p.owner() != seat) || sv.planets().as_slice().iter().any(|pl| sv.planet(*pl).units.iter().any(|u| u.owner() != seat));
        if enemy_here {
            dist[s.index()] = 0;
            queue.push_back(*s);
        }
    }
    while let Some(s) = queue.pop_front() {
        let d = dist[s.index()];
        for i in seen.adjacent(s).iter() {
            if dist[i] == u32::MAX {
                dist[i] = d + 1;
                queue.push_back(ti4_engine_core::ids::system_at(i));
            }
        }
    }
    dist
}

/// The mean of `f` over the enemies' seats.
#[must_use]
pub fn tokens_of(seen: &Seen<'_>, seat: Seat) -> f32 {
    seen.seat(seat).map_or(0.0, |v| (v.tactic_tokens + v.fleet_tokens + v.strategic_tokens) as f32)
}

/// Victory points of the seat.
#[must_use]
pub fn vp(seen: &Seen<'_>, seat: Seat) -> f32 {
    seen.seat(seat).map_or(0.0, |v| v.victory_points as f32)
}

/// Whether the seat owns the technology.
#[must_use]
pub fn owns(seen: &Seen<'_>, seat: Seat, t: ti4_engine_core::generated::Technology) -> bool {
    seen.seat(seat).is_some_and(|v| v.technologies.contains(t))
}

/// The technology an option of a Research question names.
#[must_use]
pub fn option_tech(choice: &Choice, option: usize) -> Option<ti4_engine_core::generated::Technology> {
    match choice.opts.as_slice().get(option)? {
        Opt::Strategy(strategy::Opt::Research(t)) => Some(*t),
        _ => None,
    }
}

/// The system an option of an Activate question names.
#[must_use]
pub fn option_system(choice: &Choice, option: usize) -> Option<ti4_engine_core::generated::System> {
    match choice.opts.as_slice().get(option)? {
        Opt::Tactical(ti4_engine_core::choice::tactical::Opt::Activate(s)) => Some(*s),
        _ => None,
    }
}

/// Whether option `option` of a question is the decline (a "no").
#[must_use]
pub fn is_decline(choice: &Choice, option: usize) -> bool {
    matches!(choice.opts.as_slice().get(option), Some(Opt::Decline))
}
