//! The home-invasion head: pick an enemy home system as the target and drive toward taking its planets.
//!
//! Target: of the enemy seats whose home planets are not all ours, the home with the smallest `10 * hops from our home + defence`
//! (the nearest, ties toward the weakest defended); it is re-picked from the position every time, so a fallen home moves the aim on.
//! Value: ships and ground forces weighted by hop distance to the target (1.0 in it, 0.7 adjacent, 0.4 at two, 0.15 at three), ground
//! forces landed on the target's planets, a bonus per enemy home planet controlled, minus the target's defenders.

use ti4_engine_core::Seat;
use ti4_engine_core::generated::{System, Unit};
use ti4_engine_core::seen::Seen;

use super::GoalHead;

/// Bonus per enemy home planet under our control.
const TAKEN: f32 = 8.0;
/// Per own ground force standing on a target home planet.
const LANDED: f32 = 1.5;
/// Per point of defence (ships and ground forces of the others) in the target system.
const DEFENCE: f32 = 0.25;
/// Weight of a unit by its distance (hops) to the target.
const NEAR: [f32; 4] = [1.0, 0.7, 0.4, 0.15];

pub struct HomeInvasion;

/// Rough strength of one unit: expected hits per round (with sustain), ground forces 0.5 each.
fn strength(u: Unit) -> f32 {
    let d = u.data();
    let c = d.combat.map_or(0.0, |r| f32::from(r.dice) * (11.0 - f32::from(r.hits_on)).clamp(0.0, 10.0) / 10.0);
    (c * if d.sustain_damage { 1.5 } else { 1.0 }).max(0.1)
}

/// Hop distances from `from` over the map (u8::MAX: unreachable), indexed by `System::index`.
fn distances(seen: &Seen<'_>, from: System) -> Vec<u8> {
    let mut dist = vec![u8::MAX; System::ALL.len()];
    dist[from.index()] = 0;
    let mut queue = std::collections::VecDeque::from([from]);
    while let Some(s) = queue.pop_front() {
        let d = dist[s.index()];
        for n in seen.adjacent(s).iter() {
            if dist[n] == u8::MAX {
                dist[n] = d + 1;
                queue.push_back(System::ALL[n]);
            }
        }
    }
    dist
}

/// An enemy home: `(system, home planets)`.
fn homes(seen: &Seen<'_>, seat: Seat) -> Vec<(Seat, System, &'static [ti4_engine_core::generated::Planet])> {
    seen.players().iter().filter(|s| **s != seat).filter_map(|s| {
        let d = seen.seat(*s)?.faction.data();
        Some((*s, d.home_system?, d.home_planets))
    }).collect()
}

fn defence(seen: &Seen<'_>, seat: Seat, sys: System, planets: &[ti4_engine_core::generated::Planet]) -> f32 {
    let ships: f32 = seen.system(sys).units().iter().filter(|p| p.owner() != seat).map(|p| strength(p.kind())).sum();
    let ground: f32 = planets.iter().map(|pl| seen.system(sys).planet(*pl).units.iter().filter(|p| p.owner() != seat).map(|p| strength(p.kind())).sum::<f32>()).sum();
    ships + ground
}

/// The target: `(enemy seat, home system, its planets)`.
fn target(seen: &Seen<'_>, seat: Seat) -> Option<(Seat, System, &'static [ti4_engine_core::generated::Planet])> {
    let own = seen.seat(seat)?.faction.data().home_system?;
    let from_home = distances(seen, own);
    let all = homes(seen, seat);
    let open = |h: &&(Seat, System, &'static [ti4_engine_core::generated::Planet])| h.2.iter().any(|p| seen.system(h.1).planet(*p).control != Some(seat));
    let score = |h: &(Seat, System, &'static [ti4_engine_core::generated::Planet])| {
        let hop = f32::from(from_home[h.1.index()].min(20));
        10.0 * hop + defence(seen, seat, h.1, h.2)
    };
    let pick = |it: Vec<&(Seat, System, &'static [ti4_engine_core::generated::Planet])>| it.into_iter().min_by(|a, b| score(a).total_cmp(&score(b))).copied();
    pick(all.iter().filter(open).collect()).or_else(|| pick(all.iter().collect()))
}

struct Facts {
    value: f32,
    fleet_dist: f64,
    gf_adjacent: f64,
    homes_held: f64,
    gf_on_home: f64,
    ships_in_home: f64,
    attack: f64,
    defence: f64,
}

fn facts(seen: &Seen<'_>, seat: Seat) -> Facts {
    let mut f = Facts { value: 0.0, fleet_dist: 9.0, gf_adjacent: 0.0, homes_held: 0.0, gf_on_home: 0.0, ships_in_home: 0.0, attack: 0.0, defence: 0.0 };
    for (_, sys, planets) in homes(seen, seat) {
        f.homes_held += planets.iter().filter(|p| seen.system(sys).planet(**p).control == Some(seat)).count() as f64;
        let ours = seen.system(sys).units().iter().any(|p| p.owner() == seat) || planets.iter().any(|pl| seen.system(sys).planet(*pl).units.iter().any(|p| p.owner() == seat));
        f.attack = f.attack.max(f64::from(u8::from(ours)));
    }
    f.value += TAKEN * f.homes_held as f32;
    let Some((_, tsys, tplanets)) = target(seen, seat) else { return f };
    let dist = distances(seen, tsys);
    f.defence = f64::from(defence(seen, seat, tsys, tplanets));
    f.value -= DEFENCE * f.defence as f32;
    let (mut best_fleet, mut best_str) = (u8::MAX, 0.0_f32);
    for sys in seen.map_systems() {
        let d = dist[sys.index()];
        let view = seen.system(sys);
        let (mut ships, mut gf) = (0.0_f32, 0.0_f32);
        for p in view.units().iter().filter(|p| p.owner() == seat) {
            if p.kind().data().ground_force { gf += 0.5 } else { ships += strength(p.kind()) }
        }
        let mut landed = 0.0_f32;
        for pl in view.planets().as_slice() {
            for p in view.planet(*pl).units.iter().filter(|p| p.owner() == seat) {
                if p.kind().data().ground_force { gf += 0.5; landed += 1.0 }
            }
        }
        if sys == tsys {
            f.ships_in_home = f64::from(ships > 0.0);
            f.gf_on_home = f64::from(landed);
            f.value += LANDED * landed;
        } else if d == 1 {
            f.gf_adjacent += f64::from(gf * 2.0);
        }
        if ships > best_str {
            best_str = ships;
            best_fleet = d;
        }
        if let Some(w) = NEAR.get(usize::from(d)) {
            f.value += w * (ships + gf);
        }
    }
    f.fleet_dist = f64::from(best_fleet.min(9));
    f
}

impl GoalHead for HomeInvasion {
    fn name(&self) -> &'static str {
        "home_invasion"
    }

    fn goal_value(&self, seen: &Seen<'_>, seat: Seat) -> f32 {
        facts(seen, seat).value
    }

    fn metrics(&self, seen: &Seen<'_>, seat: Seat) -> Vec<(&'static str, f64)> {
        let f = facts(seen, seat);
        vec![("fleet_dist", f.fleet_dist), ("gf_adjacent", f.gf_adjacent), ("enemy_homes_held", f.homes_held), ("gf_on_enemy_home", f.gf_on_home), ("ships_in_target", f.ships_in_home), ("in_enemy_home", f.attack), ("target_defence", f.defence)]
    }
}
