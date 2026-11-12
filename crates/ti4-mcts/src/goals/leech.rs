//! The secondary leech: follows every secondary it can, drafts Diplomacy, Politics, Trade and Technology (cards whose secondary is cheap
//! and always useful). Value: technologies + planets + VP, minus an empty strategy pool. Levers: Draft, Secondary, Menu (strategic action first).

use ti4_engine_core::Seat;
use ti4_engine_core::choice::{Ask, Choice, strategy};
use ti4_engine_core::generated::StrategyCard as C;
use ti4_engine_core::seen::Seen;
use ti4_engine_search::Position;
use ti4_mcts_features::kind::TreeKind;

use super::{GoalHead, common};

pub struct Leech;

fn wanted(c: C) -> bool {
    matches!(c, C::DiplomacyBase | C::DiplomacyCodex | C::Politics | C::Trade | C::Technology)
}

impl GoalHead for Leech {
    fn name(&self) -> &'static str {
        "leech"
    }

    fn covers(&self, kind: TreeKind) -> bool {
        matches!(kind, TreeKind::Draft | TreeKind::Secondary | TreeKind::Menu)
    }

    fn goal_value(&self, seen: &Seen<'_>, seat: Seat) -> f32 {
        let v = seen.seat(seat);
        let pool = v.map_or(0, |v| v.strategic_tokens);
        0.7 * v.map_or(0.0, |v| v.technologies.len() as f32) + 0.5 * seen.controlled_planets(seat).as_slice().len() as f32 + 0.7 * common::vp(seen, seat) + if pool == 0 { -1.0 } else { 0.0 }
    }

    fn score_option(&self, _pos: &Position, choice: &Choice, option: usize, _seat: Seat) -> f32 {
        match &choice.ask {
            Ask::Strategy(strategy::Ask::Follow { .. } | strategy::Ask::CrisisPact { .. }) => f32::from(!common::is_decline(choice, option)) * 3.0,
            Ask::Turn(_) => if common::option_card(choice, option).is_some() { 2.0 } else { 0.0 },
            _ => common::option_card(choice, option).map_or(0.0, |c| if wanted(c) { 2.5 } else { 0.0 }),
        }
    }

    fn metrics(&self, seen: &Seen<'_>, seat: Seat) -> Vec<(&'static str, f64)> {
        let v = seen.seat(seat);
        vec![("strategic_tokens", v.map_or(0.0, |v| f64::from(v.strategic_tokens))), ("techs", v.map_or(0.0, |v| v.technologies.len() as f64)), ("cards_exhausted", v.map_or(0.0, |v| v.exhausted_strategy_cards.len() as f64))]
    }
}
