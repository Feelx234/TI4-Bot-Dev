//! Whole games with MCTS seats (lane L6): they end without engine errors, the search is deterministic, the real game is the game its
//! answers make (no search leaks into it), tree reuse happens, and the A/B plumbing against the rule bot runs. No strength claim.

use ti4_engine_search::driver::{Limits, replay};
use ti4_engine_search::{mcts_spec, start};
use ti4_mcts::Config;
use ti4_mcts::play::{EvalSpec, play_game};

fn small() -> Config {
    Config { sims_full: 8, sims_fast: 2, ..Config::default() }
}

/// The rollout evaluator (rule-bot rollouts of 40 answers, flat priors) at one seat: full 4-player games to the end on three seeds, no
/// engine error; searches, chance nodes and reused trees happen; the game replays from its answers alone to the same position.
#[test]
fn an_mcts_seat_with_rollouts_plays_whole_games() {
    for (seed, seat) in [(1u64, 0u8), (2, 1), (3, 2)] {
        let r = play_game(seed, &[seat], &small(), &EvalSpec::Rollout { horizon: 40, rule_prior: false }, Limits::default()).unwrap();
        assert_eq!(r.error, None, "seed {seed}");
        assert!(r.outcome.finished, "seed {seed}: {:?}", r.outcome);
        assert!(r.counts.searched > 30, "seed {seed}: {:?}", r.counts);
        assert!(r.stats.sims >= r.counts.searched, "seed {seed}: {:?}", r.stats);
        assert!(r.stats.reused > 0, "seed {seed}: no tree was reused: {:?}", r.stats);
        assert_eq!(r.stats.errors, 0, "seed {seed}: failed expansions: {:?}", r.stats);
        eprintln!(
            "seed {seed} seat {seat}: {:?} in {:.1} s; searches {} (full {}), forced {}, delegated {}; sims {}, {:.0} sims/s; expanded {}, chance {}, reused {} ({} nodes, re-derived {}, mismatched {})",
            r.outcome,
            r.secs,
            r.counts.searched,
            r.counts.full,
            r.counts.forced,
            r.counts.delegated,
            r.stats.sims,
            r.stats.sims_per_s(),
            r.stats.expanded,
            r.stats.chance_nodes,
            r.stats.reused,
            r.stats.reused_nodes,
            r.stats.rederived,
            r.stats.mismatched
        );
        // The real game is the game of its answers: the search never changed it (nor its streams).
        let mut again = start(&mcts_spec(seed)).unwrap();
        replay(&mut again, &r.records).unwrap();
        assert_eq!(again.outcome(), r.outcome, "seed {seed}");
        assert_eq!(again.steps(), r.steps);
    }
}

/// The same seed and search seed give the same game, answer for answer; another search seed is another search.
#[test]
fn the_search_is_deterministic() {
    let limits = Limits { max_steps: 400, max_rounds: 30 };
    let a = play_game(4, &[0, 2], &small(), &EvalSpec::RulePrior, limits).unwrap();
    let b = play_game(4, &[0, 2], &small(), &EvalSpec::RulePrior, limits).unwrap();
    assert_eq!(a.error, None);
    assert!(a.counts.searched > 20, "{:?}", a.counts);
    assert_eq!(a.records, b.records, "the same seeds, another game");
    assert_eq!(a.stats.sims, b.stats.sims);
    assert_eq!(a.stats.expanded, b.stats.expanded);
    let c = play_game(4, &[0, 2], &Config { seed: 99, ..small() }, &EvalSpec::RulePrior, limits).unwrap();
    assert_eq!(c.error, None);
    assert!(c.records != a.records || c.stats.expanded != a.stats.expanded, "another search seed searched alike");
}

/// Four MCTS seats (the self-play table) with the uniform evaluator and a tiny budget: a whole game, no error.
#[test]
fn four_mcts_seats_play_a_whole_game() {
    let cfg = Config { sims_full: 4, sims_fast: 2, ..Config::default() };
    let r = play_game(5, &[0, 1, 2, 3], &cfg, &EvalSpec::RulePrior, Limits::default()).unwrap();
    assert_eq!(r.error, None);
    assert!(r.outcome.finished, "{:?}", r.outcome);
    assert!(r.counts.searched > 100, "{:?}", r.counts);
    eprintln!("4 MCTS seats: {:?} in {:.1} s, {:?}", r.outcome, r.secs, r.counts);
}

/// The A/B plumbing against the rule bot (a very small budget, two seeds, paired with the all-rule-bot game of the same seed): both
/// games end; the report is printed. Not a strength claim.
#[test]
fn the_ab_smoke_against_the_rule_bot_runs() {
    let cfg = Config { sims_full: 4, sims_fast: 2, ..Config::default() };
    let (mut mcts_wins, mut base_wins, mut dvp) = (0, 0, 0i32);
    for seed in [11u64, 12] {
        let seat = (seed % 4) as u8;
        let base = play_game(seed, &[], &cfg, &EvalSpec::RulePrior, Limits::default()).unwrap();
        let ab = play_game(seed, &[seat], &cfg, &EvalSpec::RulePrior, Limits::default()).unwrap();
        assert_eq!(base.error, None);
        assert_eq!(ab.error, None);
        assert!(base.outcome.finished && ab.outcome.finished);
        mcts_wins += i32::from(ab.outcome.winner == Some(usize::from(seat)));
        base_wins += i32::from(base.outcome.winner == Some(usize::from(seat)));
        dvp += i32::from(ab.outcome.vp[usize::from(seat)]) - i32::from(base.outcome.vp[usize::from(seat)]);
    }
    eprintln!("A/B smoke (2 seeds): MCTS seat wins {mcts_wins}, the rule bot in that seat {base_wins}, delta VP {dvp}");
}

/// The self-play recording (lane L8): a table of four searching seats (rule-bot prior, tiny budget) records one training record per
/// full search with the improved policy spread over the options (sums to 1, only on candidates inside the filter's mask), a TD(lambda)
/// value target that is a distribution, the outcome as `zo` rotated to the actor, the final points; the shard files have the shapes the
/// trainer's loader checks. With `lambda = 1` the target is the outcome.
#[test]
fn self_play_tables_record_full_searches_into_shards() {
    use ti4_mcts::seats::{MctsSpec, SeatSpec, play_table, score};
    use ti4_mcts_features::npy;
    use ti4_mcts_features::shard::ShardWriter;

    let spec = SeatSpec::Mcts(Box::new(MctsSpec { cfg: Config { sims_full: 4, sims_fast: 2, gumbel_scale: 1.0, ..Config::default() }, eval: EvalSpec::RulePrior, peek: false, choose: Default::default(), greedy: None, time: None, hgate: false, reach: false, ens: Vec::new() }));
    let specs = vec![spec.clone(), SeatSpec::Rule, spec.clone(), spec];
    let g = play_table(7, &specs, Limits { max_steps: 2500, max_rounds: 30 }, Some(3)).unwrap();
    assert_eq!(g.error, None);
    assert_eq!(g.recorders.len(), 3, "the rule-bot seat records nothing");
    let full: u64 = g.seats.iter().map(|s| s.counts.full).sum();
    let searched: u64 = g.seats.iter().map(|s| s.counts.searched).sum();
    let noted: usize = g.recorders.iter().map(|(_, r)| r.samples.len()).sum();
    let recorded: usize = g.recorders.iter().map(|(_, r)| r.records()).sum();
    assert_eq!(noted as u64, searched, "one sample per search");
    assert_eq!(recorded as u64, full, "one record per full search");
    assert!(recorded > 10, "{recorded}");
    let (z, vp) = score(&g.outcome);
    let zv = [z[0], z[1], z[2], z[3]];
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("l8-shard");
    let _ = std::fs::remove_dir_all(&dir);
    let mut w = ShardWriter::new();
    w.plain = true;
    let mut lambda_one = ShardWriter::new();
    for (seat, rec) in g.recorders {
        for s in &rec.samples {
            let Some(r) = &s.record else { continue };
            assert_eq!(r.meta.actor, seat);
            assert_eq!((r.meta.net, r.meta.sims > 0, r.meta.tree_kind >= 0), (3, true, true));
            let sum: f32 = r.pi.iter().sum();
            assert!((sum - 1.0).abs() < 1e-3, "pi sums to {sum}");
            for (k, p) in r.pi.iter().enumerate() {
                assert!(*p == 0.0 || r.enc.mask[k], "policy mass outside the mask");
            }
            assert!(r.pi[usize::from(r.meta.picked)] > 0.0, "the played option has no mass");
        }
        let mut again = Recorder2(rec.samples.clone());
        let mut rec = rec;
        let (n, gap) = rec.finish(&zv, &vp, 0.95, &mut w);
        assert!(n > 0 && gap >= 0.0);
        let (n1, gap1) = again.finish(&zv, &vp, &mut lambda_one);
        assert_eq!(n1, n);
        assert!(gap1.abs() < 1e-6, "lambda 1 moved the target: {gap1}");
    }
    let n = w.write(&dir).unwrap();
    assert_eq!(n, recorded);
    let rd = |name: &str| npy::read(&dir.join(name)).unwrap();
    let (zt, zo, pi, off, meta) = (rd("z.npy"), rd("zo.npy"), rd("pi.npy"), rd("opt_off.npy"), rd("meta.npy"));
    assert_eq!(zt.shape, vec![n, 4]);
    assert_eq!(zo.shape, vec![n, 4]);
    assert_eq!(off.shape, vec![n + 1]);
    assert_eq!(pi.shape, vec![usize::try_from(off.i[n]).unwrap()]);
    assert_eq!(meta.shape[0], n);
    for i in 0..n {
        let s: f32 = zt.f[i * 4..i * 4 + 4].iter().sum();
        assert!((s - 1.0).abs() < 2e-2, "TD target sums to {s}");
        let o: f32 = zo.f[i * 4..i * 4 + 4].iter().sum();
        assert!((o - 1.0).abs() < 1e-3, "outcome sums to {o}");
    }
    // `zo` is the outcome rotated to the actor: the winner's records carry 1 at block 0.
    if let Some(winner) = g.outcome.winner {
        let cols = ti4_mcts_features::shard::META.len();
        let actor = ti4_mcts_features::shard::META.iter().position(|c| *c == "actor").unwrap();
        for i in 0..n {
            let a = usize::try_from(meta.i[i * cols + actor]).unwrap();
            assert_eq!(zo.f[i * 4] == 1.0, a == winner, "record {i}");
        }
    }
    let _ = std::fs::remove_dir_all(&dir);

    /// The same samples finished with lambda 1 (the outcome alone).
    struct Recorder2(Vec<ti4_mcts::selfplay::Sample>);
    impl Recorder2 {
        fn finish(&mut self, z: &[f32; 4], vp: &[f32], w: &mut ShardWriter) -> (usize, f64) {
            let mut r = ti4_mcts::selfplay::Recorder::new(0, 0, 0);
            r.samples = std::mem::take(&mut self.0);
            r.finish(z, vp, 1.0, w)
        }
    }
}

/// Regression (lane L8): a determinised root used to refuse a scoring option the game takes (the redealt secrets made a seat that the
/// status window had skipped scoreable; that copy's core asked that seat first). `determinize` now conditions the draw on the stop's
/// question: over the scoring questions of rule-bot games no determinised root refuses a candidate, and the agent's searches there never
/// fall back to the real position (the fallback stays as a counted safety net) nor fail an expansion.
#[test]
fn a_determinised_scoring_root_takes_every_candidate_and_never_falls_back() {
    use std::cell::RefCell;
    use std::rc::Rc;
    use ti4_engine_core::choice::Choice;
    use ti4_engine_search::agent::{Decision, RuleBotAgent, SeatAgent};
    use ti4_engine_search::chance::SearchRng;
    use ti4_engine_search::driver::play;
    use ti4_engine_search::{Position, determinize_report};
    use ti4_mcts::MctsAgent;
    use ti4_mcts_features::kind::{TreeKind, tree_kind_of};

    #[derive(Default)]
    struct Tally {
        scoring: u64,
        redrawn: u64,
        refused: u64,
        searched: u64,
        searched_errors: u64,
        fallbacks: u64,
    }
    struct Probe(RuleBotAgent, Rc<RefCell<Tally>>);
    impl SeatAgent for Probe {
        fn decide(&mut self, pos: &Position, choice: &Choice) -> Result<Decision, String> {
            if matches!(tree_kind_of(choice), Some(TreeKind::Score | TreeKind::Imperial)) && ti4_engine_search::advance::default_tree(pos, choice) {
                let (root, report) = determinize_report(pos, choice.actor, &mut SearchRng::at(pos.decisions() as u64, &[0x4c38]));
                let cands = ti4_mcts::canon::candidates(pos, choice, None);
                let refused = cands.iter().any(|c| choice.pick(*c).is_none_or(|p| root.fork_search().answer(p).is_err()));
                let mut t = self.1.borrow_mut();
                t.scoring += 1;
                t.redrawn += u64::from(report.redraws > 0);
                t.refused += u64::from(refused);
                if cands.len() > 1 {
                    t.searched += 1;
                    let mut agent = MctsAgent::new(Config { sims_full: 8, sims_fast: 8, ..Config::default() }, EvalSpec::RulePrior.build());
                    agent.search(pos, choice, cands, None)?;
                    t.searched_errors += agent.stats.errors;
                    t.fallbacks += agent.counts.undetermined;
                }
            }
            self.0.decide(pos, choice)
        }
    }
    let tally = Rc::new(RefCell::new(Tally::default()));
    for seed in 7000..7006u64 {
        let mut pos = start(&mcts_spec(seed)).unwrap();
        let mut agents: Vec<Box<dyn SeatAgent>> = (0..4).map(|_| Box::new(Probe(RuleBotAgent::seeing(), Rc::clone(&tally))) as Box<dyn SeatAgent>).collect();
        let ended = play(&mut pos, &mut agents, Limits::default(), false, |_, _| {});
        assert_eq!(ended.error, None, "seed {seed}");
    }
    let t = tally.borrow();
    eprintln!("scoring questions {}, drawn again {}, refused {}, searched {}, fallbacks {}", t.scoring, t.redrawn, t.refused, t.searched, t.fallbacks);
    assert!(t.scoring > 50 && t.searched > 0);
    assert_eq!(t.refused, 0, "a determinised scoring root refuses a candidate");
    assert_eq!(t.fallbacks, 0, "a search fell back to the real position");
    assert_eq!(t.searched_errors, 0, "a search on a scoring root failed an expansion");
}

/// Seat specs parse with their defaults (no Gumbel noise at evaluation, determinised roots) and refuse unknown keys.
#[test]
fn seat_specs_parse() {
    use ti4_mcts::seats::{NetCache, SeatSpec};
    let mut nets = NetCache::default();
    assert!(matches!(SeatSpec::parse("rule", &mut nets), Ok(SeatSpec::Rule)));
    let Ok(SeatSpec::Mcts(m)) = SeatSpec::parse("mcts:eval=uniform,sims=64/16,full=0.5,m=4", &mut nets) else { panic!("mcts spec") };
    assert_eq!((m.cfg.sims_full, m.cfg.sims_fast, m.cfg.max_considered), (64, 16, 4));
    assert!((m.cfg.full_fraction - 0.5).abs() < 1e-12 && m.cfg.gumbel_scale == 0.0 && !m.peek);
    assert!(matches!(m.eval, EvalSpec::Uniform));
    let Ok(SeatSpec::Mcts(m)) = SeatSpec::parse("mcts:sims=16,gumbel=1,peek=1", &mut nets) else { panic!("mcts spec") };
    assert_eq!((m.cfg.sims_full, m.cfg.sims_fast), (16, 16));
    assert!(m.peek && m.cfg.gumbel_scale == 1.0);
    assert!(m.cfg.round.is_none(), "the default search unless mode=round");
    let Ok(SeatSpec::Mcts(m)) = SeatSpec::parse("mcts:sims=8/2,mode=round,k=3,temp=0.25,leaf=policy,chance=6,minor=rule,horizon=none", &mut nets) else { panic!("round spec") };
    let r = m.cfg.round.expect("round mode");
    assert_eq!((r.k, r.chance_dice, r.leaf, r.minor, r.horizon), (3, 6, ti4_mcts::round::Leaf::Policy, ti4_mcts::round::Minor::Rule, ti4_mcts::round::Horizon::None));
    assert!((r.temp - 0.25).abs() < 1e-6);
    assert!(SeatSpec::parse("mcts:k=3", &mut nets).is_err(), "a round key without mode=round");
    assert!(SeatSpec::parse("mcts:mode=round,leaf=x", &mut nets).is_err());
    assert!(SeatSpec::parse("mcts:bogus=1", &mut nets).is_err());
    assert!(SeatSpec::parse("policy:x", &mut nets).is_err());
    assert!(SeatSpec::parse("mcts:net=/nonexistent.t4w", &mut nets).is_err());
}

/// The search never peeks (lane L8, C8's join note): every search root is `determinize(game, searching seat)`, called once per search
/// from the searching seat; the root shows that seat exactly what the game shows it (`seen_digest`), and its hidden decks differ from the
/// game's. The game still runs without an error.
#[test]
fn every_search_root_is_determinised_for_the_searching_seat() {
    use std::cell::RefCell;
    use std::rc::Rc;
    use ti4_engine_core::Seat;
    use ti4_engine_search::agent::{RuleBotAgent, SeatAgent};
    use ti4_engine_search::chance::SearchRng;
    use ti4_engine_search::driver::play;
    use ti4_engine_search::{Position, seen_digest};
    use ti4_mcts::MctsAgent;
    use ti4_mcts::agent::{Determinize, Hidden, Shared};

    #[derive(Default)]
    struct Tally {
        calls: u64,
        seats: Vec<u8>,
        view_kept: u64,
        hidden_differs: u64,
    }
    struct Spy(Rc<RefCell<Tally>>);
    impl Determinize for Spy {
        fn root(&mut self, pos: &Position, seat: Seat, rng: &mut SearchRng) -> Position {
            let root = Hidden.root(pos, seat, rng);
            let mut t = self.0.borrow_mut();
            t.calls += 1;
            t.seats.push(seat.0);
            t.view_kept += u64::from(seen_digest(&root.seen_for(seat)) == seen_digest(&pos.seen_for(seat)));
            t.hidden_differs += u64::from(root.state_hash() != pos.fork_search().state_hash());
            root
        }
    }
    let tally = Rc::new(RefCell::new(Tally::default()));
    let mut pos = start(&mcts_spec(6)).unwrap();
    let agent = MctsAgent::new(small(), EvalSpec::RulePrior.build()).with_determinizer(Box::new(Spy(Rc::clone(&tally))));
    let (shared, handle) = Shared::new(agent);
    let mut agents: Vec<Box<dyn SeatAgent>> = (0..4).map(|_| Box::new(RuleBotAgent::seeing()) as Box<dyn SeatAgent>).collect();
    agents[2] = Box::new(shared);
    let ended = play(&mut pos, &mut agents, Limits { max_steps: 1500, max_rounds: 30 }, true, |_, _| {});
    assert_eq!(ended.error, None);
    let t = tally.borrow();
    let searched = handle.borrow().counts.searched;
    assert!(searched > 10, "{searched}");
    assert_eq!(t.calls, searched, "one determinisation per search");
    assert!(t.seats.iter().all(|s| *s == 2), "a root determinised for another seat: {:?}", t.seats);
    assert_eq!(t.view_kept, t.calls, "a root that shows the seat something else");
    assert!(t.hidden_differs * 10 >= t.calls * 9, "the hidden decks were kept: {} of {}", t.hidden_differs, t.calls);
    eprintln!("determinised roots: {} searches, hidden state differs in {}", t.calls, t.hidden_differs);
}

/// The round-deep search (`mode=round`) at one seat, and at all four: whole games to the end, no engine error, no failed expansion;
/// searches of both kinds happen (round searches at the major questions, the default search at the moves); deterministic.
#[test]
fn round_mode_seats_play_whole_games_deterministically() {
    let round = Config { round: Some(ti4_mcts::round::RoundCfg::default()), max_considered: 2, ..small() };
    for (seed, seats) in [(21u64, vec![1u8]), (22, vec![0, 1, 2, 3])] {
        let r = play_game(seed, &seats, &round, &EvalSpec::RulePrior, Limits::default()).unwrap();
        assert_eq!(r.error, None, "seed {seed}");
        assert!(r.outcome.finished, "seed {seed}: {:?}", r.outcome);
        assert_eq!(r.stats.errors, 0, "seed {seed}: failed expansions: {:?}", r.stats);
        let major = r.stats.depth_by[0][0].sims + r.stats.depth_by[0][1].sims;
        let moves = r.stats.depth_by[1][0].sims + r.stats.depth_by[1][1].sims;
        assert!(major > 0 && moves > 0, "seed {seed}: round {major}, move {moves} simulations");
        assert!(r.stats.minor_answered > 0, "seed {seed}");
        eprintln!("round mode seed {seed} seats {seats:?}: {:?} in {:.1} s, {:?}; depth {}", r.outcome, r.secs, r.counts, r.stats.depth_json());
        let mut again = start(&mcts_spec(seed)).unwrap();
        replay(&mut again, &r.records).unwrap();
        assert_eq!(again.outcome(), r.outcome, "seed {seed}");
    }
    let limits = Limits { max_steps: 500, max_rounds: 30 };
    let a = play_game(23, &[0, 2], &round, &EvalSpec::RulePrior, limits).unwrap();
    let b = play_game(23, &[0, 2], &round, &EvalSpec::RulePrior, limits).unwrap();
    assert_eq!(a.error, None);
    assert_eq!(a.records, b.records, "round mode: the same seeds, another game");
    assert_eq!(a.stats.depth, b.stats.depth);
}
