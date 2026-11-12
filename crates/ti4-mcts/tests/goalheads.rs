//! The weird heads of `docs/MCTS_GOALHEADS.md`: each plays a short game with gp 1 without error, deterministically, and decides.

use ti4_engine_search::driver::Limits;
use ti4_mcts::seats::{NetCache, SeatSpec, TableGame, play_table};

const LIM: Limits = Limits { max_steps: 20_000, max_rounds: 3 };

fn table(seed: u64, first: &str) -> TableGame {
    let mut nets = NetCache::default();
    let mut specs = vec![SeatSpec::parse(first, &mut nets).unwrap()];
    specs.extend((0..3).map(|_| SeatSpec::Rule));
    play_table(seed, &specs, LIM, None).unwrap()
}

fn check(head: &str) -> TableGame {
    let spec = format!("goal({head},gp=1,gfrom=1,gs=1,gseed=5):rule");
    let a = table(21, &spec);
    let b = table(21, &spec);
    assert_eq!(a.error, None, "{head}");
    assert!(a.outcome.vp == b.outcome.vp && a.decisions == b.decisions, "{head}: deterministic");
    let g = &a.seats[0].goals[0];
    assert!(g.covered > 0, "{head}: covers some question: {g:?}");
    assert_eq!(g.fails, 0, "{head}: {g:?}");
    a
}

#[test]
fn starve_plays_and_takes_leadership() {
    let g = check("starve");
    let m: std::collections::BTreeMap<_, _> = g.seats[0].goals[0].end_metrics.iter().cloned().collect();
    assert!(m.contains_key("lead_held"));
}

#[test]
fn every_head_plays_a_game() {
    for head in ["factory", "raider", "warsun", "explorer", "frontline_pds", "leech", "techrush", "swarm", "doom"] {
        let g = check(head);
        assert!(!g.seats[0].goals[0].end_metrics.is_empty(), "{head}: metrics reported");
    }
}

/// A head that never fires (gp 0) plays the plain seat's game.
#[test]
fn heads_at_gp_zero_are_the_plain_seat() {
    let plain = table(11, "rule");
    for head in ["starve", "factory", "raider", "warsun", "explorer", "frontline_pds", "leech", "techrush", "swarm", "doom"] {
        let off = table(11, &format!("goal({head},gp=0):rule"));
        assert!(plain.outcome.vp == off.outcome.vp && plain.decisions == off.decisions, "{head}");
    }
}
