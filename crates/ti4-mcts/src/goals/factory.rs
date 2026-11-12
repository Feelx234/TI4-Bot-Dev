//! Production first: docks on every good planet, then spend everything on ships each turn. Value: 2 per space dock, 0.15 per resource
//! of fleet cost on the board, planets. Levers: Construct (docks), Draft (Construction), Research (production techs), Activate (the
//! lookahead sees what a production system adds).

use ti4_engine_core::Seat;
use ti4_engine_core::choice::{Choice, Opt, strategy};
use ti4_engine_core::generated::{StrategyCard as C, Technology as T, UnitBaseType as B};
use ti4_engine_core::query::economy::Spend;
use ti4_engine_core::seen::Seen;
use ti4_engine_search::Position;
use ti4_mcts_features::kind::TreeKind;

use super::{GoalHead, common};

pub struct Factory;

/// The cost in resources of the seat's units on the board (ships and ground forces; halves counted).
fn fleet_cost(seen: &Seen<'_>, seat: Seat) -> f32 {
    let mut halves = 0u32;
    for s in seen.map_systems() {
        let sv = seen.system(s);
        halves += sv.units().iter().filter(|p| p.owner() == seat).map(|p| u32::from(p.kind().data().cost_halves.unwrap_or(0))).sum::<u32>();
    }
    halves as f32 / 2.0
}

impl GoalHead for Factory {
    fn name(&self) -> &'static str {
        "factory"
    }

    fn covers(&self, kind: TreeKind) -> bool {
        matches!(kind, TreeKind::Construct | TreeKind::Draft | TreeKind::Research | TreeKind::Activate)
    }

    fn goal_value(&self, seen: &Seen<'_>, seat: Seat) -> f32 {
        let c = common::census(seen, seat);
        2.0 * c.ground[B::Spacedock as usize] as f32 + 0.15 * fleet_cost(seen, seat) + 0.4 * seen.controlled_planets(seat).as_slice().len() as f32 + 0.5 * common::vp(seen, seat)
    }

    fn score_option(&self, pos: &Position, choice: &Choice, option: usize, seat: Seat) -> f32 {
        if let Some(t) = common::option_tech(choice, option) {
            return if matches!(t, T::SarweenTools | T::SpaceDockII | T::FloatingFactoryII | T::ProductionBiomes) { 3.0 } else { 0.0 };
        }
        if let Some(Opt::Strategy(strategy::Opt::Structure { pds, planet, .. })) = choice.opts.as_slice().get(option) {
            return if *pds { -1.0 } else { 2.0 + 0.4 * pos.seen_for(seat).planet_value(*planet, Spend::Resources) as f32 };
        }
        match common::option_card(choice, option) {
            Some(C::Construction | C::ConstructionBase | C::ConstructionThundersEdge) => 3.0,
            Some(C::Warfare | C::WarfareThundersEdge) => 1.0,
            _ => 0.0,
        }
    }

    fn metrics(&self, seen: &Seen<'_>, seat: Seat) -> Vec<(&'static str, f64)> {
        let c = common::census(seen, seat);
        vec![("docks", f64::from(c.ground[B::Spacedock as usize])), ("fleet_cost", f64::from(fleet_cost(seen, seat))), ("ships", c.space.iter().sum::<u32>() as f64)]
    }
}
