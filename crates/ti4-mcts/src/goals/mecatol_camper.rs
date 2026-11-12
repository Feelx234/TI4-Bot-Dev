//! The Mecatol camper: invade Mecatol Rex, camp there, take the Imperial points. Value: control of the planet, own ground forces and ships
//! on the system, a little for forces staged next to it, a malus for rival units on it; the Imperial strategy card is preferred at the draft.
//! Imperial's primary scores 1 VP for a seat that controls Mecatol Rex (`strategy_primaries::controls_mecatol`); the custodians token
//! (6 influence at the landing, 1 VP) is the invasion's own question, which the rule bot answers.

use ti4_engine_core::Seat;
use ti4_engine_core::choice::{Choice, Opt, strategy, tactical};
use ti4_engine_core::generated::{StrategyCard, System, UnitBaseType};
use ti4_engine_core::query::fleet::is_ground_force;
use ti4_engine_core::query::objectives::is_mecatol;
use ti4_engine_core::seen::Seen;
use ti4_engine_search::Position;
use ti4_mcts_features::kind::TreeKind;

use super::GoalHead;

const CONTROL: f32 = 8.0;
const GROUND: f32 = 2.0;
const SHIP: f32 = 0.8;
const STAGED: f32 = 0.3;
const RIVAL: f32 = 0.3;
const IMPERIAL_CARD: f32 = 6.0;
const ACTIVATE_MECATOL: f32 = 2.0;

pub struct MecatolCamper;

/// Own ground forces, own ships, rival units and whether the seat controls a planet, on the Mecatol system `sys`.
#[derive(Default)]
struct There {
    ground: f32,
    ships: f32,
    rivals: f32,
    controls: bool,
}

fn mecatol_systems(seen: &Seen<'_>) -> Vec<System> {
    seen.map_systems().into_iter().filter(|s| is_mecatol(*s)).collect()
}

fn on(seen: &Seen<'_>, sys: System, seat: Seat) -> There {
    let mut t = There::default();
    let v = seen.system(sys);
    for p in v.units() {
        if p.owner() == seat {
            t.ships += if p.kind().data().base_type == UnitBaseType::Fighter { 0.4 } else { 1.0 };
        } else {
            t.rivals += 1.0;
        }
    }
    for planet in v.planets().as_slice() {
        let pv = v.planet(*planet);
        t.controls |= pv.control == Some(seat);
        for p in pv.units {
            if p.owner() == seat {
                t.ground += if is_ground_force(p.kind()) { 1.0 } else { 0.5 };
            } else {
                t.rivals += 1.0;
            }
        }
    }
    t
}

/// Own ground forces and ships in the systems next to Mecatol.
fn staged(seen: &Seen<'_>, mecatol: System, seat: Seat) -> f32 {
    seen.adjacent(mecatol).iter().filter_map(System::from_index).filter(|s| !is_mecatol(*s)).map(|s| {
        let v = seen.system(s);
        let ships = v.units().iter().filter(|p| p.owner() == seat).count();
        let ground: usize = v.planets().as_slice().iter().map(|pl| v.planet(*pl).units.iter().filter(|p| p.owner() == seat).count()).sum();
        (ships + ground) as f32
    }).sum()
}

impl GoalHead for MecatolCamper {
    fn name(&self) -> &'static str {
        "mecatol_camper"
    }

    fn goal_value(&self, seen: &Seen<'_>, seat: Seat) -> f32 {
        let mut v = 0.0;
        for sys in mecatol_systems(seen) {
            let t = on(seen, sys, seat);
            v += if t.controls { CONTROL } else { 0.0 } + GROUND * t.ground.min(6.0) + SHIP * t.ships.min(8.0) - RIVAL * t.rivals.min(6.0);
            v += STAGED * staged(seen, sys, seat).min(10.0);
        }
        v
    }

    /// The draft: the Imperial card.
    fn covers(&self, kind: TreeKind) -> bool {
        matches!(kind, TreeKind::Activate | TreeKind::Draft)
    }

    fn score_option(&self, _pos: &Position, choice: &Choice, option: usize, _seat: Seat) -> f32 {
        match choice.opts.as_slice().get(option) {
            Some(Opt::Strategy(strategy::Opt::Card(StrategyCard::Imperial))) => IMPERIAL_CARD,
            Some(Opt::Tactical(tactical::Opt::Activate(s))) if is_mecatol(*s) => ACTIVATE_MECATOL,
            _ => 0.0,
        }
    }

    fn metrics(&self, seen: &Seen<'_>, seat: Seat) -> Vec<(&'static str, f64)> {
        let (mut controls, mut ground, mut ships) = (0.0, 0.0, 0.0);
        for sys in mecatol_systems(seen) {
            let t = on(seen, sys, seat);
            controls += f64::from(u8::from(t.controls));
            ground += f64::from(t.ground);
            ships += f64::from(t.ships);
        }
        vec![("controls", controls), ("ground", ground), ("ships", ships), ("custodians_removed", f64::from(u8::from(seen.custodians_removed())))]
    }
}
