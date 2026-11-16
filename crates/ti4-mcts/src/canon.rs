//! The candidate list of a tree decision: the options the tree branches on (`docs/MCTS_BOT_PLAN.md` 2.4, 2.5).
//!
//! * `Activate`: the hard filter of the features crate (`ti4_mcts_features::filter`: move / produce / shoot, pass-through when nothing is
//!   kept). Here the dropped options are simply not candidates (the exporter of L1 puts the rule bot's pick back; a search does not).
//! * `Move`: the canonical order: after moving a ship with key `k` in this movement step, only ships with key `>= k` (and `DoneMoving`) are
//!   candidates. Key: capacity providers first, then origin, kind, damaged (the M1 census's `canon_key`: 0.14 % of the rule bot's moved
//!   sets are reachable only out of this order).
//! * `token_split` (docs/MCTS_TOKENSPLIT.md): every option is a complete allocation; above [`TOKEN_SPLIT_CAP`] options the rule bot's own
//!   split and the cheapest others by [`token_split_cap`] (the fewest tokens moved from the rule bot's split, a fleet pool that covers the
//!   biggest stack first).
//! * Every other tree kind: all options.
//!
//! Candidates are option indexes of the core `Choice` (option `i` is legal answer `i` of the position and option `i` of the wire form).

use ti4_engine_core::choice::{Ask, Choice, Opt, tactical};
use ti4_engine_search::Position;
use ti4_engine_search::agent::RuleBotAgent;
use ti4_mcts_features::encode::{max_supply_seen, token_pools, token_split_after};
use ti4_mcts_features::filter;
use ti4_mcts_features::kind::{tree_kind_of, TreeKind, TOKEN_SPLIT_CAP};

/// The canonical key of a movement option (`None` for `DoneMoving` and any other option).
pub type MoveKey = (bool, u16, u16, bool);

/// The key of a `Tactical(Move)` ship option.
#[must_use]
pub fn move_key(o: &Opt) -> Option<MoveKey> {
    match o {
        Opt::Tactical(tactical::Opt::Move { origin, kind, damaged, capacity, .. }) => {
            Some((*capacity <= 0, u16::try_from(origin.index()).unwrap_or(u16::MAX), u16::try_from(kind.index()).unwrap_or(u16::MAX), *damaged))
        }
        _ => None,
    }
}

/// Whether the ask is a movement step's `Move`.
#[must_use]
pub const fn is_move(choice: &Choice) -> bool {
    matches!(choice.ask, Ask::Tactical(tactical::Ask::Move { .. }))
}

/// The ship last moved in the current movement step: `(seat, key)`. What a pick leaves for the next `Move` ask: a ship option sets it,
/// anything else (done, another ask) clears it.
#[must_use]
pub fn after_pick(choice: &Choice, opt: Option<&Opt>) -> Option<(u8, MoveKey)> {
    if !is_move(choice) {
        return None;
    }
    opt.and_then(move_key).map(|k| (choice.actor.0, k))
}

/// The candidates (option indexes, ascending) of the tree decision `choice` at `pos`, given the ship last moved in this movement step.
/// Never empty while the choice has an option.
#[must_use]
pub fn candidates(pos: &Position, choice: &Choice, last_move: Option<(u8, MoveKey)>) -> Vec<usize> {
    let mut c = if filter::is_activation(&choice.ask) {
        pos.seen().map_or_else(|| (0..choice.opts.len()).collect(), |seen| filter::options(&seen, choice))
    } else {
        (0..choice.opts.len()).collect()
    };
    if is_move(choice)
        && let Some((seat, last)) = last_move
        && seat == choice.actor.0
    {
        c.retain(|&i| choice.opts.as_slice().get(i).and_then(move_key).is_none_or(|k| k >= last));
    }
    if c.is_empty() {
        c = (0..choice.opts.len()).collect();
    }
    if c.len() > TOKEN_SPLIT_CAP && tree_kind_of(choice) == Some(TreeKind::TokenSplit) {
        c = token_split_cap(pos, choice, &c);
    }
    c
}

/// The rule bot's pick at `pos` (its view; the thread's rule-bot memory is left as it was).
fn rule_pick(pos: &Position) -> Option<usize> {
    let saved = ti4_rule_bot::backward::memory();
    let pick = RuleBotAgent::seeing().pick(pos).ok().map(|(i, _, _, _)| i);
    ti4_rule_bot::backward::set_memory(saved);
    pick
}

/// At most [`TOKEN_SPLIT_CAP`] of the candidates `c` of a token-split question (ascending): the rule bot's split always, then by the tokens
/// moved away from it (half the L1 distance of the pools; from the pools now when the rule bot gives no answer), a fleet pool below the
/// biggest stack after, then the option order. Deterministic in the position (the recorder and `replay_extract` derive the same set).
#[must_use]
pub fn token_split_cap(pos: &Position, choice: &Choice, c: &[usize]) -> Vec<usize> {
    let Some(seen) = pos.seen() else { return c.to_vec() };
    let me = choice.actor;
    let after = |i: usize| choice.opts.as_slice().get(i).and_then(|o| token_split_after(&seen, me, o)).map(|a| a.0);
    let rule = rule_pick(pos).filter(|i| c.contains(i));
    let anchor = rule.and_then(after).unwrap_or_else(|| token_pools(&seen, me));
    let stack = max_supply_seen(&seen, me);
    let mut ranked: Vec<(bool, i32, bool, usize)> = c
        .iter()
        .map(|&i| {
            let a = after(i).unwrap_or(anchor);
            let moved = a.iter().zip(&anchor).map(|(x, y)| (x - y).abs()).sum::<i32>();
            (Some(i) != rule, moved, a[1] < stack, i)
        })
        .collect();
    ranked.sort_unstable();
    let mut out: Vec<usize> = ranked.into_iter().take(TOKEN_SPLIT_CAP).map(|r| r.3).collect();
    out.sort_unstable();
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::{BTreeMap, BTreeSet};
    use ti4_engine_core::choice::strategy;
    use ti4_engine_search::agent::SeatAgent;
    use ti4_engine_search::{mcts_spec, start, Node};
    use ti4_mcts_features::kind;

    /// docs/MCTS_TOKENSPLIT.md, rule-bot games: every token-split question (22-kind scope, own seat) offers distinct complete allocations
    /// within its constraints (a redistribution: the sheet total, at least the floor in the fleet pool; a gain: `left` tokens); the
    /// candidates are all of them up to the cap, else exactly the cap with the rule bot's split, deterministically; answering a candidate
    /// leaves the pools the encoder names for it (the engine's one answer: no sequence to fuse); the rule bot's answer is its candidate.
    #[test]
    fn token_splits_are_complete_allocations_capped_with_the_rule_bots_split() {
        let all = kind::TreeKind::ALL.len();
        let mut by_ask: BTreeMap<String, (usize, usize, usize)> = BTreeMap::new();
        let mut splits_checked = 0usize;
        for seed in 1u64..=6 {
            let mut pos = start(&mcts_spec(seed)).unwrap();
            let mut bot = RuleBotAgent::seeing();
            while let Node::Decide(choice) = pos.node() {
                let choice = choice.clone();
                let _s = kind::scope(all, Some(choice.actor.0));
                let ts = kind::tree_kind_of(&choice) == Some(TreeKind::TokenSplit);
                {
                    let _old = kind::scope(kind::KINDS_21, Some(choice.actor.0));
                    assert!(!ts || kind::tree_kind_of(&choice).is_none(), "a 21-kind scope leaves it to the rule bot");
                }
                if ts {
                    let seen = pos.seen().unwrap();
                    let me = choice.actor;
                    let now = token_pools(&seen, me);
                    let mut distinct = BTreeSet::new();
                    for o in choice.opts.iter() {
                        let (after, gain) = token_split_after(&seen, me, o).expect("every option is an allocation");
                        assert!(distinct.insert(after), "seed {seed}: distinct allocations");
                        match choice.ask {
                            ti4_engine_core::choice::Ask::Strategy(strategy::Ask::GainPool { left }) => {
                                assert!(gain);
                                assert_eq!(after.iter().sum::<i32>() - now.iter().sum::<i32>(), i32::from(left));
                            }
                            ti4_engine_core::choice::Ask::Strategy(
                                strategy::Ask::StatusRedistribute { total, floor }
                                | strategy::Ask::WarfareRedistribute { total, floor }
                                | strategy::Ask::TeWarfareRedistribute { total, floor }
                                | strategy::Ask::TeWarfareRedistributeAfter { total, floor },
                            ) => {
                                assert!(!gain);
                                assert_eq!(after.iter().sum::<i32>(), i32::from(total));
                                assert!(total < floor || after[1] >= i32::from(floor));
                            }
                            _ => panic!("not a token question: {:?}", choice.ask),
                        }
                    }
                    let c = candidates(&pos, &choice, None);
                    assert_eq!(c, candidates(&pos, &choice, None), "deterministic");
                    assert!(c.windows(2).all(|w| w[0] < w[1]));
                    assert_eq!(c.len(), choice.opts.len().min(TOKEN_SPLIT_CAP));
                    let rule = RuleBotAgent::seeing().pick(&pos).unwrap().0;
                    assert!(c.contains(&rule), "seed {seed}: the rule bot's split is a candidate");
                    for &i in &c {
                        let mut p = pos.fork_search();
                        p.answer(choice.pick(i).unwrap()).unwrap();
                        let (want, gain) = token_split_after(&seen, me, &choice.opts.as_slice()[i]).unwrap();
                        // The engine keeps a job's answers on its tape and commits them when the job ends (the next seats' redistributions,
                        // Leadership's purchase, the free tactical action come first): play on with the rule bot until the pools move.
                        let mut fill = RuleBotAgent::seeing();
                        let mut steps = 0;
                        while token_pools(&p.seen_for(me), me) == now && steps < 200 {
                            let Node::Decide(c) = p.node() else { break };
                            let c = c.clone();
                            let d = fill.decide(&p, &c).unwrap();
                            p.apply(d).unwrap();
                            steps += 1;
                        }
                        let got = token_pools(&p.seen_for(me), me);
                        if gain {
                            // A gain may be limited by the reinforcements, and Leadership's bought tokens land with it.
                            assert!((0..3).all(|k| got[k] >= now[k]), "seed {seed}: gain {want:?} gave {got:?}");
                        } else if matches!(choice.ask, ti4_engine_core::choice::Ask::Strategy(strategy::Ask::TeWarfareRedistribute { .. })) {
                            // The free tactical action runs before the job commits (it may spend a token): not compared.
                        } else if want != now {
                            // (A split equal to the pools now is not observable this way: the pools move only later, by play.)
                            assert_eq!(got, want, "seed {seed}: the split is applied as one answer: {:?} opt {:?} ({steps} answers later)", choice.ask, choice.opts.as_slice()[i]);
                            splits_checked += 1;
                        }
                    }
                    let d = bot.decide(&pos, &choice).unwrap();
                    let mut a = pos.fork_search();
                    a.apply(d).unwrap();
                    let mut b = pos.fork_search();
                    b.answer(choice.pick(rule).unwrap()).unwrap();
                    assert_eq!(a.state_hash(), b.state_hash(), "the rule bot's answer is its candidate");
                    let e = by_ask.entry(kind::ask_name(&choice.ask)).or_default();
                    e.0 += 1;
                    e.1 += choice.opts.len();
                    e.2 += usize::from(choice.opts.len() > TOKEN_SPLIT_CAP);
                }
                let d = bot.decide(&pos, &choice).unwrap();
                pos.apply(d).unwrap();
            }
        }
        eprintln!("token-split questions (count, options, capped): {by_ask:?}; redistributions answered and committed exactly {splits_checked}");
        assert!(by_ask.contains_key("Strategy.StatusRedistribute") && by_ask.contains_key("Strategy.GainPool"));
    }
}
