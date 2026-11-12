//! The technology rush: take Technology, research everything, follow Technology secondaries. Value: technologies owned (unit
//! upgrades count extra). Levers: Research, Draft (Technology first), Secondary (follow the Technology card), Menu (strategic action).

use ti4_engine_core::Seat;
use ti4_engine_core::choice::{Ask, Choice, strategy};
use ti4_engine_core::generated::StrategyCard as C;
use ti4_engine_core::query::tech::is_unit_upgrade;
use ti4_engine_core::seen::Seen;
use ti4_engine_search::Position;
use ti4_mcts_features::kind::TreeKind;

use super::{GoalHead, common};

pub struct TechRush;

impl GoalHead for TechRush {
    fn name(&self) -> &'static str {
        "techrush"
    }

    fn covers(&self, kind: TreeKind) -> bool {
        matches!(kind, TreeKind::Research | TreeKind::Draft | TreeKind::Secondary | TreeKind::Menu)
    }

    fn goal_value(&self, seen: &Seen<'_>, seat: Seat) -> f32 {
        let Some(v) = seen.seat(seat) else { return 0.0 };
        let n = v.technologies.len() as f32;
        let up = v.technologies.iter().filter(|t| is_unit_upgrade(*t)).count() as f32;
        2.0 * n + 1.5 * up + 0.5 * common::vp(seen, seat)
    }

    fn score_option(&self, _pos: &Position, choice: &Choice, option: usize, _seat: Seat) -> f32 {
        match &choice.ask {
            Ask::Strategy(strategy::Ask::Follow { card, .. }) => return if *card == C::Technology && !common::is_decline(choice, option) { 3.0 } else { 0.0 },
            Ask::Turn(_) => return if common::option_card(choice, option) == Some(C::Technology) { 3.0 } else { 0.0 },
            _ => {}
        }
        match common::option_card(choice, option) {
            Some(C::Technology) => 4.0,
            Some(C::Warfare | C::WarfareThundersEdge) => 0.5,
            _ => 0.0,
        }
    }

    fn metrics(&self, seen: &Seen<'_>, seat: Seat) -> Vec<(&'static str, f64)> {
        let v = seen.seat(seat);
        vec![("techs", v.map_or(0.0, |v| v.technologies.len() as f64)), ("upgrades", v.map_or(0.0, |v| v.technologies.iter().filter(|t| is_unit_upgrade(*t)).count() as f64))]
    }
}
