//! The land-grab head: maximise the number of planets under control, each weighted a little by its value.

use ti4_engine_core::Seat;
use ti4_engine_core::query::economy::Spend;
use ti4_engine_core::seen::Seen;

use super::GoalHead;

/// Weight of a planet's resources plus influence on top of the 1.0 a planet counts.
const VALUE_WEIGHT: f32 = 0.15;

pub struct LandGrab;

impl GoalHead for LandGrab {
    fn name(&self) -> &'static str {
        "land_grab"
    }

    fn goal_value(&self, seen: &Seen<'_>, seat: Seat) -> f32 {
        seen.controlled_planets(seat).as_slice().iter().map(|(_, p)| 1.0 + VALUE_WEIGHT * (seen.planet_value(*p, Spend::Resources) + seen.planet_value(*p, Spend::Influence)) as f32).sum()
    }

    fn metrics(&self, seen: &Seen<'_>, seat: Seat) -> Vec<(&'static str, f64)> {
        let c = seen.controlled_planets(seat);
        let (r, i) = c.as_slice().iter().fold((0, 0), |(r, i), (_, p)| (r + seen.planet_value(*p, Spend::Resources), i + seen.planet_value(*p, Spend::Influence)));
        vec![("planets", c.as_slice().len() as f64), ("resources", r as f64), ("influence", i as f64)]
    }
}
