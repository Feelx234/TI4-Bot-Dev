//! Goal heads (`docs/MCTS_GOALBOTS.md`): parsing, default-off equality, determinism, and a goal decision that differs from the rule bot's.

use ti4_engine_search::driver::Limits;
use ti4_mcts::seats::{NetCache, SeatSpec, TableGame, play_table};

const LIM: Limits = Limits { max_steps: 20_000, max_rounds: 3 };

fn table(seed: u64, first: &str) -> TableGame {
    let mut nets = NetCache::default();
    let mut specs = vec![SeatSpec::parse(first, &mut nets).unwrap()];
    specs.extend((0..3).map(|_| SeatSpec::Rule));
    play_table(seed, &specs, LIM, None).unwrap()
}

fn same(a: &TableGame, b: &TableGame) -> bool {
    a.outcome.vp == b.outcome.vp && a.decisions == b.decisions && a.steps == b.steps && a.outcome.round == b.outcome.round
}

#[test]
fn goal_wrapper_parses() {
    let mut nets = NetCache::default();
    let Ok(SeatSpec::Goal(g)) = SeatSpec::parse("goal(land_grab,gp=0.5,gseed=3,gfrom=2|3,gs=1):mcts:eval=uniform,sims=8/2", &mut nets) else { panic!() };
    assert_eq!((g.spec.gp, g.spec.gseed, g.spec.from.clone(), g.spec.samples), (0.5, 3, vec![2, 3], 1));
    assert!(g.inner.is_mcts());
    let Ok(SeatSpec::Goal(g)) = SeatSpec::parse("goal(land_grab):rule", &mut nets) else { panic!() };
    assert_eq!((g.spec.gp, g.spec.from.clone()), (0.5, vec![2]), "defaults gp 0.5, gfrom 2");
    assert!(matches!(g.inner, SeatSpec::Rule));
    let Ok(SeatSpec::Goal(g)) = SeatSpec::parse("goal(land_grab,gp=0.3):goal(land_grab,gp=0.2):rule", &mut nets) else { panic!() };
    assert!(matches!(g.inner, SeatSpec::Goal(_)), "stacked");
    assert!(SeatSpec::parse("goal(nope):rule", &mut nets).is_err());
    assert!(SeatSpec::parse("goal(land_grab,gfrom=5):rule", &mut nets).is_err());
    assert!(SeatSpec::parse("goal(land_grab,gp=x):rule", &mut nets).is_err());
    assert!(SeatSpec::parse("goal(land_grab):bogus", &mut nets).is_err());
    assert!(SeatSpec::parse("goal(land_grab,gp=0.5", &mut nets).is_err());
    assert!(SeatSpec::parse("mcts:goal=land_grab", &mut nets).is_err(), "no goal keys inside an mcts spec");
}

/// A goal seat that never fires (gp 0) is the plain seat: the same game, decision for decision, on a rule base and a search base.
#[test]
fn default_off_is_the_plain_seat() {
    for seed in [11u64, 12] {
        let plain = table(seed, "mcts:eval=rule,sims=4/2");
        let off = table(seed, "goal(land_grab,gp=0):mcts:eval=rule,sims=4/2");
        assert_eq!(plain.error, None);
        assert!(same(&plain, &off), "seed {seed}");
        assert!(same(&table(seed, "rule"), &table(seed, "goal(land_grab,gp=0):rule")), "seed {seed} rule base");
    }
}

#[test]
fn goal_play_is_deterministic_and_visible() {
    let spec = "goal(land_grab,gp=1,gfrom=1,gs=1,gseed=5):rule";
    let a = table(21, spec);
    let b = table(21, spec);
    assert_eq!(a.error, None);
    assert!(same(&a, &b), "same spec, same game");
    let g = &a.seats[0].goals[0];
    assert!(g.covered > 0 && g.goal_decisions > 0, "the goal decided: {g:?}");
    assert!(g.differs_from_rule > 0, "and sometimes otherwise than the rule bot: {g:?}");
    assert_eq!(g.fails, 0, "{g:?}");
    // gfrom after the cap: the goal never fires.
    let late = table(21, "goal(land_grab,gp=1,gfrom=4,gs=1):rule");
    assert_eq!(late.seats[0].goals[0].goal_decisions, 0);
}

/// The wrapper composes over a search base (and stacked): same determinism, goal decisions happen, search decisions go on.
#[test]
fn goal_over_a_search_base_and_stacked() {
    let spec = "goal(land_grab,gp=1,gfrom=1,gs=1):mcts:eval=rule,sims=4/2";
    let a = table(31, spec);
    let b = table(31, spec);
    assert_eq!(a.error, None);
    assert!(same(&a, &b));
    assert!(a.seats[0].goals[0].goal_decisions > 0 && a.seats[0].counts.searched > 0, "{:?}", a.seats[0]);
    let st = table(31, "goal(land_grab,gp=0.5,gfrom=1,gs=1):goal(land_grab,gp=0.5,gfrom=1,gs=1,gseed=9):rule");
    assert_eq!(st.error, None);
    assert_eq!(st.seats[0].goals.len(), 2);
}

/// The hand-back: `guntil` ends the goal at its round, `ghand` as soon as a seat has that many points; both recorded, and the goal
/// decides nothing afterwards.
#[test]
fn control_is_handed_back() {
    let run = |spec: &str, rounds: u32| {
        let mut nets = NetCache::default();
        let mut specs = vec![SeatSpec::parse(spec, &mut nets).unwrap()];
        specs.extend((0..3).map(|_| SeatSpec::Rule));
        play_table(21, &specs, Limits { max_steps: 20_000, max_rounds: rounds }, None).unwrap()
    };
    let by_round = run("goal(land_grab,gp=1,gfrom=1,guntil=4,ghand=0,gs=1):rule", 4);
    let g = &by_round.seats[0].goals[0];
    assert_eq!((g.handback_round, g.handback_why), (4, "round"), "{g:?}");
    let by_vp = run("goal(land_grab,gp=1,gfrom=1,guntil=8,ghand=1,gs=1):rule", 3);
    let g = &by_vp.seats[0].goals[0];
    assert_eq!(g.handback_why, "vp", "{g:?}");
    let never = run("goal(land_grab,gp=1,gfrom=1,guntil=8,ghand=0,gs=1):rule", 3);
    let h = &never.seats[0].goals[0];
    assert_eq!(h.handback_round, 0);
    assert!(h.goal_decisions > g.goal_decisions, "the goal stopped driving at the hand-back: {} vs {}", h.goal_decisions, g.goal_decisions);
    let mut nets = NetCache::default();
    assert!(SeatSpec::parse("goal(land_grab,guntil=3):rule", &mut nets).is_err());
    assert!(SeatSpec::parse("goal(land_grab,guntil=5|6|7,ghand=8):rule", &mut nets).is_ok());
}
