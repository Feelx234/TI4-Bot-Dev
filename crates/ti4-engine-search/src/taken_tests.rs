//! The rule bot's reaction-slot memory (`TAKEN`) belongs to the position, not to the thread (docs/MCTS_TAKENFIX.md).

use crate::agent::{RuleBotAgent, SeatAgent};
use crate::{Node, mcts_spec, start};

/// Play the quick game with the seeing rule bot at every seat, answering through `decide` (memory applied to the position as the driver
/// does). When `search_between`, a search-like fork plays 40 questions on before every real answer (its decisions write the thread's
/// bot memory, as a search's playouts do). Returns the answers.
fn forked_game(search_between: bool) -> Vec<String> {
    // The v9 heuristics (reaction windows) are the ones that keep the memory.
    ti4_rule_bot::tuning::set(ti4_rule_bot::tuning::for_version(9));
    let mut pos = start(&mcts_spec(1)).unwrap();
    let mut real = RuleBotAgent::seeing();
    let mut out = Vec::new();
    while let Node::Decide(choice) = pos.node() {
        let choice = choice.clone();
        if search_between && out.len() % 3 == 0 {
            let mut f = pos.fork_search();
            let mut playout = RuleBotAgent { view: true, seed: Some(9), index: None };
            for _ in 0..40 {
                let Node::Decide(c) = f.node() else { break };
                let c = c.clone();
                let d = playout.decide(&f, &c).unwrap();
                f.apply(d).unwrap();
            }
        }
        let d = real.decide(&pos, &choice).unwrap();
        out.push(format!("{:?}", d.answer));
        pos.apply(d).unwrap();
    }
    out
}

#[test]
fn a_search_fork_does_not_change_the_real_games_rule_bot_answers() {
    assert_eq!(forked_game(false), forked_game(true), "the rule bot's answers depend on what forks did on the thread");
}

#[test]
fn the_taken_slot_memory_travels_with_the_position_not_the_thread() {
    use ti4_rule_bot::backward::{Memory, memory, set_memory};
    let taken = vec![("a".to_owned(), 41u64, 3u32, "SYSTEM_ACTIVATED".to_owned())];
    let m = Memory { taken, ..Memory::default() };
    set_memory(m.clone());
    assert_eq!(memory(), m, "the taken slots are part of the memory a decision leaves");
    set_memory(Memory::default());
    assert!(memory().taken.is_empty(), "a position without taken slots starts clean whatever ran before");
}
