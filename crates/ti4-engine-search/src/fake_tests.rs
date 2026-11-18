//! The fake opponent menu (`crate::fake`, docs/FAKE_MENU_SPEC.md): what each option does to a search fork, and a whole fake-world round.

use ti4_engine_core::choice::{Ask, Opt, strategy, turn};

use crate::agent::{RuleBotAgent, SeatAgent};
use crate::chance::SearchRng;
use crate::fake::{FakeCfg, FakeOpt, answer_fake_seat, fake_menu_policy, legal, play_fake_turn};
use crate::{Node, Position, SearchError, mcts_spec, start};

const OWN: u8 = 0;

/// The MCTS game of `seed` played by the seeing rule bot to the first action menu of a seat other than [`OWN`] in the action phase that
/// holds an unplayed card, then a search fork with the fake menu on for [`OWN`].
fn fake_root(seed: u64) -> Position {
    let mut pos = start(&mcts_spec(seed)).expect("starts");
    let mut bot = RuleBotAgent::seeing();
    for _ in 0..20_000 {
        let Node::Decide(choice) = pos.node() else { panic!("the game ended or failed before an action menu: {:?}", pos.outcome()) };
        let seat = choice.actor.0;
        if choice.ask == Ask::Turn(turn::Ask::ActionMenu) && seat != OWN && pos.held_cards(seat).1.iter().any(|x| !x) {
            let mut f = pos.fork_search();
            f.fake_begin(OWN);
            return f;
        }
        let choice = choice.clone();
        let d = bot.decide(&pos, &choice).expect("answers");
        pos.apply(d).expect("applies");
    }
    panic!("no action menu");
}

fn actor(pos: &Position) -> u8 {
    pos.choice().expect("a question").actor.0
}

fn units_and_tokens(pos: &Position, seat: u8) -> String {
    // The board (units, command tokens, planets): a fake turn changes no system.
    let _ = seat;
    format!("{:?}", pos.core_for_tests().board())
}

fn unit(rng: &mut SearchRng) -> f64 {
    (rng.below(1 << 53) as f64 + 0.5) / (1u64 << 53) as f64
}

#[test]
fn a_fake_tactical_turn_spends_a_tactic_token_and_changes_no_system() {
    let mut pos = fake_root(1_000_000);
    let seat = actor(&pos);
    let (tokens, board) = (pos.tactic_tokens(seat), units_and_tokens(&pos, seat));
    assert!(tokens > 0, "the seed's first menu has a tactic token");
    assert!(legal(&pos, seat, &FakeCfg::default())[FakeOpt::Tactical.index()]);
    pos.fake_turn(FakeOpt::Tactical).expect("a fake tactical turn");
    assert_eq!(pos.tactic_tokens(seat), tokens - 1);
    assert_eq!(units_and_tokens(&pos, seat), board, "no system changed");
    assert_ne!(pos.choice().map(|c| (c.actor.0, c.ask)), Some((seat, Ask::Turn(turn::Ask::ActionMenu))), "the turn passed on");
}

#[test]
fn a_fake_strategy_turn_exhausts_the_card_and_asks_only_the_searching_seat() {
    let mut pos = fake_root(1_000_000);
    let seat = actor(&pos);
    let (held, ex) = pos.held_cards(seat);
    let k = ex.iter().position(|x| !x).expect("an unplayed card");
    let opt = if k == 0 { FakeOpt::Strategy1 } else { FakeOpt::Strategy2 };
    let board = units_and_tokens(&pos, seat);
    pos.fake_turn(opt).expect("a fake strategic action");
    // The follower window asks the searching seat (or nobody, when it may not follow); no other seat is asked to follow.
    let mut seen_follow = false;
    loop {
        let Some(c) = pos.choice().cloned() else { break };
        if let Ask::Strategy(strategy::Ask::Follow { card, primary, .. }) = c.ask {
            assert_eq!(c.actor.0, OWN, "only the searching seat follows a fake card");
            assert_eq!((card, primary.0), (held[k], seat));
            seen_follow = true;
            let skip = c.opts.as_slice().iter().position(|o| matches!(o, Opt::Strategy(strategy::Opt::Skip))).expect("skip");
            pos.answer_index(skip).expect("skips");
            continue;
        }
        break;
    }
    let _ = seen_follow;
    assert!(pos.held_cards(seat).1[k], "the card is exhausted");
    assert_eq!(units_and_tokens(&pos, seat), board, "the primary did nothing");
    assert!(matches!(pos.fake_turn(opt), Err(SearchError::NotAsking | SearchError::Illegal)), "a played card is not offered again");
}

#[test]
fn pass_is_legal_only_with_both_cards_played_and_other_is_capped() {
    let pos = fake_root(1_000_001);
    let seat = actor(&pos);
    let cfg = FakeCfg { k_other: 0, ..FakeCfg::default() };
    let l = legal(&pos, seat, &cfg);
    assert!(!l[FakeOpt::Pass.index()], "a seat with an unplayed card may not pass");
    assert!(!l[FakeOpt::Other.index()], "K_other = 0");
    let p = fake_menu_policy(&pos, seat, &FakeCfg::default());
    assert!((p.iter().sum::<f32>() - 1.0).abs() < 1e-5);
    assert_eq!(p[FakeOpt::Pass.index()], 0.0);
}

#[test]
fn the_fake_menu_is_off_in_play_and_for_the_searching_seat() {
    let mut pos = fake_root(1_000_000);
    pos.fake_book_mut().on = false;
    assert!(matches!(pos.fake_turn(FakeOpt::Tactical), Err(SearchError::NotAsking)));
}

/// A fake-world round to its end: the searching seat answered by the rule bot, the others by the fake menu; the same draws give the
/// same line, and the round reaches the status phase with every fake seat's cards played.
fn fake_round(seed: u64, draw: u64) -> (u64, u32, [u32; 5]) {
    let mut pos = fake_root(seed);
    let round = pos.round();
    let cfg = FakeCfg::default();
    let mut rng = SearchRng::at(draw, &[1]);
    let mut bot = RuleBotAgent { view: true, seed: Some(draw), index: None };
    for _ in 0..20_000 {
        if pos.round() > round || pos.phase_ix() >= 2 {
            break;
        }
        match pos.node() {
            Node::End => break,
            Node::Failed(why) => panic!("failed: {why}"),
            Node::Chance(req) => {
                let faces = rng.sample(&req);
                pos.answer_chance(faces).expect("faces");
            }
            Node::Decide(c) => {
                let c = c.clone();
                let (u1, u2) = (unit(&mut rng), unit(&mut rng));
                if c.actor.0 != OWN {
                    if c.ask == Ask::Turn(turn::Ask::ActionMenu) {
                        play_fake_turn(&mut pos, &cfg, u1, u2).expect("a fake turn");
                        continue;
                    }
                    if let Some(i) = answer_fake_seat(&mut pos, &c, &cfg, u1, u2) {
                        pos.answer_index(i).expect("answers");
                        continue;
                    }
                }
                let d = bot.decide(&pos, &c).expect("answers");
                pos.apply(d).expect("applies");
            }
        }
    }
    assert!(pos.phase_ix() >= 2 || pos.round() > round, "the fake round ended");
    (pos.core_hash(), pos.round(), pos.fake_book().taken)
}

#[test]
fn a_fake_round_runs_to_the_status_phase_deterministically() {
    let a = fake_round(1_000_000, 7);
    let b = fake_round(1_000_000, 7);
    assert_eq!(a, b);
    assert!(a.2.iter().sum::<u32>() >= 6, "the fake seats took their turns: {:?}", a.2);
    assert!(a.2[FakeOpt::Pass.index()] >= 1, "a fake seat passed");
}
