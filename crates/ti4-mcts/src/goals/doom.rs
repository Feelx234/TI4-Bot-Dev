//! The dreadnought doom stack: keep the heavy hulls (dreadnoughts, flagship, war suns) in ONE system and use that stack; value is the
//! hull weight of the largest stack minus a penalty for ships spread elsewhere. Levers: Activate (lookahead sees the stack move),
//! Research (Dreadnought II), Draft (Warfare, Technology, Construction).

use ti4_engine_core::Seat;
use ti4_engine_core::choice::Choice;
use ti4_engine_core::generated::{StrategyCard as C, Technology as T, UnitBaseType as B};
use ti4_engine_core::seen::Seen;
use ti4_engine_search::Position;
use ti4_mcts_features::kind::TreeKind;

use super::{GoalHead, common};

pub struct Doom;

impl GoalHead for Doom {
    fn name(&self) -> &'static str {
        "doom"
    }

    fn covers(&self, kind: TreeKind) -> bool {
        matches!(kind, TreeKind::Activate | TreeKind::Research | TreeKind::Draft)
    }

    fn goal_value(&self, seen: &Seen<'_>, seat: Seat) -> f32 {
        let c = common::census(seen, seat);
        let max = c.stacks.iter().map(|s| s.1).fold(0.0, f32::max);
        let total: f32 = c.stacks.iter().map(|s| s.1).sum();
        max - 0.3 * (total - max) + 0.5 * seen.controlled_planets(seat).as_slice().len() as f32 + 0.5 * common::vp(seen, seat)
    }

    fn score_option(&self, _pos: &Position, choice: &Choice, option: usize, _seat: Seat) -> f32 {
        match common::option_tech(choice, option) {
            Some(T::DreadnoughtII | T::SuperDreadnoughtII | T::WarSun | T::PrototypeWarSunII) => return 2.0,
            Some(_) => return 0.0,
            None => {}
        }
        match common::option_card(choice, option) {
            Some(C::Warfare | C::WarfareThundersEdge | C::Technology | C::Construction | C::ConstructionBase | C::ConstructionThundersEdge) => 1.5,
            _ => 0.0,
        }
    }

    fn metrics(&self, seen: &Seen<'_>, seat: Seat) -> Vec<(&'static str, f64)> {
        let c = common::census(seen, seat);
        let max = c.stacks.iter().map(|s| s.1).fold(0.0, f32::max);
        vec![("dreadnoughts", f64::from(c.space[B::Dreadnought as usize])), ("flagship", f64::from(c.space[B::Flagship as usize])), ("stack_max", f64::from(max)), ("ships", c.space.iter().sum::<u32>() as f64)]
    }
}
