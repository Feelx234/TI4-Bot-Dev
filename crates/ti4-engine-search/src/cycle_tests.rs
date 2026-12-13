//! The reaction-window cycle inside a search (docs/MCTS_HUNG_GAMES.md, the v5d hung games of 2026-11-19): a seat picks a window's
//! action-card slot, declines the card question the slot asks, and the window offers the slot again. The game driver breaks it at the
//! third identical answer; inside a search nothing did, so a playout looped (each answer replays the window: quadratic) and pinned a
//! generator worker for good. [`CycleGuard`] breaks it.

use ti4_engine_core::choice::reaction::{AbilityKind, Opt as ROpt};
use ti4_engine_core::choice::{Ask, Choice, Opt};

use crate::advance::{CYCLE_LIMIT, CycleGuard, Halt, Rules, advance_guarded};
use crate::agent::{Answer, Decision, RuleBotAgent, SeatAgent};
use crate::chance::SearchRng;
use crate::{Position, mcts_spec, start};

/// The slot of a reaction window (the repeatable action-card ability), if the question offers it.
fn slot_of(choice: &Choice) -> Option<usize> {
    choice.opts.iter().position(|o| matches!(o, Opt::Reaction(ROpt::Ability(id)) if id.kind == AbilityKind::Reaction))
}

/// The hung games' pattern as an agent: the window's slot whenever offered, the card question it then asks declined (at every seat, or
/// at seat `only`); the seeing rule bot everywhere else.
struct Cycling(RuleBotAgent, Option<u8>);

impl SeatAgent for Cycling {
    fn decide(&mut self, pos: &Position, choice: &Choice) -> Result<Decision, String> {
        if self.1.is_some_and(|s| s != choice.actor.0) {
            return self.0.decide(pos, choice);
        }
        if matches!(choice.ask, Ask::Reaction(_))
            && choice.decline_index().is_some()
            && let Some(i) = slot_of(choice)
        {
            return Ok(Decision { answer: Answer::Index(i), memory: None });
        }
        if matches!(choice.ask, Ask::Cards(ti4_engine_core::choice::cards::Ask::PlayCard { .. }))
            && let Some(i) = choice.decline_index()
        {
            return Ok(Decision { answer: Answer::Index(i), memory: None });
        }
        self.0.decide(pos, choice)
    }
}

const fn never(_: &Position, _: &Choice) -> bool {
    false
}

const fn no_node(_: &ti4_chance::Request) -> bool {
    false
}

/// A search playout of a whole game with the cycling agent at every seat, or at one seat with the rule bot at the others (the window then
/// re-asks the others after every pick and they decline: dve-5080817): without the guard it never ends (the first window with cards of two
/// printed names loops); with it the game is played to the end and the guard fired.
#[test]
fn a_window_cycle_in_a_search_playout_is_declined_by_the_guard() {
    let mut fired_one_seat = 0;
    for only in [None, Some(0), Some(1), Some(2), Some(3)] {
        let mut fired = 0;
        for seed in 1..=3u64 {
            let mut pos = start(&mcts_spec(seed)).expect("the game starts").fork_search();
            let mut agent = Cycling(RuleBotAgent { view: true, seed: Some(seed), index: None }, only);
            let mut rng = SearchRng::at(seed, &[0x6379_636c]);
            let rules = Rules { tree: never, chance_node: no_node, skip_single: true, max_answers: 60_000 };
            let mut guard = CycleGuard::default();
            let r = advance_guarded(&mut pos, &mut agent, &mut rng, &rules, &mut guard);
            assert!(matches!(r, Ok((Halt::End, _))), "seed {seed}, cycling seat {only:?}: the playout ends ({r:?}, guard fired {})", guard.fired);
            fired += guard.fired;
        }
        if only.is_none() {
            assert!(fired > 0, "the cycling agent met no window cycle in three games: the test no longer covers the guard");
        } else {
            fired_one_seat += fired;
        }
    }
    assert!(fired_one_seat > 0, "no one-seat cycle met: the test no longer covers the other seats' declines");
}

/// The guard's rule: only identical non-decline answers to an equal reaction question count, card questions in between keep the count,
/// anything else resets it; the answer after `CYCLE_LIMIT` of them is the decline.
#[test]
fn the_guard_declines_the_answer_after_the_limit_and_resets_on_other_questions() {
    // A real window question with the slot and a decline: the first one the cycling agent meets in a game.
    let mut pos = start(&mcts_spec(1)).expect("the game starts").fork_search();
    let mut bot = RuleBotAgent { view: true, seed: Some(1), index: None };
    let mut rng = SearchRng::at(1, &[1]);
    let (window, other) = {
        let mut window = None;
        let mut other = None;
        for _ in 0..20_000 {
            match pos.node() {
                crate::Node::Decide(c) => {
                    let c = c.clone();
                    if window.is_none() && matches!(c.ask, Ask::Reaction(_)) && c.decline_index().is_some() && slot_of(&c).is_some() {
                        window = Some(c.clone());
                    }
                    if other.is_none() && !matches!(c.ask, Ask::Reaction(_) | Ask::Cards(_)) {
                        other = Some(c.clone());
                    }
                    if window.is_some() && other.is_some() {
                        break;
                    }
                    let d = bot.decide(&pos, &c).unwrap();
                    pos.apply(d).unwrap();
                }
                crate::Node::Chance(req) => {
                    let f = rng.sample(&req);
                    pos.answer_chance(f).unwrap();
                }
                _ => break,
            }
        }
        (window.expect("a window with the slot"), other.expect("another question"))
    };
    let slot = slot_of(&window).unwrap();
    let decline = window.decline_index().unwrap();
    let mut g = CycleGuard::default();
    for _ in 0..CYCLE_LIMIT {
        assert_eq!(g.index(&window, slot), slot);
    }
    assert_eq!(g.index(&window, slot), decline, "the answer after the limit is the decline");
    assert_eq!(g.fired, 1);
    // A decline or another question resets the count.
    for _ in 0..CYCLE_LIMIT {
        assert_eq!(g.index(&window, slot), slot);
    }
    assert_eq!(g.index(&other, 0), 0);
    assert_eq!(g.index(&window, slot), slot, "another question in between reset the count");
    assert_eq!(g.answer(&window, Answer::Id("decline".to_owned())), Answer::Id("decline".to_owned()));
    assert_eq!(g.fired, 1);
    // Another seat's decline of the same window between the picks (the window re-asks it after every pick) keeps the count.
    let mut g = CycleGuard::default();
    let mut theirs = window.clone();
    theirs.actor = ti4_engine_core::ids::Seat((window.actor.0 + 1) % 4);
    for _ in 0..CYCLE_LIMIT {
        assert_eq!(g.index(&window, slot), slot);
        assert_eq!(g.index(&theirs, decline), decline);
    }
    assert_eq!(g.index(&window, slot), decline, "the other seat's declines are part of the cycle");
}

/// The game's deadline (`--game-timeout`) as the search reads it: past it, a playout stops with a timeout; the guard restores the previous
/// deadline when dropped.
#[test]
fn past_the_deadline_a_search_playout_stops_with_a_timeout() {
    use crate::driver::{DeadlineGuard, TIMEOUT_ERROR, past_deadline};
    assert!(!past_deadline());
    {
        let _d = DeadlineGuard::set(Some(std::time::Instant::now()));
        assert!(past_deadline());
        let mut pos = start(&mcts_spec(1)).expect("the game starts").fork_search();
        let mut bot = RuleBotAgent { view: true, seed: Some(1), index: None };
        let mut rng = SearchRng::at(1, &[2]);
        let r = advance_guarded(&mut pos, &mut bot, &mut rng, &Rules { tree: never, chance_node: no_node, skip_single: true, max_answers: 1_000 }, &mut CycleGuard::default());
        assert!(matches!(&r, Err(crate::SearchError::Failed(e)) if e.starts_with(TIMEOUT_ERROR)), "{r:?}");
    }
    assert!(!past_deadline(), "the deadline is restored");
}
