//! The exploration and relic hunter: sends ships to unexplored systems and planets, collects relic fragments, plays the relic lottery.
//! Value: relics, fragments, exploration cards held, planets. Levers: Activate (the lookahead sees what exploring pays), Research
//! (propulsion for reach), Draft (Technology, Construction).

use ti4_engine_core::Seat;
use ti4_engine_core::choice::Choice;
use ti4_engine_core::generated::{StrategyCard as C, TechType};
use ti4_engine_core::query::tech::colour_type;
use ti4_engine_core::seen::Seen;
use ti4_engine_search::Position;
use ti4_mcts_features::kind::TreeKind;

use super::{GoalHead, common};

pub struct Explorer;

fn fragments(seen: &Seen<'_>, seat: Seat) -> f32 {
    seen.seat(seat).map_or(0.0, |v| v.relic_fragments.counts.iter().map(|c| f32::from(*c).max(0.0)).sum())
}

impl GoalHead for Explorer {
    fn name(&self) -> &'static str {
        "explorer"
    }

    fn covers(&self, kind: TreeKind) -> bool {
        matches!(kind, TreeKind::Activate | TreeKind::Research | TreeKind::Draft)
    }

    fn goal_value(&self, seen: &Seen<'_>, seat: Seat) -> f32 {
        let v = seen.seat(seat);
        3.0 * v.map_or(0.0, |v| v.relics.len() as f32) + 1.5 * fragments(seen, seat) + 0.7 * v.map_or(0.0, |v| v.exploration_cards.len() as f32) + 0.5 * seen.controlled_planets(seat).as_slice().len() as f32 + 0.5 * common::vp(seen, seat)
    }

    fn score_option(&self, _pos: &Position, choice: &Choice, option: usize, _seat: Seat) -> f32 {
        if let Some(t) = common::option_tech(choice, option) {
            return if colour_type(t) == Some(TechType::Propulsion) { 2.0 } else { 0.0 };
        }
        match common::option_card(choice, option) {
            Some(C::Technology | C::Construction | C::ConstructionBase | C::ConstructionThundersEdge) => 1.0,
            _ => 0.0,
        }
    }

    fn metrics(&self, seen: &Seen<'_>, seat: Seat) -> Vec<(&'static str, f64)> {
        let v = seen.seat(seat);
        vec![("relics", v.map_or(0.0, |v| v.relics.len() as f64)), ("fragments", f64::from(fragments(seen, seat))), ("explore_cards", v.map_or(0.0, |v| v.exploration_cards.len() as f64)), ("planets", seen.controlled_planets(seat).as_slice().len() as f64)]
    }
}
