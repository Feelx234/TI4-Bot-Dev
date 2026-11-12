//! Fighter maxing with upgraded carriers: Fighter II, Carrier II and capacity techs, carriers loaded with fighters.
//! Value: fighters + 2 per carrier + upgrade bonuses. Levers: Research (the upgrades), Draft (Technology, Construction, Warfare), Activate.

use ti4_engine_core::Seat;
use ti4_engine_core::choice::Choice;
use ti4_engine_core::generated::{StrategyCard as C, Technology as T, UnitBaseType as B};
use ti4_engine_core::seen::Seen;
use ti4_engine_search::Position;
use ti4_mcts_features::kind::TreeKind;

use super::{GoalHead, common};

pub struct Swarm;

impl GoalHead for Swarm {
    fn name(&self) -> &'static str {
        "swarm"
    }

    fn covers(&self, kind: TreeKind) -> bool {
        matches!(kind, TreeKind::Activate | TreeKind::Research | TreeKind::Draft)
    }

    fn goal_value(&self, seen: &Seen<'_>, seat: Seat) -> f32 {
        let c = common::census(seen, seat);
        let up = |t| f32::from(common::owns(seen, seat, t));
        c.space[B::Fighter as usize] as f32 + 2.0 * c.space[B::Carrier as usize] as f32 + 3.0 * up(T::FighterII) + 2.0 * (up(T::CarrierII) + up(T::AdvancedCarrierII)) + 0.5 * common::vp(seen, seat)
            + 0.3 * seen.controlled_planets(seat).as_slice().len() as f32
    }

    fn score_option(&self, _pos: &Position, choice: &Choice, option: usize, _seat: Seat) -> f32 {
        match common::option_tech(choice, option) {
            Some(T::FighterII) => return 4.0,
            Some(T::CarrierII | T::AdvancedCarrierII) => return 3.0,
            Some(T::FleetLogistics) => return 1.0,
            Some(_) => return 0.0,
            None => {}
        }
        match common::option_card(choice, option) {
            Some(C::Technology | C::Construction | C::ConstructionBase | C::ConstructionThundersEdge | C::Warfare | C::WarfareThundersEdge) => 1.5,
            _ => 0.0,
        }
    }

    fn metrics(&self, seen: &Seen<'_>, seat: Seat) -> Vec<(&'static str, f64)> {
        let c = common::census(seen, seat);
        let up = |t| f64::from(common::owns(seen, seat, t));
        vec![("fighters", f64::from(c.space[B::Fighter as usize])), ("carriers", f64::from(c.space[B::Carrier as usize])), ("fighter_ii", up(T::FighterII)), ("carrier_ii", up(T::CarrierII) + up(T::AdvancedCarrierII)), ("ships", c.space.iter().sum::<u32>() as f64)]
    }
}
