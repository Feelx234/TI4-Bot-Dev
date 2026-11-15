//! The reach cache (`docs/MCTS_REACH_CACHE.md`): a cache hit gives exactly the columns of a recompute, every kind of change that moves a seat's
//! reach changes the reach facts (so the table is recomputed), changes that cannot move it (gold, commodities, a hand) do not.

use ti4_engine_core::choice::Choice;
use ti4_engine_core::generated::{Technology, Unit};
use ti4_engine_core::seen::reach_sig::ReachFacts;
use ti4_engine_core::seen::Seen;
use ti4_engine_core::state::{CoreState, Piece};
use ti4_mcts_features::encode::{Encoded, Encoder, Frame};
use ti4_mcts_features::reach_cache::{self, Mode};
use ti4_mcts_lab::{rule_bot, start, Asked, Decide, Table};

struct All(Vec<(CoreState, Choice)>);

impl Decide for All {
    fn decide(&mut self, t: &Table, a: &Asked<'_>) -> Result<usize, String> {
        if a.choice.opts.len() >= 2 {
            self.0.push((a.at.clone(), a.choice.clone()));
        }
        Ok(rule_bot(t, a).0)
    }
}

fn game(seed: u64) -> (Table, Vec<(CoreState, Choice)>) {
    let (t, mut pos) = start(&ti4_mcts_lab::spec(seed)).expect("the table builds");
    let mut all = All(Vec::new());
    let _ = ti4_mcts_lab::play(&t, &mut pos, &mut all, 6000, 12, |_, _| {});
    (t, all.0)
}

fn enc(t: &Table, core: &CoreState, choice: &Choice, version: u32, e: &mut Encoder) -> Encoded {
    let _ = version;
    e.encode(&Seen::new(core, t.kernel, choice.actor), choice)
}

/// Every position of three games, v4 and v5, cache in verify mode (each hit recomputed and compared inside) against the cache off; twice over,
/// so that the second pass is all hits.
#[test]
fn a_hit_gives_the_columns_of_a_recompute() {
    for seed in [11, 12, 13] {
        let (t, all) = game(seed);
        for version in [4u32, 5] {
            reach_cache::set_mode(Some(Mode::Off));
            let mut e0 = Encoder::with_version(version);
            let reference: Vec<Encoded> = all.iter().map(|(c, ch)| enc(&t, c, ch, version, &mut e0)).collect();
            reach_cache::set_mode(Some(Mode::Verify(1 << 20)));
            let mut e1 = Encoder::with_version(version);
            for pass in 0..2 {
                for (i, (c, ch)) in all.iter().enumerate() {
                    assert!(enc(&t, c, ch, version, &mut e1) == reference[i], "seed {seed} v{version} pass {pass} position {i}");
                }
            }
            let s = reach_cache::take_stats();
            assert!(s.hits >= s.misses && s.verified == s.hits, "{s:?}");
        }
    }
    reach_cache::set_mode(None);
}

fn some_position() -> (Table, CoreState, Choice) {
    for seed in 11..20 {
        let (t, all) = game(seed);
        if let Some((c, ch)) = all.into_iter().find(|(c, ch)| c.meta().round >= 3 && ch.opts.len() >= 2) {
            return (t, c, ch);
        }
    }
    panic!("no position");
}

fn facts(t: &Table, core: &CoreState, ch: &Choice) -> ReachFacts {
    Seen::new(core, t.kernel, ch.actor).reach_facts()
}

/// Each change that can move a reach changes the facts; with the table cached from the original, the changed position's columns are those of a
/// cold encode (the verify mode would panic on a stale hit).
#[test]
fn every_reach_changing_action_invalidates() {
    let (t, core, ch) = some_position();
    let base = facts(&t, &core, &ch);
    assert!(base == facts(&t, &core, &ch));
    let f = Frame::new(&Seen::new(&core, t.kernel, ch.actor), ch.actor);
    let seats = f.seats.clone();
    let sys = f.systems.iter().copied().find(|s| core.board().sys(*s).units.as_slice().iter().any(|p| p.owner() == seats[1])).expect("a rival ship");
    let other = f.systems.iter().copied().find(|s| *s != sys).unwrap();

    let mut changes: Vec<(&str, CoreState)> = Vec::new();
    let mut c = core.clone();
    c.board_mut().sys_mut(other).units.push(Piece::new(Unit::DestroyerI, seats[2]));
    changes.push(("a ship arrives (move / production)", c));
    let mut c = core.clone();
    let cell = c.board_mut().sys_mut(sys);
    let keep: Vec<Piece> = cell.units.as_slice().iter().copied().filter(|p| p.owner() != seats[1]).collect();
    cell.units.clear();
    for p in keep {
        cell.units.push(p);
    }
    changes.push(("the rival's units leave / die (move, combat, retreat)", c));
    let mut c = core.clone();
    c.board_mut().sys_mut(other).cmd.insert(seats[1]);
    changes.push(("a command token is placed (activation)", c));
    let mut c = core.clone();
    c.board_mut().sys_mut(sys).cmd.remove(seats[1]);
    c.board_mut().sys_mut(other).cmd.insert(seats[0]);
    changes.push(("a command token moves (status phase return, activation)", c));
    let mut c = core.clone();
    c.players_mut().by_seat_mut(seats[1]).unwrap().tech.owned.insert(Technology::LightWaveDeflector);
    changes.push(("a technology is researched", c));
    let mut c = core.clone();
    c.meta_mut().activation_seq += 1;
    changes.push(("a new activation (every this-activation effect)", c));
    let mut c = core.clone();
    for q in &seats {
        c.players_mut().by_seat_mut(*q).unwrap().timers.gravity_drive_used_activation = ti4_engine_core::containers::Opt32::some(core.meta().activation_seq);
    }
    changes.push(("Gravity Drive used", c));
    let mut c = core.clone();
    for q in &seats {
        c.players_mut().by_seat_mut(*q).unwrap().card_timers.move_bonus_activation = ti4_engine_core::containers::Opt32::some(core.meta().activation_seq);
    }
    changes.push(("Flank Speed played", c));
    let mut c = core.clone();
    c.meta_mut().round += 1;
    changes.push(("the next round (Nomad)", c));
    let mut c = core.clone();
    c.meta_mut().ion_storm = Some((sys, ti4_engine_core::generated::Wormhole::Alpha));
    changes.push(("the ion storm turns", c));

    reach_cache::set_mode(Some(Mode::Verify(1 << 16)));
    let mut warm = Encoder::with_version(5);
    let _ = enc(&t, &core, &ch, 5, &mut warm);
    for (what, changed) in &changes {
        assert!(facts(&t, changed, &ch) != base, "{what}: the facts must change");
        // The cache holds the original; the changed position must be recomputed, not served.
        reach_cache::set_mode(Some(Mode::Off));
        let cold = enc(&t, changed, &ch, 5, &mut Encoder::with_version(5));
        reach_cache::set_mode(Some(Mode::Verify(1 << 16)));
        let _ = enc(&t, &core, &ch, 5, &mut warm);
        assert!(enc(&t, changed, &ch, 5, &mut warm) == cold, "{what}: stale columns");
    }
    reach_cache::set_mode(None);
}

#[test]
fn changes_that_cannot_move_a_reach_keep_the_facts() {
    let (t, core, ch) = some_position();
    let base = facts(&t, &core, &ch);
    let seat = ch.actor;
    let mut c = core.clone();
    {
        let p = c.players_mut().by_seat_mut(seat).unwrap();
        p.econ.trade_goods += 3;
        p.econ.commodities = 0;
        p.econ.victory_points += 1;
    }
    assert!(facts(&t, &c, &ch) == base, "gold, commodities and points do not move a ship");
    let mut c = core.clone();
    c.players_mut().by_seat_mut(seat).unwrap().tech.exhausted.insert(Technology::GravityDrive);
    assert!(facts(&t, &c, &ch) == base, "no movement rule reads a technology's exhaustion");
    let mut c = core.clone();
    c.meta_mut().turn_seq += 5;
    assert!(facts(&t, &c, &ch) == base, "the turn counter alone does not");
}
