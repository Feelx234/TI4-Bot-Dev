//! Fusion and look-ahead of the search layer (docs/MCTS_NEWKINDS.md, "Fusion"; no engine change).
//!
//! * [`fuse`]: at a question of a fused kind (`window`, `legendary_use`, `retreat_announce`) the node's candidates become PAIRS: for every
//!   first-level candidate the position is forked, the option applied, and if the very next stop is the SAME seat's expected follow-up
//!   question (a `Reaction(PlayCard)` after a window, a legendary ability's target question after the offer, `Combat(RetreatTo)` after
//!   the announcement) its options are enumerated and each `(option, follow-up option)` is one candidate. Refused (the option stays a
//!   single candidate, the follow-up stays its own question later) when the next stop is another seat's question, a chance request
//!   (randomness), the end, or a question of another kind.
//! * Applying a pair applies both picks in order; the answer log stays per question (the agent answers the follow-up from its pending
//!   second pick, [`crate::MctsAgent`]).
//! * [`lookahead`]: per option of an action menu that opens a follow-up question of the same seat (an action card, a component, a leader,
//!   a relic): one peek fork, other seats' questions on the way answered with their decline (no information: a decline changes nothing),
//!   stopping at randomness; the follow-up's option count and best planet worth. The values feed the `look_*` option columns.

use ti4_engine_core::choice::{combat, legendary, reaction, turn, Ask, Choice, Opt, Pick};
use ti4_engine_search::{Node, Position};
use ti4_mcts_features::encode::{self, LOOK_COLS};
use ti4_mcts_features::kind::{self, TreeKind};

/// The follow-up question after one first-level option.
pub struct Follow {
    /// The forked position after the first option (asking `choice`).
    pub pos: Position,
    pub choice: Choice,
    /// Its candidates (option indexes).
    pub cands: Vec<usize>,
}

/// The pairs of a fused node.
pub struct Fused {
    pub kind: TreeKind,
    /// The first-level candidates (option indexes of the node's question).
    pub firsts: Vec<usize>,
    /// Per first-level candidate: its follow-up, when fused.
    pub follow: Vec<Option<Follow>>,
    /// The candidates of the node: `(index into firsts, follow-up option index)`.
    pub pairs: Vec<(usize, Option<usize>)>,
}

impl std::fmt::Debug for Fused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Fused({:?}, {} firsts, {} pairs)", self.kind, self.firsts.len(), self.pairs.len())
    }
}

impl Fused {
    /// The option of the node's question of pair `p`.
    #[must_use]
    pub fn first_opt(&self, p: usize) -> usize {
        self.firsts[self.pairs[p].0]
    }

    /// The second pick and option of pair `p` (`None`: a single option).
    #[must_use]
    pub fn second(&self, p: usize) -> Option<(Pick, Opt)> {
        let (fi, j) = self.pairs[p];
        let f = self.follow[fi].as_ref()?;
        let j = j?;
        Some((f.choice.pick(j)?, *f.choice.opts.as_slice().get(j)?))
    }

    /// The pairs in the form of [`encode::fuse_rows`].
    #[must_use]
    pub fn rows(&self) -> Vec<(usize, Option<(usize, usize)>)> {
        self.pairs.iter().map(|&(fi, j)| (self.firsts[fi], j.map(|j| (fi, j)))).collect()
    }

    /// Pairs that have a second option.
    #[must_use]
    pub fn fused_pairs(&self) -> usize {
        self.pairs.iter().filter(|p| p.1.is_some()).count()
    }
}

/// At most this many pairs per node (the first-level options are always kept; a follow-up beyond the cap is not fused).
pub const MAX_PAIRS: usize = 48;

/// Whether `next` is the follow-up a fused kind expects.
fn is_follow(kind: TreeKind, next: &Choice) -> bool {
    match kind {
        TreeKind::Window => matches!(next.ask, Ask::Reaction(reaction::Ask::PlayCard { .. })),
        TreeKind::LegendaryUse => matches!(next.ask, Ask::Legendary(a) if !matches!(a, legendary::Ask::Offer { .. })),
        TreeKind::RetreatAnnounce => matches!(next.ask, Ask::Combat(combat::Ask::RetreatTo { .. })),
        _ => false,
    }
}

/// The fused candidates of `choice` at `pos` (its candidates `cands`), when `choice` is a question of a fused kind the thread's scope
/// searches and at least one first-level option has an immediate follow-up; `None` otherwise (the node stays single-step).
#[must_use]
pub fn fuse(pos: &Position, choice: &Choice, cands: &[usize]) -> Option<Fused> {
    let kind = kind::tree_kind_of(choice).filter(|k| k.is_fused())?;
    let mut follow = Vec::with_capacity(cands.len());
    let mut pairs = Vec::new();
    let mut budget = MAX_PAIRS.saturating_sub(cands.len());
    for (fi, &c) in cands.iter().enumerate() {
        let f = choice.pick(c).and_then(|pick| {
            let mut p = pos.fork_search();
            p.answer(pick).ok()?;
            let next = match p.node() {
                Node::Decide(n) if n.actor == choice.actor && is_follow(kind, n) && !n.opts.is_empty() => n.clone(),
                _ => return None,
            };
            let cands2: Vec<usize> = (0..next.opts.len()).filter(|&j| next.pick(j).is_some()).collect();
            (!cands2.is_empty() && cands2.len() <= budget + 1).then_some(Follow { pos: p, choice: next, cands: cands2 })
        });
        match &f {
            Some(x) => {
                budget = budget.saturating_sub(x.cands.len() - 1);
                pairs.extend(x.cands.iter().map(|&j| (fi, Some(j))));
            }
            None => pairs.push((fi, None)),
        }
        follow.push(f);
    }
    follow.iter().any(Option::is_some).then(|| Fused { kind, firsts: cands.to_vec(), follow, pairs })
}

/// The fused node's pairs again, at another position of the same question (the recorder's real position, a replay): the same first
/// options and follow-up options, or `None` when the forks there do not ask the same follow-ups.
#[must_use]
pub fn refuse_at(pos: &Position, choice: &Choice, f: &Fused) -> Option<Fused> {
    let mut follow = Vec::with_capacity(f.firsts.len());
    for (fi, &c) in f.firsts.iter().enumerate() {
        match &f.follow[fi] {
            None => follow.push(None),
            Some(x) => {
                let mut p = pos.fork_search();
                p.answer(choice.pick(c)?).ok()?;
                let next = p.choice()?.clone();
                if next != x.choice {
                    return None;
                }
                follow.push(Some(Follow { pos: p, choice: next, cands: x.cands.clone() }));
            }
        }
    }
    Some(Fused { kind: f.kind, firsts: f.firsts.clone(), follow, pairs: f.pairs.clone() })
}

/// [`refuse_at`] from a stored pair list (`opt_pair` of a shard: `(first option, follow-up option or -1)` per row).
#[must_use]
pub fn from_pairs(pos: &Position, choice: &Choice, rows: &[(usize, Option<usize>)]) -> Option<Fused> {
    let kind = kind::choice_tree_kind(choice)?;
    let mut firsts: Vec<usize> = Vec::new();
    let mut pairs = Vec::new();
    for &(first, j) in rows {
        let fi = firsts.iter().position(|x| *x == first).unwrap_or_else(|| {
            firsts.push(first);
            firsts.len() - 1
        });
        pairs.push((fi, j));
    }
    let mut follow = Vec::new();
    for (fi, &c) in firsts.iter().enumerate() {
        let js: Vec<usize> = pairs.iter().filter(|p| p.0 == fi).filter_map(|p| p.1).collect();
        if js.is_empty() {
            follow.push(None);
            continue;
        }
        let mut p = pos.fork_search();
        p.answer(choice.pick(c)?).ok()?;
        let next = p.choice()?.clone();
        follow.push(Some(Follow { pos: p, choice: next, cands: js }));
    }
    Some(Fused { kind, firsts, follow, pairs })
}

/// The encoding of a fused node: `enc` on the node's question (its view `pos`) and on every follow-up, assembled into one row per pair.
///
/// # Errors
/// A position that asks nothing.
pub fn encode_fused(enc: &mut encode::Encoder, pos: &Position, choice: &Choice, f: &Fused, out: &mut encode::Encoded) -> Result<(), String> {
    let seen = pos.seen().ok_or("fuse: the position asks no question")?;
    let mut base = encode::Encoded::default();
    enc.encode_into(&seen, choice, &mut base);
    let mut follows = Vec::with_capacity(f.follow.len());
    for x in &f.follow {
        let mut e = encode::Encoded::default();
        if let Some(x) = x {
            let s2 = x.pos.seen().ok_or("fuse: the follow-up asks nothing")?;
            enc.encode_into(&s2, &x.choice, &mut e);
        }
        follows.push(e);
    }
    let fa = base.opt.len() / base.k().max(1);
    *out = encode::fuse_rows(&base, &f.rows(), &follows, fa);
    Ok(())
}

/// The look-ahead columns per option of an action menu (`None` for any other question): see the module.
#[must_use]
pub fn lookahead(pos: &Position, choice: &Choice) -> Option<Vec<[f32; LOOK_COLS]>> {
    if !matches!(choice.ask, Ask::Turn(turn::Ask::ActionMenu)) {
        return None;
    }
    let me = choice.actor;
    let mut out = vec![[0.0; LOOK_COLS]; choice.opts.len()];
    for (i, o) in choice.opts.iter().enumerate() {
        let opening = matches!(
            o,
            Opt::Turn(turn::Opt::Play { .. } | turn::Opt::Leader(_) | turn::Opt::Borrowed(_) | turn::Opt::UseRelic(_) | turn::Opt::Purge(_) | turn::Opt::Device(_) | turn::Opt::Tech(_) | turn::Opt::Faction(_) | turn::Opt::Salvaged(_))
        );
        let Some(pick) = choice.pick(i).filter(|_| opening) else { continue };
        let mut p = pos.fork_search();
        if p.answer(pick).is_err() {
            continue;
        }
        for _ in 0..16 {
            let next = match p.node() {
                Node::Decide(c) => c.clone(),
                _ => break,
            };
            if next.actor == me {
                let best = next.opts.iter().filter_map(encode::named_planet).map(|pl| f32::from(pl.data().resources) + f32::from(pl.data().influence)).fold(0.0f32, f32::max);
                out[i] = [1.0, (next.opts.len() as f32).ln_1p() / 3.0, best / 6.0];
                break;
            }
            // Another seat's question: its decline (changes nothing; a question without one ends the peek).
            let Some(d) = next.opts.iter().position(Opt::is_decline) else { break };
            if p.answer_index(d).is_err() {
                break;
            }
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ti4_engine_search::agent::{RuleBotAgent, SeatAgent};
    use ti4_engine_search::{mcts_spec, start};
    use ti4_mcts_features::encode::{Encoder, Layout, BASE_ROW, PAIR_COLS};

    /// Rule-bot games: at every question of a fused kind, the pairs are the follow-ups' options of exactly the first options whose fork asks
    /// the same seat's expected follow-up at once; applying a pair (both picks) equals the engine answering the two questions in turn, and
    /// equals the follow-up fork answered; the fused encoding has one row per pair. Menu questions get one look-ahead row per option.
    #[test]
    fn pairs_are_enumerated_and_apply_in_lockstep_with_the_engine() {
        let all = TreeKind::ALL.len();
        let (mut nodes, mut fused_nodes, mut pairs, mut looked) = (0usize, 0usize, 0usize, 0usize);
        let mut enc = Encoder::with_version(5).with_kinds(all);
        let fa = Layout::with_kinds(5, all).unwrap().fa;
        for seed in 1u64..=6 {
            let mut pos = start(&mcts_spec(seed)).unwrap();
            let mut bot = RuleBotAgent::seeing();
            while let Node::Decide(choice) = pos.node() {
                let choice = choice.clone();
                let _s = kind::scope(all, Some(choice.actor.0));
                if let Some(look) = lookahead(&pos, &choice) {
                    assert_eq!(look.len(), choice.opts.len());
                    looked += look.iter().filter(|l| l[0] > 0.0).count();
                }
                if kind::tree_kind_of(&choice).is_some_and(TreeKind::is_fused) && choice.opts.len() >= 2 {
                    nodes += 1;
                    let cands: Vec<usize> = (0..choice.opts.len()).collect();
                    if let Some(f) = fuse(&pos, &choice, &cands) {
                        fused_nodes += 1;
                        assert_eq!(f.firsts, cands);
                        for (fi, x) in f.follow.iter().enumerate() {
                            let n = f.pairs.iter().filter(|p| p.0 == fi).count();
                            match x {
                                Some(x) => {
                                    assert_eq!(n, x.cands.len());
                                    assert_eq!(x.choice.actor, choice.actor, "the follow-up is the same seat's");
                                    assert!(is_follow(f.kind, &x.choice));
                                }
                                None => {
                                    assert_eq!(n, 1);
                                    let mut p = pos.fork_search();
                                    p.answer(choice.pick(f.firsts[fi]).unwrap()).unwrap();
                                    assert!(!matches!(p.node(), Node::Decide(c) if c.actor == choice.actor && is_follow(f.kind, c)), "an unfused option has no immediate follow-up");
                                }
                            }
                        }
                        for p in 0..f.pairs.len() {
                            let Some((second, opt)) = f.second(p) else { continue };
                            pairs += 1;
                            // The pair as the search applies it.
                            let mut a = pos.fork_search();
                            a.answer(choice.pick(f.first_opt(p)).unwrap()).unwrap();
                            a.answer(second).unwrap();
                            // The engine in turn: the first answer, then the follow-up question as asked, its option found by value.
                            let mut b = pos.fork_search();
                            b.answer(choice.pick(f.first_opt(p)).unwrap()).unwrap();
                            let asked = b.choice().unwrap().clone();
                            let j = asked.opts.iter().position(|o| *o == opt).unwrap();
                            b.answer(asked.pick(j).unwrap()).unwrap();
                            assert_eq!(a.state_hash(), b.state_hash(), "seed {seed} pair {p}");
                            let mut c = f.follow[f.pairs[p].0].as_ref().unwrap().pos.fork_search();
                            c.answer(second).unwrap();
                            assert_eq!(a.state_hash(), c.state_hash());
                        }
                        let mut e = ti4_mcts_features::encode::Encoded::default();
                        encode_fused(&mut enc, &pos, &choice, &f, &mut e).unwrap();
                        assert_eq!(e.k(), f.pairs.len());
                        assert_eq!(e.opt.len(), f.pairs.len() * fa);
                        assert_eq!(e.opt_pair.len(), 2 * f.pairs.len());
                        for (p, pr) in f.pairs.iter().enumerate() {
                            // The pair part ends at `BASE_ROW + PAIR_COLS` (the token-split columns of layout 22 follow it).
                            let end = p * fa + BASE_ROW + PAIR_COLS;
                            assert_eq!(e.opt[end - 1], if pr.1.is_some() { 1.0 } else { 0.0 }, "the pair flag");
                            if pr.1.is_none() {
                                assert!(e.opt[end - PAIR_COLS..end].iter().all(|x| *x == 0.0));
                            }
                            assert!(e.opt[end..(p + 1) * fa].iter().all(|x| *x == 0.0), "no token-split columns on a fused row");
                        }
                        // The same pairs again from the stored list (the replay's path).
                        let rows: Vec<(usize, Option<usize>)> = f.pairs.iter().map(|&(fi, j)| (f.firsts[fi], j)).collect();
                        let g = from_pairs(&pos, &choice, &rows).unwrap();
                        let mut e2 = ti4_mcts_features::encode::Encoded::default();
                        encode_fused(&mut enc, &pos, &choice, &g, &mut e2).unwrap();
                        assert_eq!(e, e2);
                    }
                }
                let d = bot.decide(&pos, &choice).unwrap();
                pos.apply(d).unwrap();
            }
        }
        eprintln!("fused-kind questions {nodes}, fused {fused_nodes}, pairs with a follow-up {pairs}, menu options with a look-ahead {looked}");
        assert!(nodes > 0 && pairs > 0, "the games reach fused questions with pairs");
    }
}
