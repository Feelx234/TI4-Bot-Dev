//! Tests of the waste detectors on real positions (rule-bot games of the MCTS setup): every option the detectors call dead is played
//! out and must change nothing, and every activation or follow that did change something must have been kept (no legitimate use pruned).

use ti4_engine_core::choice::{Ask, Choice, Opt, strategy};
use ti4_engine_core::state::Phase;
use ti4_engine_search::agent::{RuleBotAgent, SeatAgent};
use ti4_engine_search::{Node as PosNode, Position, mcts_spec, start};
use ti4_mcts_features::filter;

use crate::value::SEATS;
use crate::waste::{self, ActCx, NodeWaste, Snap, WasteCfg, live_reasons};

/// Play `pos` (a play-mode copy) with the rule bot until the action that was just begun is over (a turn question, another phase or
/// round, the end; an activation also ends at Thunder's Edge Warfare's redistribution or a follower's question). Returns whether a combat die was rolled on the way.
fn finish(pos: &mut Position, round: u32) -> bool {
    finish_as(pos, round, true)
}

fn finish_as(pos: &mut Position, round: u32, activation: bool) -> bool {
    let mut bot = RuleBotAgent::seeing();
    let mut rolled = false;
    for _ in 0..2_000 {
        let PosNode::Decide(choice) = pos.node() else { return rolled };
        let over = pos.round() != round || matches!(choice.ask, Ask::Turn(_) | Ask::Strategy(strategy::Ask::Draft)) || (activation && waste::ends_activation(&choice.ask)) || pos.seen().is_some_and(|s| s.phase() != Phase::Action);
        if over {
            return rolled;
        }
        let choice = choice.clone();
        let d = bot.decide(pos, &choice).unwrap();
        pos.apply(d).unwrap();
        rolled |= pos.rolled().iter().any(|(r, _)| ti4_engine_search::chance::is_hit_node(r));
    }
    panic!("the action did not end");
}

/// Walk the rule-bot game of `seed` and call `at` at every question (before the bot answers it).
fn walk(seed: u64, mut at: impl FnMut(&Position, &Choice)) {
    let mut pos = start(&mcts_spec(seed)).unwrap();
    let mut bot = RuleBotAgent::seeing();
    let mut n = 0;
    while let PosNode::Decide(choice) = pos.node() {
        let choice = choice.clone();
        at(&pos, &choice);
        let d = bot.decide(&pos, &choice).unwrap();
        pos.apply(d).unwrap();
        n += 1;
        if n > 6_000 || pos.round() > 5 {
            break;
        }
    }
}

const SEEDS: [u64; 3] = [1_000_000, 1_000_001, 1_000_002];

#[test]
fn a_dead_activation_changes_nothing_and_a_useful_one_is_never_dead() {
    let (mut dead_checked, mut useful_checked, mut new_pruned, mut reach_missed) = (0, 0, 0, 0);
    for seed in SEEDS.iter().copied().chain([1_000_003, 1_000_004, 1_000_005]) {
        walk(seed, |pos, choice| {
            if !filter::is_activation(&choice.ask) {
                return;
            }
            let me = choice.actor;
            let seen = pos.seen().unwrap();
            let cx = ActCx::of(&seen, me);
            let kept = filter::activate_on(&seen, choice, &cx.board);
            for (i, o) in choice.opts.iter().enumerate() {
                let Some(system) = filter::system_of(o) else { continue };
                let live = live_reasons(&seen, me, system, &cx);
                let mut p = pos.fork();
                let pre = Snap::of(&p);
                p.answer(choice.pick(i).unwrap()).unwrap();
                let rolled = finish(&mut p, pos.round());
                let mut post = Snap::of(&p);
                // Dice rolled with no effect (an enemy SPACE CANNON with nothing to hit) change nothing either; a point LOST (Support for
                // the Throne returned on activating its owner's system) is no use either.
                let s = usize::from(me.0);
                post.vp[s] = post.vp[s].max(pre.vp[s]);
                // An action card played for nothing (the rule bot's Flank Speed with nothing to move) is no use of the activation.
                post.hand[s] = post.hand[s].max(pre.hand[s]);
                let changed = !pre.same_for(&post, s);
                if live == 0 && changed && kept.why[i] != 0 {
                    let dump = |q: &Position| -> Vec<String> {
                        let seen = q.seen_for(me);
                        let mut out = Vec::new();
                        for sys in seen.map_systems() {
                            let v = seen.system(sys);
                            for u in v.units() {
                                out.push(format!("{sys:?}: {:?} {:?}", u.owner(), u.kind()));
                            }
                            for pl in v.planets().as_slice() {
                                for u in v.planet(*pl).units {
                                    out.push(format!("{sys:?}/{pl:?}: {:?} {:?}", u.owner(), u.kind()));
                                }
                            }
                        }
                        out.sort();
                        out
                    };
                    let (a, b) = (dump(pos), dump(&p));
                    let gone: Vec<&String> = a.iter().filter(|x| !b.contains(x)).collect();
                    let new: Vec<&String> = b.iter().filter(|x| !a.contains(x)).collect();
                    eprintln!("DIFF seat {me:?}: gone {gone:?} new {new:?}");
                }
                if live == 0 && kept.why[i] != 0 {
                    // Dropped by the waste detector beyond the hard filter (PRODUCE without money, SHOOT without a target).
                    assert!(!changed, "seed {seed}: system {system:?} (filter {}, resources {}) was called dead but the rule bot did something there: rolled {rolled}\n{pre:?}\n{post:?}", kept.why[i], cx.resources);
                    dead_checked += 1;
                    new_pruned += 1;
                } else if live == 0 {
                    // Dropped by the hard filter itself (no reason at all): its reach is not exact (`Seen::movable_into` misses some moves).
                    dead_checked += 1;
                    reach_missed += usize::from(changed);
                } else if changed {
                    useful_checked += 1;
                }
            }
        });
    }
    eprintln!("dead options checked {dead_checked}, beyond the hard filter {new_pruned}, hard-filter drops the rule bot used {reach_missed}, useful {useful_checked}");
    assert!(reach_missed * 20 < dead_checked, "the reach misses too many moves: {reach_missed} of {dead_checked}");
    assert!(dead_checked > 20, "dead options checked: {dead_checked}");
    assert!(useful_checked > 20, "useful options checked: {useful_checked}");
    assert!(new_pruned > 0, "no option of the hard filter was called dead (PRODUCE without money / SHOOT without a target)");
}

#[test]
fn a_useful_real_activation_was_live() {
    // Every activation the rule bot made that changed something: the detector had kept its system.
    let mut n = 0;
    for seed in SEEDS {
        walk(seed, |pos, choice| {
            if !filter::is_activation(&choice.ask) {
                return;
            }
            let mut bot = RuleBotAgent::seeing();
            let d = bot.decide(pos, choice).unwrap();
            let pick = pos.resolve(&d.answer).unwrap();
            let i = (0..choice.opts.len()).find(|i| choice.pick(*i) == Some(pick)).unwrap();
            let Some(system) = choice.opts.as_slice().get(i).and_then(filter::system_of) else { return };
            let mut p = pos.fork();
            let pre = Snap::of(&p);
            p.apply(d).unwrap();
            let rolled = finish(&mut p, pos.round());
            if rolled || !pre.same_for(&Snap::of(&p), usize::from(choice.actor.0)) {
                let seen = pos.seen().unwrap();
                let cx = ActCx::of(&seen, choice.actor);
                assert_ne!(live_reasons(&seen, choice.actor, system, &cx), 0, "seed {seed}: a useful activation of {system:?} was called dead");
                n += 1;
            }
        });
    }
    assert!(n > 20);
}

#[test]
fn a_dead_follow_yields_nothing_and_the_decline_stays() {
    let cfg = WasteCfg { prune: true, ..WasteCfg::default() };
    let mut follows = 0;
    for seed in SEEDS.iter().chain(&[1_000_003, 1_000_004]) {
        walk(*seed, |pos, choice| {
            let Some(card) = waste::token_follow(&choice.ask) else { return };
            follows += 1;
            let dead = waste::follow_dead(pos, choice.actor, card);
            let base: Vec<usize> = (0..choice.opts.len()).collect();
            let c = waste::candidates(pos, choice, base.clone(), &cfg, choice.actor.0, false);
            assert!(!c.is_empty());
            assert!(c.iter().any(|i| matches!(choice.opts.as_slice()[*i], Opt::Strategy(strategy::Opt::Skip))), "the decline is always kept");
            assert_eq!(c.len() < base.len(), dead.is_some());
            if dead.is_some() {
                let i = (0..choice.opts.len()).find(|i| matches!(choice.opts.as_slice()[*i], Opt::Strategy(strategy::Opt::Follow))).unwrap();
                let mut p = pos.fork();
                let pre = Snap::of(&p);
                p.answer(choice.pick(i).unwrap()).unwrap();
                finish_as(&mut p, pos.round(), false);
                let post = Snap::of(&p);
                let s = usize::from(choice.actor.0);
                assert!(pre.same_seat(&post, s), "seed {seed}: seat {s}: a dead follow of {card:?} ({dead:?}, resources {}) yielded\n{pre:?}\n{post:?}", pos.seen_for(choice.actor).available_spend(choice.actor, ti4_engine_core::query::economy::Spend::Resources));
            }
            // Another seat's question is never pruned.
            let other = waste::candidates(pos, choice, base.clone(), &cfg, (choice.actor.0 + 1) % 4, false);
            assert_eq!(other, base);
        });
    }
    assert!(follows > 10);
}

#[test]
fn the_penalty_keeps_the_sum_and_marks_a_dead_activation() {
    let v = [0.4f32, 0.3, 0.2, 0.1];
    let p = waste::penalised(&v, 1, 0.03);
    assert!((p.iter().sum::<f32>() - 1.0).abs() < 1e-6);
    assert!((p[1] - 0.27).abs() < 1e-6 && (p[0] - 0.41).abs() < 1e-6);
    assert_eq!(waste::penalised(&v, 1, 0.0), v);
    let cfg = WasteCfg { pen: 0.03, ..WasteCfg::default() };
    let mut marked = 0;
    let mut kept_alive = 0;
    walk(SEEDS[0], |pos, choice| {
        if !filter::is_activation(&choice.ask) || marked > 3 {
            return;
        }
        let me = choice.actor;
        let seen = pos.seen().unwrap();
        let cx = ActCx::of(&seen, me);
        for (i, o) in choice.opts.iter().enumerate() {
            let Some(system) = filter::system_of(o) else { continue };
            let mut p = pos.fork();
            p.answer(choice.pick(i).unwrap()).unwrap();
            // Right after the activation the action is still on: the track is carried, no penalty yet (unless the action ended at once).
            let (w0, _) = waste::child_waste(&cfg, me.0, Some((pos, choice, i)), None, Some(&p), false);
            let rolled = finish(&mut p, pos.round());
            let (w, hit): (NodeWaste, Option<bool>) = match w0.track.as_deref() {
                Some(t) => waste::child_waste(&cfg, me.0, None, Some(t), Some(&p), rolled),
                None => (w0.clone(), (w0.pen > 0.0).then_some(true)),
            };
            if live_reasons(&seen, me, system, &cx) == 0 && !rolled {
                assert_eq!(hit, Some(true), "a dead activation is penalised");
                assert!((w.pen - 0.03).abs() < 1e-6);
                marked += 1;
            } else if hit.is_none() {
                kept_alive += 1;
            }
            // Another seat's action is never tracked.
            let (o, _) = waste::child_waste(&cfg, (me.0 + 1) % SEATS as u8, Some((pos, choice, i)), None, Some(&p), false);
            assert!(o.track.is_none() && o.pen == 0.0);
        }
    });
    assert!(marked > 0 && kept_alive > 0);
}

#[test]
fn the_menu_drops_the_tactical_action_only_when_every_activation_is_dead() {
    let cfg = WasteCfg { prune: true, ..WasteCfg::default() };
    let (mut pruned, mut kept) = (0, 0);
    for seed in SEEDS {
        walk(seed, |pos, choice| {
            if !matches!(choice.ask, Ask::Turn(ti4_engine_core::choice::turn::Ask::ActionMenu)) {
                return;
            }
            let tactical = (0..choice.opts.len()).find(|i| matches!(choice.opts.as_slice()[*i], Opt::Turn(ti4_engine_core::choice::turn::Opt::Tactical)));
            let Some(t) = tactical else { return };
            let base: Vec<usize> = (0..choice.opts.len()).collect();
            let c = waste::candidates(pos, choice, base.clone(), &cfg, choice.actor.0, false);
            assert!(!c.is_empty());
            if c.contains(&t) {
                kept += 1;
                return;
            }
            pruned += 1;
            // Every system of the activation that follows the tactical action is dead.
            let mut p = pos.fork();
            p.answer(choice.pick(t).unwrap()).unwrap();
            let PosNode::Decide(next) = p.node() else { return };
            if filter::is_activation(&next.ask) {
                let seen = p.seen().unwrap();
                let cx = ActCx::of(&seen, next.actor);
                for o in next.opts.iter() {
                    if let Some(s) = filter::system_of(o) {
                        assert_eq!(live_reasons(&seen, next.actor, s, &cx), 0, "seed {seed}: {s:?} is live after a pruned tactical action");
                    }
                }
            }
        });
    }
    assert!(kept > 20, "kept {kept}");
    let _ = pruned;
}

#[test]
fn done_moving_is_dropped_only_when_the_activation_would_stay_dead() {
    let cfg = WasteCfg { wmove: true, ..WasteCfg::default() };
    let (mut dropped, mut bot_done_dead, mut kept) = (0, 0, 0);
    for seed in SEEDS.iter().copied().chain([1_000_003, 1_000_004, 1_000_005]) {
        walk(seed, |pos, choice| {
            if !matches!(choice.ask, Ask::Tactical(ti4_engine_core::choice::tactical::Ask::Move { .. })) {
                return;
            }
            let Some(done) = (0..choice.opts.len()).find(|i| matches!(choice.opts.as_slice()[*i], Opt::Tactical(ti4_engine_core::choice::tactical::Opt::DoneMoving))) else { return };
            let base: Vec<usize> = (0..choice.opts.len()).collect();
            let c = waste::candidates(pos, choice, base.clone(), &cfg, choice.actor.0, false);
            assert!(!c.is_empty());
            if c.contains(&done) {
                kept += 1;
                return;
            }
            dropped += 1;
            // Ending the movement here (what the dropped option does) leaves the activation without any effect.
            let mut p = pos.fork();
            let pre = Snap::of(&p);
            p.answer(choice.pick(done).unwrap()).unwrap();
            finish(&mut p, pos.round());
            let mut post = Snap::of(&p);
            let s = usize::from(choice.actor.0);
            post.vp[s] = post.vp[s].max(pre.vp[s]);
            post.hand[s] = post.hand[s].max(pre.hand[s]);
            assert!(pre.same_for(&post, s), "seed {seed}: ending the movement was useful\n{pre:?}\n{post:?}");
            bot_done_dead += 1;
            // Another seat's question is never touched.
            assert_eq!(waste::candidates(pos, choice, base.clone(), &cfg, (choice.actor.0 + 1) % 4, false), base);
        });
    }
    eprintln!("done moving dropped {dropped} (all dead when played: {bot_done_dead}), kept {kept}");
    assert!(dropped > 0 && kept > 0);
}

#[test]
fn a_diplomacy_follow_without_outlet_is_never_spent() {
    let cfg = WasteCfg { wdip: true, ..WasteCfg::default() };
    let (mut asked, mut dead, mut spent_any) = (0, 0, 0);
    for seed in SEEDS.iter().copied().chain([1_000_003, 1_000_004, 1_000_005, 1_000_006, 1_000_007]) {
        walk(seed, |pos, choice| {
            let Some(card) = waste::token_follow(&choice.ask) else { return };
            if card.data().kind != ti4_engine_core::generated::StrategyCardKind::Diplomacy {
                return;
            }
            asked += 1;
            let base: Vec<usize> = (0..choice.opts.len()).collect();
            let c = waste::candidates(pos, choice, base.clone(), &cfg, choice.actor.0, false);
            assert!(c.iter().any(|i| matches!(choice.opts.as_slice()[*i], Opt::Strategy(strategy::Opt::Skip))));
            if c.len() == base.len() {
                return;
            }
            dead += 1;
            // Follow anyway, play the rest of the action phase: the planets the follow readied are never exhausted again.
            let me = choice.actor;
            let follow = (0..choice.opts.len()).find(|i| matches!(choice.opts.as_slice()[*i], Opt::Strategy(strategy::Opt::Follow))).unwrap();
            let seen = pos.seen_for(me);
            let exhausted: Vec<_> = seen.controlled_planets(me).as_slice().iter().map(|(_, p)| *p).filter(|p| !seen.planet_is_ready(*p)).collect();
            let mut p = pos.fork();
            p.answer(choice.pick(follow).unwrap()).unwrap();
            let mut bot = RuleBotAgent::seeing();
            let round = pos.round();
            let mut readied: Vec<_> = Vec::new();
            let mut spent = false;
            for _ in 0..20_000 {
                let PosNode::Decide(ch) = p.node() else { break };
                if p.round() != round || p.seen().is_some_and(|s| s.phase() != Phase::Action) {
                    break;
                }
                let s = p.seen_for(me);
                if readied.is_empty() {
                    readied = exhausted.iter().copied().filter(|q| s.planet_is_ready(*q)).collect();
                } else {
                    spent |= readied.iter().any(|q| !s.planet_is_ready(*q));
                }
                let ch = ch.clone();
                let d = bot.decide(&p, &ch).unwrap();
                p.apply(d).unwrap();
            }
            spent_any += usize::from(spent);
        });
    }
    eprintln!("diplomacy follow questions {asked}, no outlet {dead}, of them spent anyway {spent_any}");
    assert_eq!(spent_any, 0);
}
