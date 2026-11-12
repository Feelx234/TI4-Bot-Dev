//! The war sun rush: research the War Sun technology (colour prerequisites from the card data), save for and build war suns, stack them.
//! Value: 4 per war sun + the progress toward the War Sun prerequisites + the technology itself. Levers: Research (prerequisite colours
//! first, then War Sun), Draft (Technology, Warfare, Construction), Activate (lookahead sees the stack).

use ti4_engine_core::Seat;
use ti4_engine_core::choice::Choice;
use ti4_engine_core::generated::{StrategyCard as C, Technology as T, UnitBaseType as B};
use ti4_engine_core::query::tech::{colour_index, colour_type, colours_of, prerequisites};
use ti4_engine_core::seen::Seen;
use ti4_engine_search::Position;
use ti4_mcts_features::kind::TreeKind;

use super::{GoalHead, common};

pub struct WarSun;

/// (needed, held) colours toward the War Sun technology.
fn deficit(seen: &Seen<'_>, seat: Seat) -> [i32; 4] {
    let need = prerequisites(T::WarSun);
    let have = seen.seat(seat).map_or([0; 4], |v| colours_of(&v.technologies));
    std::array::from_fn(|i| i32::from(need[i]) - i32::from(have[i]))
}

impl GoalHead for WarSun {
    fn name(&self) -> &'static str {
        "warsun"
    }

    fn covers(&self, kind: TreeKind) -> bool {
        matches!(kind, TreeKind::Activate | TreeKind::Research | TreeKind::Draft)
    }

    fn goal_value(&self, seen: &Seen<'_>, seat: Seat) -> f32 {
        let c = common::census(seen, seat);
        let need: i32 = prerequisites(T::WarSun).iter().map(|n| i32::from(*n)).sum();
        let open: i32 = deficit(seen, seat).iter().map(|d| (*d).max(0)).sum();
        4.0 * c.space[B::Warsun as usize] as f32 + 1.5 * (need - open) as f32 / (need.max(1)) as f32 * 2.0 + 3.0 * f32::from(common::owns(seen, seat, T::WarSun)) + 0.5 * common::vp(seen, seat) + 0.3 * seen.controlled_planets(seat).as_slice().len() as f32
    }

    fn score_option(&self, pos: &Position, choice: &Choice, option: usize, seat: Seat) -> f32 {
        if let Some(t) = common::option_tech(choice, option) {
            if t == T::WarSun || t == T::PrototypeWarSunII {
                return 6.0;
            }
            let d = deficit(&pos.seen_for(seat), seat);
            return colour_type(t).and_then(colour_index).map_or(0.0, |i| if d[i] > 0 { 3.0 } else { 0.0 });
        }
        match common::option_card(choice, option) {
            Some(C::Technology | C::Warfare | C::WarfareThundersEdge | C::Construction | C::ConstructionBase | C::ConstructionThundersEdge) => 1.5,
            _ => 0.0,
        }
    }

    fn metrics(&self, seen: &Seen<'_>, seat: Seat) -> Vec<(&'static str, f64)> {
        let c = common::census(seen, seat);
        let open: i32 = deficit(seen, seat).iter().map(|d| (*d).max(0)).sum();
        vec![("warsuns", f64::from(c.space[B::Warsun as usize])), ("warsun_tech", f64::from(common::owns(seen, seat, T::WarSun))), ("prereq_open", f64::from(open)), ("dreadnoughts", f64::from(c.space[B::Dreadnought as usize]))]
    }
}
