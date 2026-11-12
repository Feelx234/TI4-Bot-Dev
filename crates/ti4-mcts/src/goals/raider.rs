//! The raider: many cheap ships, picks off weakly held planets. Value: planets (extra for ones taken from an enemy: the enemy's loss
//! is the seat's gain) minus the value of fleet lost. Levers: Activate (the target score: an enemy-held planet with little defence),
//! Draft (Warfare, Construction, Politics).

use ti4_engine_core::Seat;
use ti4_engine_core::choice::Choice;
use ti4_engine_core::generated::{StrategyCard as C, UnitBaseType as B};
use ti4_engine_core::seen::Seen;
use ti4_engine_search::Position;
use ti4_mcts_features::kind::TreeKind;

use super::{GoalHead, common};

pub struct Raider;

/// The defence of an enemy-held planet system: the hull weight of the enemy ships, ground forces and PDS.
fn defence(seen: &Seen<'_>, seat: Seat, system: ti4_engine_core::generated::System) -> Option<f32> {
    let sv = seen.system(system);
    let mut held = false;
    let mut d: f32 = sv.units().iter().filter(|p| p.owner() != seat).map(|p| common::hull_weight(common::base(p.kind()))).sum();
    for pl in sv.planets().as_slice() {
        let v = sv.planet(*pl);
        if v.control.is_some_and(|c| c != seat) {
            held = true;
        }
        d += v.units.iter().filter(|u| u.owner() != seat).map(|u| match common::base(u.kind()) {
            B::Pds => 1.5,
            B::Spacedock => 0.5,
            _ => 0.5,
        }).sum::<f32>();
    }
    held.then_some(d)
}

impl GoalHead for Raider {
    fn name(&self) -> &'static str {
        "raider"
    }

    fn covers(&self, kind: TreeKind) -> bool {
        matches!(kind, TreeKind::Activate | TreeKind::Draft)
    }

    fn goal_value(&self, seen: &Seen<'_>, seat: Seat) -> f32 {
        let c = common::census(seen, seat);
        let cheap = c.space[B::Cruiser as usize] + c.space[B::Destroyer as usize] + c.space[B::Fighter as usize];
        2.0 * seen.controlled_planets(seat).as_slice().len() as f32 + 0.15 * cheap as f32 + 0.5 * common::vp(seen, seat)
    }

    fn score_option(&self, pos: &Position, choice: &Choice, option: usize, seat: Seat) -> f32 {
        if let Some(s) = common::option_system(choice, option) {
            return defence(&pos.seen_for(seat), seat, s).map_or(0.0, |d| (3.0 - d).max(-1.0));
        }
        match common::option_card(choice, option) {
            Some(C::Warfare | C::WarfareThundersEdge | C::Construction | C::ConstructionBase | C::ConstructionThundersEdge | C::Politics) => 1.5,
            _ => 0.0,
        }
    }

    fn metrics(&self, seen: &Seen<'_>, seat: Seat) -> Vec<(&'static str, f64)> {
        let c = common::census(seen, seat);
        vec![("planets", seen.controlled_planets(seat).as_slice().len() as f64), ("cheap_ships", f64::from(c.space[B::Cruiser as usize] + c.space[B::Destroyer as usize] + c.space[B::Fighter as usize])), ("dreadnoughts", f64::from(c.space[B::Dreadnought as usize])), ("ground", f64::from(c.ground[B::Infantry as usize]))]
    }
}
