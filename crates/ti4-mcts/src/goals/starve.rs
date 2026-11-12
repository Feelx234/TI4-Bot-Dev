//! The Leadership withholder: takes the Leadership card and plays its strategic action only after at least two enemies have passed, so
//! their strategy tokens are spent already (or the enemies that pass early cannot follow); it never passes with the card unused.
//! Levers: Draft (the card is wanted), Menu (the timing). Value: own tokens (the Leadership purchase fills the pools), a little VP.

use ti4_engine_core::Seat;
use ti4_engine_core::choice::Choice;
use ti4_engine_core::generated::StrategyCard;
use ti4_engine_core::seen::Seen;
use ti4_engine_search::Position;
use ti4_mcts_features::kind::TreeKind;

use super::{GoalHead, common};

/// Enemies that must have passed before the card is played.
const WAIT_PASSED: usize = 2;

pub struct Starve;

fn tokens(seen: &Seen<'_>, seat: Seat) -> f32 {
    seen.seat(seat).map_or(0.0, |v| (v.tactic_tokens + v.fleet_tokens + v.strategic_tokens) as f32)
}

fn enemies_passed(seen: &Seen<'_>, seat: Seat) -> usize {
    common::enemies(seen, seat).into_iter().filter(|s| seen.seat(*s).is_some_and(|v| v.passed)).count()
}

fn holds_unused_leadership(seen: &Seen<'_>, seat: Seat) -> bool {
    seen.seat(seat).is_some_and(|v| v.strategy_cards.contains(&StrategyCard::Leadership) && !v.exhausted_strategy_cards.contains(StrategyCard::Leadership))
}

impl GoalHead for Starve {
    fn name(&self) -> &'static str {
        "starve"
    }

    fn covers(&self, kind: TreeKind) -> bool {
        matches!(kind, TreeKind::Draft | TreeKind::Menu)
    }

    fn goal_value(&self, seen: &Seen<'_>, seat: Seat) -> f32 {
        let enemy: f32 = common::enemies(seen, seat).into_iter().map(|s| seen.seat(s).map_or(0.0, |v| v.strategic_tokens as f32)).sum();
        0.4 * tokens(seen, seat) - 0.15 * enemy + 0.5 * seen.seat(seat).map_or(0.0, |v| v.victory_points as f32)
    }

    fn score_option(&self, pos: &Position, choice: &Choice, option: usize, seat: Seat) -> f32 {
        let seen = pos.seen_for(seat);
        match tree_kind(choice) {
            Some(TreeKind::Draft) => f32::from(common::option_card(choice, option) == Some(StrategyCard::Leadership)) * 4.0,
            Some(TreeKind::Menu) if holds_unused_leadership(&seen, seat) => {
                let ready = enemies_passed(&seen, seat) >= WAIT_PASSED || common::enemies(&seen, seat).len() < WAIT_PASSED;
                if common::option_card(choice, option) == Some(StrategyCard::Leadership) {
                    if ready { 4.0 } else { -4.0 }
                } else if common::is_pass(choice, option) {
                    -6.0
                } else {
                    0.0
                }
            }
            _ => 0.0,
        }
    }

    fn metrics(&self, seen: &Seen<'_>, seat: Seat) -> Vec<(&'static str, f64)> {
        let v = seen.seat(seat);
        let lead = v.is_some_and(|v| v.strategy_cards.contains(&StrategyCard::Leadership));
        let used = v.is_some_and(|v| v.exhausted_strategy_cards.contains(StrategyCard::Leadership));
        let enemy: f32 = common::enemies(seen, seat).into_iter().map(|s| seen.seat(s).map_or(0.0, |v| v.strategic_tokens as f32)).sum();
        vec![
            ("lead_held", f64::from(lead)),
            ("lead_used", f64::from(lead && used)),
            ("enemies_passed", enemies_passed(seen, seat) as f64),
            ("my_tokens", f64::from(tokens(seen, seat))),
            ("enemy_strategic_tokens", f64::from(enemy) / 3.0),
        ]
    }
}

fn tree_kind(choice: &Choice) -> Option<TreeKind> {
    ti4_mcts_features::kind::tree_kind_of(choice)
}
