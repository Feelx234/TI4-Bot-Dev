//! The rule bot's answers do not depend on what a searching seat did before (docs/MCTS_TAKENFIX.md): the same game, the same seeds, a
//! seat that runs a search before every K-th tree question (result discarded, as `mcts_bench` does) or none at all; every seat answers
//! as the rule bot, so the two games must give identical answer sequences, in particular at the reaction windows.

use ti4_engine_search::advance::default_tree;
use ti4_engine_search::agent::{RuleBotAgent, SeatAgent};
use ti4_engine_search::{Node, mcts_spec, start};
use ti4_mcts::canon::candidates;
use ti4_mcts::play::EvalSpec;
use ti4_mcts::{Config, MctsAgent, NonRoot};

/// The answers (ids) of one rule-bot game, with a discarded search before every `every`-th tree question when `sims > 0`.
fn game(seed: u64, sims: usize, every: usize) -> Vec<String> {
    let cfg = Config { sims_full: sims.max(1), sims_fast: sims.max(1), full_fraction: 1.0, half_kinds: false, non_root: NonRoot::Gumbel, ..Config::default() };
    // The v9 heuristics keep the reaction-slot memory.
    ti4_rule_bot::tuning::set(ti4_rule_bot::tuning::for_version(9));
    let mut agent = MctsAgent::new(cfg, EvalSpec::parse("rule").unwrap().build());
    let mut pos = start(&mcts_spec(seed)).unwrap();
    let mut bot = RuleBotAgent::seeing();
    let mut answers = Vec::new();
    let (mut k, mut searched) = (0usize, 0usize);
    while let Node::Decide(choice) = pos.node() {
        let choice = choice.clone();
        if sims > 0 && default_tree(&pos, &choice) {
            let cands = candidates(&pos, &choice, None);
            if cands.len() >= 2 {
                k += 1;
                if k % every == 0 {
                    agent.clear_tree();
                    agent.search(&pos, &choice, cands, None).unwrap();
                    agent.clear_tree();
                    searched += 1;
                }
            }
        }
        let d = bot.decide(&pos, &choice).unwrap();
        answers.push(format!("{:?}", d.answer));
        pos.apply(d).unwrap();
    }
    if sims > 0 {
        assert!(searched > 0, "the test must search");
    }
    answers
}

#[test]
fn rule_bot_answers_do_not_depend_on_the_search_budget_of_a_searching_seat() {
    for seed in [1u64, 2] {
        let plain = game(seed, 0, 5);
        for sims in [8usize] {
            let searched = game(seed, sims, 5);
            assert_eq!(plain.len(), searched.len(), "seed {seed}, {sims} sims: another game length");
            let first = plain.iter().zip(&searched).position(|(a, b)| a != b);
            assert_eq!(first, None, "seed {seed}, {sims} sims: the answers differ from question {first:?} on");
        }
    }
}
