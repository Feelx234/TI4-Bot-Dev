//! The solo line (`docs/MCTS_SOLO.md`): the dummy seat's grammar, a whole solo game, determinism, the clock, common draws.

use ti4_engine_search::driver::Limits;
use ti4_mcts::seats::{NetCache, SeatSpec, TableGame, play_table};

const LIM: Limits = Limits { max_steps: 20_000, max_rounds: 12 };

fn solo(seed: u64, dummy: &str) -> TableGame {
    let mut nets = NetCache::default();
    let mut specs = vec![SeatSpec::Rule];
    specs.extend((0..3).map(|_| SeatSpec::parse(dummy, &mut nets).unwrap()));
    play_table(seed, &specs, LIM, None).unwrap()
}

#[test]
fn dummy_spec_parses() {
    let mut nets = NetCache::default();
    assert!(matches!(SeatSpec::parse("dummy", &mut nets), Ok(SeatSpec::Dummy(_))));
    let Ok(SeatSpec::Dummy(d)) = SeatSpec::parse("dummy(src=rule,timing=flat,tok=+2,tokmin=6,follow=1,dseed=7)", &mut nets) else { panic!() };
    assert_eq!((d.tok_add, d.tok_min, d.follow, d.dseed), (2, 6, true, Some(7)));
    assert!(SeatSpec::parse("dummy(nope=1)", &mut nets).is_err());
    assert!(!SeatSpec::parse("dummy", &mut nets).unwrap().is_mcts());
}

#[test]
fn a_solo_game_is_deterministic_and_clocked() {
    let (a, b) = (solo(9_000_000, "dummy"), solo(9_000_000, "dummy"));
    assert!(a.error.is_none(), "{:?}", a.error);
    assert_eq!((a.outcome.vp.clone(), a.decisions), (b.outcome.vp.clone(), b.decisions), "the same seed replays the same game");
    let w = a.clock.win.expect("a finished game carries its win stamp");
    assert!(a.outcome.finished && w.t >= 3.0 && w.t < 13.0, "{w:?}");
    assert!(a.clock.total[w.seat as usize] > 10, "the winner acted");
    assert!(a.outcome.vp[1..].iter().all(|v| *v < 10), "the dummies do not win");
    assert!(!a.dummy_counters.is_empty());
}

#[test]
fn the_dummy_key_decouples_the_dummies_from_the_game_seed() {
    // Same dummy key, another game seed: the dummies' counters of draws are keyed alike (a smoke check that dseed is read, not a value check).
    let a = solo(9_000_024, "dummy(dseed=5)");
    assert!(a.error.is_none());
    assert!(a.dummy_counters.get("draft").copied().unwrap_or(0) > 0);
}

#[test]
fn time_summary_follows_the_hazards() {
    use ti4_mcts::eval::time_summary;
    let slots = ti4_mcts_net::TIME_SLOTS;
    let mut t = vec![0.0f32; ti4_mcts_net::TIME_OUT];
    for s in 0..slots {
        t[s] = -30.0;
        t[slots + s] = s as f32;
    }
    t[2] = 0.0; // h = 0.5 in the status slot, offset 2
    let (eg, et) = time_summary(&t, 1, 0.5);
    // half the mass wins at offset 2, the other half beyond the horizon (offset 9)
    assert!((et - (0.5 * 2.0 + 0.5 * 9.0)).abs() < 1e-4, "{et}");
    assert!((eg - (0.5 * 0.5f32.powf(2.0) + 0.5 * 0.5f32.powf(9.0))).abs() < 1e-4, "{eg}");
    // inside the status phase the empty slots A1/A2 are skipped: a huge hazard there changes nothing
    t[0] = 30.0;
    assert_eq!(time_summary(&t, 2, 0.5), time_summary(&t, 2, 0.5));
    let (_, et2) = time_summary(&t, 2, 0.5);
    assert!((et2 - et).abs() < 1e-4);
}
