//! Unit tests of the tree on hand-made trees and of the search on real positions of the MCTS setup.

use ti4_engine_core::choice::Pick;
use ti4_engine_search::advance::default_tree;
use ti4_engine_search::agent::{RuleBotAgent, SeatAgent};
use ti4_engine_search::chance::SearchRng;
use ti4_engine_search::{Node as PosNode, Position, mcts_spec, start};
use ti4_mcts_features::kind::tree_kind_of;

use crate::canon::candidates;
use crate::eval::{RuleBotPrior, Uniform};
use crate::search::{Config, Searcher, Stats, new_root};
use crate::tree::{Body, Ch, Dec, Node, Tree, child_key};
use crate::value::SEATS;

/// The MCTS game of `seed` played by the rule bot (with its view) to its `skip`-th tree question with at least `min` candidates.
pub(crate) fn tree_position(seed: u64, skip: usize, min: usize) -> Position {
    let mut pos = start(&mcts_spec(seed)).unwrap();
    let mut bot = RuleBotAgent::seeing();
    let mut seen = 0;
    while let PosNode::Decide(choice) = pos.node() {
        let choice = choice.clone();
        if default_tree(&pos, &choice) && candidates(&pos, &choice, None).len() >= min {
            if seen == skip {
                return pos;
            }
            seen += 1;
        }
        let d = bot.decide(&pos, &choice).unwrap();
        pos.apply(d).unwrap();
    }
    panic!("the game ended before tree question {skip}");
}

fn leaf(v: [f32; SEATS], key: u64) -> Node {
    Node { n: 0, w: [0.0; SEATS], pos: None, key, decisions: 0, steps: 0, horizon: false, body: Body::Terminal(v), waste: crate::waste::NodeWaste::default() }
}

/// A hand-made tree on a real three-candidate question: candidate 0 a win for seat 1, candidate 1 a chance node (30 %: the actor wins,
/// 70 %: seat 2 wins), candidate 2 a win for the actor. No position is needed (nothing is expanded).
fn hand_tree() -> (Tree, u8) {
    let pos = tree_position(1, 0, 3);
    let choice = pos.choice().unwrap().clone();
    let actor = choice.actor.0;
    let a = usize::from(actor);
    let cands: Vec<usize> = (0..3).collect();
    let picks: Vec<Pick> = cands.iter().map(|&i| choice.pick(i).unwrap()).collect();
    let win = |s: usize| {
        let mut v = [0.0; SEATS];
        v[s] = 1.0;
        v
    };
    let (w_actor, w_other, w_third) = (win(a), win((a + 1) % SEATS), win((a + 2) % SEATS));
    let mut t = Tree::default();
    let root_key = 7;
    let mut w0 = [0.0f64; SEATS];
    w0.iter_mut().for_each(|x| *x = 0.25);
    t.root = t.push(Node {
        n: 1,
        w: w0,
        pos: None,
        key: root_key,
        decisions: 0,
        steps: 0,
        horizon: false,
        body: Body::Decision(Box::new(Dec {
            actor,
            kind: tree_kind_of(&choice).unwrap(),
            choice,
            cands,
            picks,
            logits: vec![0.0; 3],
            v_hat: [0.25; SEATS],
            children: vec![None; 3],
            dead: vec![false; 3],
            last_move: None,
            fused: None,
        })),
        waste: crate::waste::NodeWaste::default(),
    });
    let c0 = t.push(leaf(w_other, child_key(root_key, 0, 1)));
    let ck = child_key(root_key, 1, 1);
    let req = ti4_chance::Request::new(ti4_chance::Domain::Dice, ti4_chance::Kind::Dice { n: 1, sides: 10, hits_on: Some(8) });
    let faces = ti4_engine_search::chance::hit_outcomes(&req).unwrap();
    let ch = t.push(Node {
        n: 0,
        w: [0.0; SEATS],
        pos: None,
        key: ck,
        decisions: 0,
        steps: 0,
        horizon: false,
        body: Body::Chance(Box::new(Ch { req, faces: faces.iter().map(|f| f.0).collect(), p: vec![0.7, 0.3], class_of_hits: vec![0, 1], children: vec![None; 2] })),
        waste: crate::waste::NodeWaste::default(),
    });
    let miss = t.push(leaf(w_third, child_key(ck, 0, 2)));
    let hit = t.push(leaf(w_actor, child_key(ck, 1, 2)));
    let c2 = t.push(leaf(w_actor, child_key(root_key, 2, 1)));
    let set = |t: &mut Tree, id: u32, slot: usize, c: u32| t.node_mut(id).children_mut()[slot] = Some(c);
    set(&mut t, 0, 0, c0);
    set(&mut t, 0, 1, ch);
    set(&mut t, 0, 2, c2);
    set(&mut t, ch, 0, miss);
    set(&mut t, ch, 1, hit);
    // The pre-expanded children count one visit each, as if a simulation had made them (and backed up through the root).
    for (id, v) in [(c0, w_other), (hit, w_actor), (miss, w_third), (c2, w_actor)] {
        let path: Vec<u32> = if id == hit || id == miss { vec![0, ch, id] } else { vec![0, id] };
        for p in path {
            let n = t.node_mut(p);
            n.n += 1;
            for s in 0..SEATS {
                n.w[s] += f64::from(v[s]);
            }
        }
    }
    (t, actor)
}

#[test]
fn backups_on_a_hand_made_tree_are_max_n_vectors_with_exact_counts() {
    let (tree, actor) = hand_tree();
    tree.check_invariants().unwrap();
    let cfg = Config { gumbel_scale: 0.0, ..Config::default() };
    let mut eval = Uniform;
    let mut s = Searcher::new(&cfg, &mut eval, tree);
    let mut rng = SearchRng::new(1);
    let r = s.run(40, &mut rng, true).unwrap();
    s.tree.check_invariants().unwrap();
    assert_eq!(r.attempted, 40, "the budget is spent exactly");
    assert_eq!(r.sims, 40, "every simulation reached a terminal");
    let root = s.tree.node(0);
    assert_eq!(root.n, 1 + 4 + 40);
    let a = usize::from(actor);
    // Candidate 2 always wins for the actor: the search picks it, and its Q (for the actor) is exactly 1.
    assert_eq!(r.chosen, 2, "{r:?}");
    assert!((r.q[2] - 1.0).abs() < 1e-6);
    assert!(r.q[0].abs() < 1e-6, "candidate 0 never wins for the actor");
    // The chance node's visits follow its distribution (Stochastic MuZero's selection): within one of 30 % / 70 %.
    let ch = s.tree.node(2);
    let (miss, hit) = (s.tree.node(ch.children()[0].unwrap()).n, s.tree.node(ch.children()[1].unwrap()).n);
    let total = f64::from(miss + hit);
    assert!((f64::from(hit) - 0.3 * total).abs() <= 1.5, "hits {hit} of {total}");
    // max^n: the root's w is the sum of the backed-up vectors; the actor's component is its Q.
    let wsum: f64 = root.w.iter().sum();
    assert!((wsum - f64::from(root.n)).abs() < 1e-6);
    assert!(root.q(a).unwrap() > 0.5, "the actor's root value leans to its winning line");
    // The improved policy prefers the sure win.
    assert!(r.policy[2] > r.policy[1] && r.policy[1] > r.policy[0], "{:?}", r.policy);
}

#[test]
fn sequential_halving_spends_the_budget_and_keeps_the_best() {
    for (budget, max_considered) in [(8usize, 8usize), (16, 3), (5, 2), (2, 8), (1, 8), (33, 8)] {
        let (tree, _) = hand_tree();
        let cfg = Config { max_considered, ..Config::default() };
        let mut eval = Uniform;
        let mut s = Searcher::new(&cfg, &mut eval, tree);
        let mut rng = SearchRng::new(budget as u64);
        let r = s.run(budget, &mut rng, false).unwrap();
        assert_eq!(r.attempted, budget, "budget {budget}, m {max_considered}");
        assert_eq!(r.visits.iter().sum::<u32>() as usize, 4 + budget, "the visits of the root's children");
        s.tree.check_invariants().unwrap();
        if budget >= 3 * 2 {
            // With every candidate considered and enough simulations the sure win survives the halving.
            assert_eq!(r.chosen, 2, "budget {budget}, m {max_considered}: {r:?}");
        }
    }
}

#[test]
fn a_search_from_a_real_position_keeps_its_invariants_and_leaves_the_game_alone() {
    for (seed, skip) in [(1u64, 3usize), (2, 20), (3, 60)] {
        let pos = tree_position(seed, skip, 2);
        let (hash, streams) = (pos.state_hash(), pos.stream_positions());
        let choice = pos.choice().unwrap().clone();
        let cands = candidates(&pos, &choice, None);
        let cfg = Config::default();
        let mut eval = RuleBotPrior::default();
        let mut stats = Stats::default();
        let mut root = pos.fork_search();
        root.trim_ledger();
        let tree = new_root(root, cands.clone(), None, 11, &mut eval, &mut stats).unwrap();
        let mut s = Searcher::new(&cfg, &mut eval, tree);
        let r = s.run(24, &mut SearchRng::new(5), true).unwrap();
        s.tree.check_invariants().unwrap();
        assert_eq!(r.attempted, 24);
        assert!(r.sims > 0);
        assert!(cands.contains(&r.option));
        assert!((r.policy.iter().sum::<f32>() - 1.0).abs() < 1e-4);
        assert_eq!(s.tree.positions() + s.tree.nodes.iter().filter(|n| matches!(n.body, Body::Terminal(_))).count(), s.tree.len(), "a fresh tree holds a position at every non-terminal node");
        assert_eq!(pos.state_hash(), hash, "the search changed the game");
        assert_eq!(pos.stream_positions(), streams, "the search moved the game's streams");
    }
}

#[test]
fn a_reused_subtree_rederives_its_positions_and_keeps_its_statistics() {
    let pos = tree_position(2, 5, 2);
    let choice = pos.choice().unwrap().clone();
    let cands = candidates(&pos, &choice, None);
    let cfg = Config::default();
    let mut eval = Uniform;
    let mut stats = Stats::default();
    let tree = new_root(pos.fork_search(), cands, None, 3, &mut eval, &mut stats).unwrap();
    let mut s = Searcher::new(&cfg, &mut eval, tree);
    let first = s.run(16, &mut SearchRng::new(2), true).unwrap();
    // Re-root at the same question (as the agent does when nothing happened): every position dropped, the root's given back.
    let n_before = s.tree.node(0).n;
    let mut t = std::mem::take(&mut s.tree).subtree(0);
    assert_eq!(t.positions(), 0);
    let reach = t.reachable();
    assert_eq!(reach, t.len(), "the subtree holds only reachable nodes");
    t.node_mut(0).pos = Some(pos.fork_search());
    let mut s2 = Searcher::new(&cfg, &mut eval, t);
    let second = s2.run(16, &mut SearchRng::new(2), true).unwrap();
    assert_eq!(s2.tree.node(0).n, n_before + second.sims as u32, "the statistics carry over");
    assert!(s2.stats.rederived > 0, "the reused nodes' positions are re-derived");
    assert_eq!(s2.stats.mismatched, 0, "the same position re-derives the same halts");
    s2.tree.check_invariants().unwrap();
    assert!(first.sims > 0 && second.sims > 0);
}

#[test]
fn the_node_bound_stops_the_search() {
    let pos = tree_position(3, 10, 3);
    let choice = pos.choice().unwrap().clone();
    let cands = candidates(&pos, &choice, None);
    let cfg = Config { max_nodes: 12, ..Config::default() };
    let mut eval = Uniform;
    let mut stats = Stats::default();
    let tree = new_root(pos.fork_search(), cands, None, 5, &mut eval, &mut stats).unwrap();
    let mut s = Searcher::new(&cfg, &mut eval, tree);
    let r = s.run(64, &mut SearchRng::new(3), true).unwrap();
    assert!(s.tree.len() <= 12, "{} nodes", s.tree.len());
    assert_eq!(r.stats.full, 1, "the search reports the full tree");
    assert!(r.attempted < 64);
    s.tree.check_invariants().unwrap();
}

#[test]
fn the_budget_follows_the_playout_cap_and_halves_moves_and_closings() {
    use ti4_mcts_features::kind::TreeKind;
    let cfg = Config::default();
    assert_eq!(cfg.budget(TreeKind::Activate, true), 32);
    assert_eq!(cfg.budget(TreeKind::Draft, false), 8);
    assert_eq!(cfg.budget(TreeKind::Move, true), 16);
    assert_eq!(cfg.budget(TreeKind::Closing, false), 4);
    let tiny = Config { sims_fast: 1, ..Config::default() };
    assert_eq!(tiny.budget(TreeKind::Move, false), 1, "never zero");
}

/// The candidates: an activation keeps the hard filter's options; a movement after a ship keeps the ships at or after its key in the
/// canonical order, and `DoneMoving`.
#[test]
fn candidates_apply_the_activation_filter_and_the_canonical_move_order() {
    use crate::canon::{is_move, move_key};
    use ti4_mcts_features::filter;
    let (mut activations, mut moves) = (0, 0);
    for seed in [1u64, 2] {
        let mut pos = start(&mcts_spec(seed)).unwrap();
        let mut bot = RuleBotAgent::seeing();
        while let PosNode::Decide(choice) = pos.node() {
            let choice = choice.clone();
            if filter::is_activation(&choice.ask) {
                let seen = pos.seen().unwrap();
                assert_eq!(candidates(&pos, &choice, None), filter::options(&seen, &choice));
                activations += 1;
            }
            if is_move(&choice) {
                let keys: Vec<_> = choice.opts.as_slice().iter().map(move_key).collect();
                let mut ships: Vec<_> = keys.iter().flatten().copied().collect();
                ships.sort();
                if ships.len() >= 3 {
                    let last = ships[ships.len() / 2];
                    let c = candidates(&pos, &choice, Some((choice.actor.0, last)));
                    for (i, k) in keys.iter().enumerate() {
                        assert_eq!(c.contains(&i), k.is_none_or(|k| k >= last), "option {i} key {k:?} vs {last:?}");
                    }
                    let other = candidates(&pos, &choice, Some((choice.actor.0 ^ 1, last)));
                    assert_eq!(other.len(), choice.opts.len(), "another seat's move constrains nothing");
                    moves += 1;
                }
            }
            let d = bot.decide(&pos, &choice).unwrap();
            pos.apply(d).unwrap();
        }
    }
    assert!(activations > 50 && moves > 5, "{activations} activations, {moves} moves");
}

/// The value's perspective on real positions: at every scoring question of two rule-bot games, a search with flat priors and the VP
/// share as the value (no Gumbel noise) picks an answer that gains the actor the most points right away (scoring beats not scoring).
#[test]
fn a_search_with_a_points_value_scores_when_it_can() {
    use crate::eval::{Evaluation, FnEvaluator};
    use crate::value::{to_relative, vp_value};
    use ti4_mcts_features::kind::TreeKind;
    let mut checked = 0;
    for seed in [1u64, 2] {
        let mut pos = start(&mcts_spec(seed)).unwrap();
        let mut bot = RuleBotAgent::seeing();
        while let PosNode::Decide(choice) = pos.node() {
            let choice = choice.clone();
            if default_tree(&pos, &choice) && tree_kind_of(&choice) == Some(TreeKind::Score) {
                let cands = candidates(&pos, &choice, None);
                let me = usize::from(choice.actor.0);
                let gain: Vec<i16> = cands
                    .iter()
                    .map(|&c| {
                        let mut f = pos.fork_search();
                        f.answer_index(c).unwrap();
                        f.vp()[me] - pos.vp()[me]
                    })
                    .collect();
                if cands.len() >= 2 && gain.iter().any(|g| *g != gain[0]) {
                    let mut eval = FnEvaluator {
                        name: "vp".into(),
                        f: Box::new(|p, c, k, _| Ok(Evaluation { logits: vec![0.0; k.len()], value: to_relative(&vp_value(&p.vp(), 1.0), usize::from(c.actor.0)) })),
                    };
                    let cfg = Config { gumbel_scale: 0.0, ..Config::default() };
                    let mut stats = Stats::default();
                    let tree = new_root(pos.fork_search(), cands.clone(), None, 9, &mut eval, &mut stats).unwrap();
                    let mut s = Searcher::new(&cfg, &mut eval, tree);
                    let r = s.run(16, &mut SearchRng::new(1), true).unwrap();
                    let best = *gain.iter().max().unwrap();
                    assert_eq!(gain[r.chosen], best, "seed {seed}: gains {gain:?}, chose {} (q {:?})", r.chosen, r.q);
                    checked += 1;
                }
            }
            let d = bot.decide(&pos, &choice).unwrap();
            pos.apply(d).unwrap();
        }
    }
    assert!(checked >= 3, "{checked} scoring questions checked");
}

/// The net evaluator (wired at integration 30) on real positions: the tiny parity fixture of `ti4-mcts-net` (real feature widths, small
/// model). One logit per candidate (the net's raw option logit at that option index), the value the win head's softmax put back on its
/// absolute seats through the seating order and then made actor-relative; a search with it keeps its invariants and the game.
#[test]
fn the_net_evaluator_maps_logits_and_the_seat_order_and_drives_a_search() {
    use std::sync::Arc;

    use ti4_mcts_features::encode::{self, Encoded, Encoder};
    use ti4_mcts_features::npy;
    use ti4_mcts_net::Scratch;

    use crate::eval::{Evaluator, NetEvaluator};
    use crate::value::to_relative;

    let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../ti4-mcts-net/tests/fixtures/tiny/weights.t4w");
    let net = Arc::new(NetEvaluator::load(&path).expect("the tiny fixture fits this build's features"));
    for (seed, skip) in [(1u64, 2usize), (2, 15), (3, 40)] {
        let pos = tree_position(seed, skip, 2);
        let (hash, streams) = (pos.state_hash(), pos.stream_positions());
        let choice = pos.choice().unwrap().clone();
        let cands = candidates(&pos, &choice, None);
        let mut eval = NetEvaluator::new(Arc::clone(&net));
        let e = eval.evaluate(&pos, &choice, &cands, 1).unwrap();
        assert_eq!(e.logits.len(), cands.len());
        assert!((e.value.iter().sum::<f32>() - 1.0).abs() < 1e-4, "{:?}", e.value);
        // The output cache: the same record again is a hit and returns exactly the same evaluation (bit for bit).
        let again = eval.evaluate(&pos, &choice, &cands, 1).unwrap();
        assert_eq!((eval.passes, eval.hits), (1, 1));
        assert!(again.logits.iter().zip(&e.logits).all(|(a, b)| a.to_bits() == b.to_bits()) && again.value == e.value);
        // The reference: the same encoding by hand, the win probabilities by seating order.
        let seen = pos.seen().unwrap();
        let mut buf = Encoded::default();
        Encoder::with_version(net.dims.feature_version).with_kinds(net.dims.kinds).encode_into(&seen, &choice, &mut buf);
        for v in buf.sys.iter_mut().chain(buf.seat.iter_mut()).chain(buf.obj.iter_mut()).chain(buf.glob.iter_mut()).chain(buf.opt.iter_mut()) {
            *v = npy::f16_round(*v);
        }
        let out = net.forward(&buf, &mut Scratch::default());
        for (l, c) in e.logits.iter().zip(&cands) {
            assert!((l - out.logits[*c]).abs() < 1e-6);
        }
        let win = out.win_probs();
        let mut abs = [0.0; SEATS];
        for (k, s) in encode::relative_seats(&seen, choice.actor).iter().enumerate() {
            abs[usize::from(s.0)] = win[k];
        }
        assert_eq!(e.value, to_relative(&abs, usize::from(choice.actor.0)));
        // In the MCTS setup the seating order is the seat order, so the net's order is this crate's `(actor + k) % 4`.
        let rel: Vec<u8> = encode::relative_seats(&seen, choice.actor).iter().map(|s| s.0).collect();
        let want: Vec<u8> = (0..4u8).map(|k| (choice.actor.0 + k) % 4).collect();
        assert_eq!(rel, want, "seed {seed}: the seating order is not the seat order");
        // A search with it.
        let cfg = Config::default();
        let mut stats = Stats::default();
        let tree = new_root(pos.fork_search(), cands.clone(), None, 11, &mut eval, &mut stats).unwrap();
        let mut s = Searcher::new(&cfg, &mut eval, tree);
        let r = s.run(16, &mut SearchRng::new(5), true).unwrap();
        s.tree.check_invariants().unwrap();
        assert_eq!(r.attempted, 16);
        assert!(cands.contains(&r.option));
        drop(s);
        assert!(eval.passes > 0);
        assert_eq!(pos.state_hash(), hash);
        assert_eq!(pos.stream_positions(), streams);
    }
}

/// A round-mode tree position: the rule bot's game of `seed` at its `skip`-th tree question of a major kind with 2+ candidates.
fn major_position(seed: u64, skip: usize) -> Position {
    let mut pos = start(&mcts_spec(seed)).unwrap();
    let mut bot = RuleBotAgent::seeing();
    let mut seen = 0;
    while let PosNode::Decide(choice) = pos.node() {
        let choice = choice.clone();
        if default_tree(&pos, &choice) && tree_kind_of(&choice).is_some_and(crate::round::is_major) && candidates(&pos, &choice, None).len() >= 2 {
            if seen == skip {
                return pos;
            }
            seen += 1;
        }
        let d = bot.decide(&pos, &choice).unwrap();
        pos.apply(d).unwrap();
    }
    panic!("the game ended before major question {skip}");
}

fn round_search(pos: &Position, round: crate::round::RoundCfg, budget: usize, m: usize) -> (crate::search::SearchResult, Tree, Stats) {
    let choice = pos.choice().unwrap().clone();
    let cands = candidates(pos, &choice, None);
    let cfg = Config { round: Some(round), max_considered: m, ..Config::default() };
    let mut eval = RuleBotPrior::default();
    let mut stats = Stats::default();
    let mut root = pos.fork_search();
    root.trim_ledger();
    let tree = new_root(root, cands, None, 17, &mut eval, &mut stats).unwrap();
    let mut s = Searcher::new(&cfg, &mut eval, tree);
    let r = s.run(budget, &mut SearchRng::new(9), true).unwrap();
    let stats = s.stats;
    (r, s.tree, stats)
}

/// The round-deep search on real major questions (rule-bot prior, sharp): no `Move` node (and no other minor kind) is ever in the tree
/// while minor questions were answered on the way; no failed expansion; the visit invariants hold; the lines go deeper in major
/// decisions than the default search's on the same budget; the game is left alone.
#[test]
fn the_round_search_branches_only_on_major_decisions_and_goes_deeper() {
    let round = crate::round::RoundCfg { temp: 0.25, ..crate::round::RoundCfg::default() };
    let (mut deeper, mut minor) = (0, 0);
    for (seed, skip) in [(1u64, 12usize), (2, 30), (3, 45), (4, 8)] {
        let pos = major_position(seed, skip);
        let hash = pos.state_hash();
        let (r, tree, stats) = round_search(&pos, round, 48, 2);
        tree.check_invariants().unwrap();
        assert_eq!(stats.errors, 0, "seed {seed}: failed expansions");
        assert!(r.sims > 0);
        for node in &tree.nodes {
            if let Body::Decision(d) = &node.body {
                assert!(crate::round::is_major(d.kind), "seed {seed}: a {:?} node in the round tree", d.kind);
            }
        }
        minor += stats.minor_answered;
        assert_eq!(stats.depth.sims, r.sims as u64);
        // The default search on the same question and budget.
        let choice = pos.choice().unwrap().clone();
        let cfg = Config { max_considered: 2, ..Config::default() };
        let mut eval = RuleBotPrior::default();
        let mut st = Stats::default();
        let tree = new_root(pos.fork_search(), candidates(&pos, &choice, None), None, 17, &mut eval, &mut st).unwrap();
        let mut s = Searcher::new(&cfg, &mut eval, tree);
        s.run(48, &mut SearchRng::new(9), true).unwrap();
        eprintln!(
            "seed {seed}: round {:?} major depth mean {:.2} max {} (steps {:.1}), default mean {:.2} max {}",
            r.kind,
            stats.depth.mean(stats.depth.major_sum),
            stats.depth.major_max,
            stats.depth.mean(stats.depth.steps_sum),
            s.stats.depth.mean(s.stats.depth.major_sum),
            s.stats.depth.major_max
        );
        deeper += i32::from(stats.depth.major_max > s.stats.depth.major_max);
        assert!(stats.depth.major_max >= 8, "seed {seed}: the round search stayed shallow: {:?}", stats.depth);
        assert_eq!(pos.state_hash(), hash, "the search changed the game");
    }
    assert!(minor > 0, "no minor question was answered inside the round search");
    assert!(deeper >= 3, "the round search is not deeper than the default one ({deeper} of 4)");
}

/// The same question searched twice in round mode gives the same result and tree; `leaf=policy` takes every line to the horizon or the
/// end of the game.
#[test]
fn the_round_search_is_deterministic_and_policy_leaves_reach_the_horizon() {
    let pos = major_position(5, 20);
    let round = crate::round::RoundCfg { temp: 0.5, ..crate::round::RoundCfg::default() };
    let (a, ta, sa) = round_search(&pos, round, 24, 4);
    let (b, tb, sb) = round_search(&pos, round, 24, 4);
    assert_eq!((a.chosen, &a.visits, ta.len()), (b.chosen, &b.visits, tb.len()));
    assert_eq!(sa.depth, sb.depth);
    assert_eq!(sa.minor_answered, sb.minor_answered);
    let policy = crate::round::RoundCfg { leaf: crate::round::Leaf::Policy, ..round };
    let (r, tree, stats) = round_search(&pos, policy, 6, 2);
    tree.check_invariants().unwrap();
    assert_eq!(stats.errors, 0);
    assert_eq!(stats.depth.ended_horizon + stats.depth.ended_terminal, r.sims as u64, "a policy line stopped short: {:?}", stats.depth);
    assert!(stats.rollout_major > 0);
    eprintln!("policy leaves: {:?}, {} greedy majors", stats.depth, stats.rollout_major);
}

/// The teacher knobs of docs/MCTS_GENERATION_TEACHER_KNOBS.md (`kavg`, `kmul`, `kavgk`, `kpick`, `ens`, `nodes`, `cvisit`, `cscale`).
mod teacher_knobs {
    use std::sync::Arc;

    use super::tree_position;
    use crate::agent::MctsAgent;
    use crate::canon::candidates;
    use crate::eval::{Ensemble, Evaluator, NetEvaluator};
    use crate::search::{Config, kinds_mask};
    use crate::seats::{NetCache, SeatSpec};
    use ti4_mcts_features::kind::{TreeKind, tree_kind_of};

    fn tiny() -> String {
        std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../ti4-mcts-net/tests/fixtures/tiny/weights.t4w").display().to_string()
    }

    fn net() -> Arc<ti4_mcts_net::Net> {
        Arc::new(NetEvaluator::load(std::path::Path::new(&tiny())).unwrap())
    }

    #[test]
    fn the_seat_keys_set_the_knobs_and_absent_keys_leave_the_defaults() {
        let mut nets = NetCache::default();
        let t = tiny();
        let SeatSpec::Mcts(m) = SeatSpec::parse(&format!("mcts:net={t},kavg=3,kmul=2,kavgk=-draft,kpick=argmax,nodes=8192,cvisit=25,cscale=0.5,ens={t}+{t}"), &mut nets).unwrap() else { panic!() };
        assert_eq!((m.cfg.kavg, m.cfg.kavg_mul, m.cfg.max_nodes, m.cfg.c_visit, m.cfg.c_scale, m.cfg.kavg_argmax, m.ens.len()), (3, 2.0, 8192, 25.0, 0.5, true, 2));
        assert_eq!(m.cfg.kavg_kinds & (1 << TreeKind::Draft.index()), 0);
        assert_ne!(m.cfg.kavg_kinds & (1 << TreeKind::Menu.index()), 0);
        let SeatSpec::Mcts(d) = SeatSpec::parse(&format!("mcts:net={t}"), &mut nets).unwrap() else { panic!() };
        let def = Config::default();
        assert_eq!((d.cfg.kavg, d.cfg.kavg_mul, d.cfg.kavg_kinds, d.cfg.kavg_argmax, d.cfg.max_nodes, d.cfg.c_visit, d.cfg.c_scale, d.ens.len()), (0, 1.0, 0, false, def.max_nodes, 50.0, 1.0, 0));
        assert!(SeatSpec::parse("mcts:eval=rule,ens=x.t4w", &mut nets).is_err());
        assert!(SeatSpec::parse(&format!("mcts:eval=rule,ens={t}"), &mut nets).is_err(), "ens needs net=");
        assert!(SeatSpec::parse(&format!("mcts:net={t},kmul=0"), &mut nets).is_err());
        assert!(SeatSpec::parse(&format!("mcts:net={t},kpick=best"), &mut nets).is_err());
        let SeatSpec::Mcts(q) = SeatSpec::parse(&format!("mcts:net={t},qnorm=floor0.05,tcscale=0.1"), &mut nets).unwrap() else { panic!() };
        assert_eq!((q.cfg.rescale_q, q.cfg.qfloor, q.cfg.target_c_scale, q.cfg.c_scale), (true, 0.05, Some(0.1), 1.0));
        let SeatSpec::Mcts(q) = SeatSpec::parse(&format!("mcts:net={t},qnorm=none"), &mut nets).unwrap() else { panic!() };
        assert!(!q.cfg.rescale_q);
        assert_eq!((d.cfg.rescale_q, d.cfg.qfloor, d.cfg.target_c_scale), (true, 0.0, None));
        assert!(SeatSpec::parse(&format!("mcts:net={t},qnorm=floor0"), &mut nets).is_err() && SeatSpec::parse(&format!("mcts:net={t},qnorm=max"), &mut nets).is_err());
        assert!(kinds_mask("nokind").is_err() && kinds_mask("-all").is_err());
        assert_eq!(kinds_mask("menu+move").unwrap(), (1 << TreeKind::Menu.index()) | (1 << TreeKind::Move.index()));
    }

    #[test]
    fn the_budget_split_rounds_up_with_a_floor_of_8() {
        let c = Config { kavg: 2, ..Config::default() };
        assert_eq!((c.kavg_budget(512, 2), c.kavg_budget(64, 2), c.kavg_budget(9, 2), c.kavg_budget(4, 2), c.kavg_budget(16, 4)), (256, 32, 8, 4, 8));
        let c = Config { kavg: 4, kavg_mul: 4.0, ..Config::default() };
        assert_eq!(c.kavg_budget(256, 4), 256);
        assert_eq!(Config { kavg: 1, ..Config::default() }.kavg_for(TreeKind::Menu), None);
        let c = Config { kavg: 2, kavg_kinds: kinds_mask("-draft").unwrap(), ..Config::default() };
        assert_eq!((c.kavg_for(TreeKind::Draft), c.kavg_for(TreeKind::Menu)), (None, Some(2)));
    }

    /// `kavg=K`: one decision, K searches of budget / K, the averaged policy recorded; `kavg=1` (off) is the single search bit for bit.
    #[test]
    fn an_averaged_search_splits_the_budget_and_averages() {
        let n = net();
        for (seed, skip) in [(1u64, 2usize), (2, 15)] {
            let pos = tree_position(seed, skip, 3);
            let choice = pos.choice().unwrap().clone();
            let cands = candidates(&pos, &choice, None);
            let base = Config { sims_full: 64, sims_fast: 64, gumbel_scale: 1.0, half_kinds: false, ..Config::default() };
            let mut one = MctsAgent::new(base.clone(), Box::new(NetEvaluator::new(Arc::clone(&n))));
            let r1 = one.search(&pos, &choice, cands.clone(), None).unwrap();
            let mut off = MctsAgent::new(Config { kavg: 1, kavg_mul: 3.0, ..base.clone() }, Box::new(NetEvaluator::new(Arc::clone(&n))));
            let r0 = off.search(&pos, &choice, cands.clone(), None).unwrap();
            assert_eq!((r0.option, r0.visits.clone(), r0.sims), (r1.option, r1.visits.clone(), r1.sims));
            assert!(r0.policy.iter().zip(&r1.policy).all(|(a, b)| a.to_bits() == b.to_bits()));
            let mut avg = MctsAgent::new(Config { kavg: 2, ..base.clone() }, Box::new(NetEvaluator::new(Arc::clone(&n))));
            let r = avg.search(&pos, &choice, cands.clone(), None).unwrap();
            assert_eq!((avg.counts.kavg, avg.counts.searched, avg.stats.searches), (1, 1, 2));
            assert_eq!((r.budget, r.cands.clone()), (64, cands.clone()));
            assert!(r.attempted <= 64 && r.sims > 0);
            assert!((r.policy.iter().sum::<f32>() - 1.0).abs() < 1e-4);
            assert!(cands.contains(&r.option) && r.visits[r.chosen] > 0);
            assert!(avg.kept_tree().is_none(), "an averaged search keeps no tree");
            // Deterministic.
            let mut again = MctsAgent::new(Config { kavg: 2, ..base.clone() }, Box::new(NetEvaluator::new(Arc::clone(&n))));
            let r2 = again.search(&pos, &choice, cands.clone(), None).unwrap();
            assert_eq!((r2.option, r2.visits.clone()), (r.option, r.visits.clone()));
            // kmul=2: each of the two searches gets the full budget.
            let mut big = MctsAgent::new(Config { kavg: 2, kavg_mul: 2.0, ..base.clone() }, Box::new(NetEvaluator::new(Arc::clone(&n))));
            let rb = big.search(&pos, &choice, cands.clone(), None).unwrap();
            assert_eq!(rb.budget, 128);
            // kavgk without this kind: the single search.
            let kind = tree_kind_of(&choice).unwrap();
            let other = if kind == TreeKind::Draft { "menu" } else { "draft" };
            let mut skip_k = MctsAgent::new(Config { kavg: 2, kavg_kinds: kinds_mask(other).unwrap(), ..base.clone() }, Box::new(NetEvaluator::new(Arc::clone(&n))));
            let rs = skip_k.search(&pos, &choice, cands.clone(), None).unwrap();
            assert_eq!((skip_k.counts.kavg, rs.visits.clone()), (0, r1.visits.clone()));
        }
    }

    /// `tscale=`: the same search and played move as without it (play keeps c_scale), only the recorded target differs (softer).
    #[test]
    fn tscale_changes_only_the_target() {
        let n = net();
        let pos = tree_position(2, 15, 3);
        let choice = pos.choice().unwrap().clone();
        let cands = candidates(&pos, &choice, None);
        let base = Config { sims_full: 64, sims_fast: 64, gumbel_scale: 1.0, half_kinds: false, ..Config::default() };
        let r1 = MctsAgent::new(base.clone(), Box::new(NetEvaluator::new(Arc::clone(&n)))).search(&pos, &choice, cands.clone(), None).unwrap();
        let r2 = MctsAgent::new(Config { target_c_scale: Some(0.1), ..base.clone() }, Box::new(NetEvaluator::new(Arc::clone(&n)))).search(&pos, &choice, cands.clone(), None).unwrap();
        assert_eq!((r1.option, r1.visits.clone()), (r2.option, r2.visits.clone()));
        assert!(r2.play_policy.as_ref().unwrap().iter().zip(&r1.policy).all(|(a, b)| a.to_bits() == b.to_bits()));
        let ent = |p: &[f32]| -p.iter().filter(|x| **x > 0.0).map(|x| x * x.ln()).sum::<f32>();
        assert!(ent(&r2.policy) >= ent(&r1.policy) - 1e-6, "{:?} {:?}", r1.policy, r2.policy);
    }

    /// `ens=`: an ensemble of one net twice is that net (the same probabilities and values), and its members must share a layout.
    #[test]
    fn an_ensemble_of_copies_is_the_net() {
        let n = net();
        let pos = tree_position(3, 4, 2);
        let choice = pos.choice().unwrap().clone();
        let cands = candidates(&pos, &choice, None);
        let single = NetEvaluator::new(Arc::clone(&n)).evaluate(&pos, &choice, &cands, 1).unwrap();
        let mut ens = Ensemble::new(vec![Arc::clone(&n), Arc::clone(&n)]).unwrap();
        let e = ens.evaluate(&pos, &choice, &cands, 1).unwrap();
        let (p, q) = (crate::gumbel::softmax(&single.logits), crate::gumbel::softmax(&e.logits));
        assert!(p.iter().zip(&q).all(|(a, b)| (a - b).abs() < 1e-5), "{p:?} {q:?}");
        assert!(single.value.iter().zip(&e.value).all(|(a, b)| (a - b).abs() < 1e-6));
        let mut other = (*n).clone();
        other.dims.feature_version += 1;
        assert!(Ensemble::new(vec![Arc::clone(&n), Arc::new(other)]).is_err());
    }

    /// The knobs in whole games (a short table): no error, every searched decision of a `kavg` seat averaged.
    #[test]
    fn games_with_the_knobs_run() {
        let mut nets = NetCache::default();
        let t = tiny();
        let specs: Vec<SeatSpec> = [
            format!("mcts:net={t},sims=16/8,gumbel=1,kavg=2"),
            "rule".to_owned(),
            format!("mcts:net={t},sims=16/8,gumbel=1,ens={t},nodes=64,cvisit=30,cscale=0.8"),
            format!("mcts:net={t},sims=16/8,gumbel=1,kavg=2,kmul=2,kavgk=-draft,kpick=argmax,qnorm=floor0.05,tcscale=0.3"),
        ]
        .iter()
        .map(|s| SeatSpec::parse(s, &mut nets).unwrap())
        .collect();
        let g = crate::seats::play_table(7, &specs, ti4_engine_search::driver::Limits { max_steps: 3_000, max_rounds: 2 }, Some(0)).unwrap();
        assert!(g.error.is_none(), "{:?}", g.error);
        let s0 = &g.seats[0];
        assert!(s0.counts.searched > 0 && s0.counts.kavg == s0.counts.searched, "{:?}", s0.counts);
        assert_eq!(g.seats[2].counts.kavg, 0);
        assert!(g.seats[3].counts.kavg > 0 && g.seats[3].counts.kavg <= g.seats[3].counts.searched);
        assert!(g.recorders.iter().any(|(s, _)| *s == 0));
    }
}
