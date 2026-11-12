//! PDS II (Deep Space Cannon) at the frontline: research PDS II early, build PDS on planets near enemy units instead of at home.
//! Value: each own PDS counts by its hop distance to the nearest enemy unit (1 hop 2.0, 2 hops 1.2, farther 0.4), plus PDS II.
//! Levers: Construct (where the structure goes), Research (PDS II), Draft (Construction, Technology).

use ti4_engine_core::Seat;
use ti4_engine_core::choice::{Choice, Opt, strategy};
use ti4_engine_core::generated::{StrategyCard as C, Technology as T, UnitBaseType as B};
use ti4_engine_core::seen::Seen;
use ti4_engine_search::Position;
use ti4_mcts_features::kind::TreeKind;

use super::{GoalHead, common};

pub struct FrontlinePds;

fn weight(d: u32) -> f32 {
    match d {
        0 | 1 => 2.0,
        2 => 1.2,
        _ => 0.4,
    }
}

/// (distance of each own PDS to the nearest enemy).
fn pds_distances(seen: &Seen<'_>, seat: Seat) -> Vec<u32> {
    let dist = common::enemy_distance(seen, seat);
    let mut out = Vec::new();
    for s in seen.map_systems() {
        let sv = seen.system(s);
        for p in sv.planets().as_slice() {
            for u in sv.planet(*p).units.iter().filter(|u| u.owner() == seat && common::base(u.kind()) == B::Pds) {
                let _ = u;
                out.push(dist[s.index()]);
            }
        }
    }
    out
}

impl GoalHead for FrontlinePds {
    fn name(&self) -> &'static str {
        "frontline_pds"
    }

    fn covers(&self, kind: TreeKind) -> bool {
        matches!(kind, TreeKind::Construct | TreeKind::Research | TreeKind::Draft)
    }

    fn goal_value(&self, seen: &Seen<'_>, seat: Seat) -> f32 {
        pds_distances(seen, seat).into_iter().map(weight).sum::<f32>() + 1.5 * f32::from(common::owns(seen, seat, T::PDSII)) + 0.5 * seen.controlled_planets(seat).as_slice().len() as f32 + 0.5 * common::vp(seen, seat)
    }

    fn score_option(&self, pos: &Position, choice: &Choice, option: usize, seat: Seat) -> f32 {
        if let Some(t) = common::option_tech(choice, option) {
            return if t == T::PDSII { 5.0 } else { 0.0 };
        }
        if let Some(Opt::Strategy(strategy::Opt::Structure { pds, system, .. })) = choice.opts.as_slice().get(option) {
            if !*pds {
                return 0.0;
            }
            let d = common::enemy_distance(&pos.seen_for(seat), seat)[system.index()];
            return 3.0 * weight(d) / 2.0;
        }
        match common::option_card(choice, option) {
            Some(C::Construction | C::ConstructionBase | C::ConstructionThundersEdge) => 3.0,
            Some(C::Technology) => 1.0,
            _ => 0.0,
        }
    }

    fn metrics(&self, seen: &Seen<'_>, seat: Seat) -> Vec<(&'static str, f64)> {
        let d = pds_distances(seen, seat);
        let at = |lo: u32, hi: u32| d.iter().filter(|x| (lo..=hi).contains(x)).count() as f64;
        vec![("pds", d.len() as f64), ("pds_d1", at(0, 1)), ("pds_d2", at(2, 2)), ("pds_d3plus", at(3, u32::MAX)), ("pds_ii", f64::from(common::owns(seen, seat, T::PDSII)))]
    }
}
