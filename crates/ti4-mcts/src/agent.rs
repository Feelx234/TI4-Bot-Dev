//! [`MctsAgent`]: a seat that searches its tree decisions (`docs/MCTS_BOT_PLAN.md` 4.4) and lets the rule bot answer the rest.
//!
//! Per question of its seat:
//! * not a tree question (`default_tree`: a tree kind with 2+ legal answers, not an action card's): the rule bot with its view (the
//!   benchmark seat's answer: production, payments, the small asks);
//! * a tree question with one candidate after the activation filter and the canonical move order: that candidate;
//! * else a search: playout cap (`full_fraction` of the decisions with `sims_full`, the rest `sims_fast`; `Move` / `Closing` half),
//!   the root a `Mode::Search` copy of the game determinised for the searching seat by the [`Determinize`] hook ([`Hidden`] by
//!   default: the search never peeks at the unseen decks), the tree reused when the real line of play reached a node of the last tree.
//!
//! Tree reuse follows the game through [`SeatAgent::observe`] (the driver's `observe = true`): a decision equal to the cursor's question
//! (same question, same decision count) moves the cursor along the pick's edge, a roll of the cursor's chance request along its hit class;
//! any other decision or roll is one the tree played on past (delegated, single, sampled) and leaves the cursor. At the next own decision
//! the cursor must be that question with the same candidates; else the tree is dropped. Without observation the tree is never reused.

use std::cell::RefCell;
use std::rc::Rc;

use ti4_engine_core::Seat;
use ti4_engine_core::choice::Choice;
use ti4_engine_search::Position;
use ti4_engine_search::advance::default_tree;
use ti4_engine_search::agent::{Answer, Applied, Decision, RuleBotAgent, SeatAgent};
use ti4_engine_search::chance::{SearchRng, hits};
use ti4_mcts_features::kind::{TreeKind, tree_kind_of};

use crate::canon::{MoveKey, after_pick, candidates, is_move};
use crate::eval::Evaluator;
use crate::search::{Config, SearchResult, Searcher, Stats, new_root};
use crate::tree::{Body, NodeId, Tree, child_key};
use crate::value::SEATS;

/// The determinisation hook at the search root (lane C8, `docs/C8_RESUME.md`): the root of a search of `seat` is a `Mode::Search` copy of
/// the game with what `seat` has not seen drawn anew from the search's own stream. Called once per search, from the searching seat,
/// before anything is evaluated; a reused subtree is re-derived from this root.
pub trait Determinize {
    fn root(&mut self, pos: &Position, seat: Seat, rng: &mut SearchRng) -> Position;
}

/// The search never peeks (the default of [`MctsAgent::new`]): `ti4_engine_search::determinize` at every root (the unseen secret,
/// objective, agenda, relic and exploration decks reshuffled consistently with the seat's view; ~140 us per call).
#[derive(Debug, Clone, Copy, Default)]
pub struct Hidden;

impl Determinize for Hidden {
    fn root(&mut self, pos: &Position, seat: Seat, rng: &mut SearchRng) -> Position {
        ti4_engine_search::determinize(pos, seat, rng)
    }
}

/// Perfect information (the search sees the real decks): tests and A/B comparisons only.
#[derive(Debug, Clone, Copy, Default)]
pub struct PerfectInformation;

impl Determinize for PerfectInformation {
    fn root(&mut self, pos: &Position, _seat: Seat, _rng: &mut SearchRng) -> Position {
        pos.fork_search()
    }
}

/// Study knobs (docs/MCTS_DETERMINISATION_NOISE.md), read once from the environment; unset = the unchanged default behaviour.
///
/// A search has three random streams: (a) the root determinisation (hidden decks redrawn), (b) the chance rolls and rule-bot seeds inside
/// the tree (all derived from the root node key), (c) the Gumbel root noise. By default (a) and (c) are consecutive draws of one stream
/// `SearchRng::at(seed, [decision, actor, root])` and (b) is keyed by `seed ^ decision` too, so one seed changes all three together.
/// `TI4_NOISE_SPLIT=1` separates them: the base seed then drives nothing but the `full` draw, and `TI4_SALT_DET` / `TI4_SALT_GUMBEL` /
/// `TI4_SALT_CHANCE` (u64, default 0) each select one stream independently. `TI4_ORACLE=1` determinises with the real hidden state
/// ([`PerfectInformation`]: a cheat, for the study only).
#[derive(Debug, Clone, Copy)]
pub struct NoiseKnobs {
    pub split: bool,
    pub det: u64,
    pub gumbel: u64,
    pub chance: u64,
    pub oracle: bool,
}

pub fn noise_knobs() -> &'static NoiseKnobs {
    static K: std::sync::OnceLock<NoiseKnobs> = std::sync::OnceLock::new();
    K.get_or_init(|| {
        let g = |n: &str| std::env::var(n).ok().and_then(|v| v.parse::<u64>().ok()).unwrap_or(0);
        let mix = |x: u64| x.wrapping_mul(0x9e37_79b9_7f4a_7c15);
        NoiseKnobs { split: g("TI4_NOISE_SPLIT") != 0, det: mix(g("TI4_SALT_DET")), gumbel: mix(g("TI4_SALT_GUMBEL")), chance: mix(g("TI4_SALT_CHANCE")), oracle: g("TI4_ORACLE") != 0 }
    })
}

/// Counts of the agent's questions.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Counts {
    /// Answered by the rule bot (not tree questions).
    pub delegated: u64,
    /// Tree questions with one candidate.
    pub forced: u64,
    /// Searched (full ones among them).
    pub searched: u64,
    pub full: u64,
    /// Searches whose determinised root asked another question than the game (run on the real position instead).
    pub undetermined: u64,
    /// Tree questions the greedy chooser answered.
    pub greedy: u64,
    /// Searched questions per tree kind (`TreeKind::index`).
    pub by_kind: [u64; ti4_mcts_features::kind::TreeKind::ALL.len()],
    /// Fused searches (docs/MCTS_NEWKINDS.md) whose chosen pair had a follow-up, follow-ups answered from that pair, and pending
    /// follow-ups the real game did not ask as expected (then decided normally).
    pub fused_chosen: u64,
    pub fused_second: u64,
    pub fused_missed: u64,
    /// The follow-ups answered from a chosen pair, per class (`crate::fuse::FOLLOW_CLASSES`).
    pub fused_second_by: [u64; crate::fuse::FOLLOW_CLASSES.len()],
    /// K-averaged decisions (`kavg=`), and those whose searches disagreed on the root candidates (a fused root: the first search played).
    pub kavg: u64,
    pub kavg_mismatch: u64,
}

/// The search seat.
pub struct MctsAgent {
    pub cfg: Config,
    pub eval: Box<dyn Evaluator>,
    pub determinizer: Box<dyn Determinize>,
    /// The rule bot for the questions the agent does not search.
    pub fallback: RuleBotAgent,
    /// Search counters summed over the game.
    pub stats: Stats,
    pub counts: Counts,
    /// Keep every search's result (`records`): the root targets of the full searches are the training data of lane L8.
    pub record: bool,
    pub records: Vec<SearchResult>,
    /// The self-play recorder (lane L8): every search's root value, and the features + improved policy of the full searches.
    pub recorder: Option<crate::selfplay::Recorder>,
    /// The greedy chooser (`greedy=PATH` of the seat spec, docs/MCTS_GREEDY_VALUE.md): from its round on it answers the tree questions.
    pub greedy: Option<crate::greedy::Greedy>,
    /// `leaf=greedy`: the greedy net as the search's leaf value from round `from` on (the round-deep search of the major questions).
    pub gleaf: Option<crate::greedy::GreedyLeaf>,
    /// The last search's result.
    pub last: Option<SearchResult>,
    /// The first failed expansions' messages (at most 4; diagnostics).
    pub error_samples: Vec<String>,
    /// Lane speed-c's counters (`TI4_MCTS_SPEED=1`; `crate::speed`).
    pub speed: crate::speed::SpeedDiag,
    tree: Option<Tree>,
    cursor: Option<NodeId>,
    last_move: Option<(u8, MoveKey)>,
    /// The follow-up option of the pair a fused search chose (seat, option): the next question of that seat is answered with it.
    pending: Option<(u8, ti4_engine_core::choice::Opt)>,
    /// The decision count right after this seat declined the card question `Cards(PlayCard)` behind a reaction window's action-card slot:
    /// the window asked again at once is answered by the rule bot (the slot then the decline is no progress; searching the window again
    /// looped the game forever: docs/MCTS_TOKENSPLIT.md, "Window loop").
    play_declined: Option<usize>,
}

impl MctsAgent {
    #[must_use]
    pub fn new(cfg: Config, eval: Box<dyn Evaluator>) -> Self {
        Self {
            cfg,
            eval,
            determinizer: Box::new(Hidden),
            fallback: RuleBotAgent::seeing(),
            stats: Stats::default(),
            counts: Counts::default(),
            record: false,
            records: Vec::new(),
            recorder: None,
            greedy: None,
            gleaf: None,
            last: None,
            error_samples: Vec::new(),
            speed: crate::speed::SpeedDiag::default(),
            tree: None,
            cursor: None,
            last_move: None,
            pending: None,
            play_declined: None,
        }
    }

    /// The same with a determinisation hook.
    #[must_use]
    pub fn with_determinizer(mut self, d: Box<dyn Determinize>) -> Self {
        self.determinizer = d;
        self
    }

    /// The tree kept for reuse (nodes, positions held), if any.
    #[must_use]
    pub fn kept_tree(&self) -> Option<(usize, usize)> {
        self.tree.as_ref().map(|t| (t.len(), t.positions()))
    }

    /// Drop the kept tree.
    pub fn clear_tree(&mut self) {
        self.tree = None;
        self.cursor = None;
    }

    /// The reusable subtree for this question, if the cursor stands at it.
    fn reusable(&mut self, pos: &Position, choice: &Choice, cands: &[usize], lm: Option<(u8, MoveKey)>) -> Option<Tree> {
        let (tree, cur) = (self.tree.take()?, self.cursor.take()?);
        if !self.cfg.reuse {
            return None;
        }
        let node = tree.node(cur);
        let d = node.dec()?;
        if d.choice != *choice || node.decisions != pos.decisions() || d.cands != cands || d.last_move != lm {
            return None;
        }
        let sub = tree.subtree(cur);
        (sub.len() <= self.cfg.max_reuse_nodes).then_some(sub)
    }

    /// Search the tree question `choice` at `pos` (2+ candidates).
    ///
    /// # Errors
    /// The evaluator's error at the root, or a root that asks nothing.
    pub fn search(&mut self, pos: &Position, choice: &Choice, cands: Vec<usize>, lm: Option<(u8, MoveKey)>) -> Result<SearchResult, String> {
        let actor = choice.actor.0;
        let kind = tree_kind_of(choice).ok_or("no tree kind")?;
        let decisions = pos.decisions() as u64;
        let mut rng = SearchRng::at(self.cfg.seed, &[decisions, u64::from(actor), 0x726f_6f74]);
        let full = crate::gumbel::uniform(&mut rng) < self.cfg.full_fraction;
        let round_now = pos.round();
        let max_vp = pos.vp().iter().copied().max().unwrap_or(0);
        let budget = self.cfg.budget_at(kind, full, round_now, max_vp >= 7);
        // K-averaged search (`kavg=K`; default off): the default search only (no round mode, no fake-opponent root).
        if let Some(k) = self.cfg.kavg_for(kind)
            && self.cfg.round.is_none()
            && !(self.cfg.fakeopp.is_some() && pos.phase_ix() == 1)
        {
            return self.search_averaged(pos, choice, &cands, lm, full, budget, k);
        }
        let knobs = noise_knobs();
        let mut root_pos = if knobs.oracle {
            PerfectInformation.root(pos, choice.actor, &mut rng)
        } else if knobs.split {
            let mut det_rng = SearchRng::at(self.cfg.seed ^ knobs.det, &[decisions, u64::from(actor), 0x6465_7465]);
            self.determinizer.root(pos, choice.actor, &mut det_rng)
        } else {
            self.determinizer.root(pos, choice.actor, &mut rng)
        };
        if knobs.split {
            rng = SearchRng::at(self.cfg.seed ^ knobs.gumbel, &[decisions, u64::from(actor), 0x6775_6d62]);
        }
        // A safety net: a determinised scoring question once refused options the game takes (about 2 searches per self-play game:
        // the redealt secrets made a seat the status window had skipped scoreable). Fixed in `determinize` (the draw is conditioned on
        // the stop's question, docs/L8_2_RESUME.md); still checked here on the candidates' picks and counted (`Counts::undetermined`).
        let refused = matches!(kind, TreeKind::Score | TreeKind::Imperial)
            && cands.iter().any(|c| choice.pick(*c).is_none_or(|p| root_pos.fork_search().answer(p).is_err()));
        if refused || root_pos.choice() != Some(choice) {
            // The determinised copy asks another question (seen: the options of a scoring question; a C8 gap): this search runs on
            // the real position instead (counted; the first ones are kept as samples).
            self.counts.undetermined += 1;
            if self.error_samples.len() < 4 {
                let other = root_pos.choice().map(|c| c.opts.as_slice().len());
                self.error_samples.push(format!("decision {decisions} seat {actor}: the determinised root asks another question or refuses a candidate ({kind:?}, {} options, determinised {other:?}, refused {refused})", choice.opts.as_slice().len()));
            }
            root_pos = pos.fork_search();
        }
        root_pos.trim_ledger();
        let diag = crate::speed::on();
        if diag {
            crate::speed::begin_search();
        }
        let shadows = crate::speed::shadow_budgets();
        self.speed.seen += 1;
        let shadow_pos = (!shadows.is_empty() && self.cfg.round.is_none() && self.cfg.fakeopp.is_none() && (self.speed.seen - 1) % crate::speed::shadow_every() == 0).then(|| root_pos.fork_search());
        let mut stats = Stats::default();
        // Round mode: a major question gets the round-deep search (a fresh tree; round trees are not kept); a minor one (a `Move`) the
        // default search as before.
        let round = self.cfg.round.filter(|_| crate::round::is_major(kind));
        let mut cfg = if self.cfg.round.is_some() && round.is_none() { Config { round: None, ..self.cfg.clone() } } else { self.cfg.clone() };
        // The fake-opponent round search (`crate::fakeopp`): action-phase roots only, a fresh tree (never kept: its lines are a fake world).
        let fake = cfg.fakeopp.is_some() && pos.phase_ix() == 1;
        if fake {
            root_pos.fake_begin(actor);
            root_pos.fake_book_mut().turn_horizon = cfg.fakeopp.is_some_and(|f| f.horizon == crate::fakeopp::Horizon::Turn);
            root_pos.fake_book_mut().real_opp = cfg.fakeopp.is_some_and(|f| f.real_opp);
        } else {
            cfg.fakeopp = None;
        }
        let keep = cfg.reuse && round.is_none() && !fake;
        let reused = if round.is_none() && !fake { self.reusable(pos, choice, &cands, lm) } else {
            self.clear_tree();
            None
        };
        let use_g = round.is_some() && self.greedy.as_ref().is_some_and(|g| pos.round() >= g.spec.from_round);
        if use_g && let Some(g) = self.gleaf.as_mut() {
            g.begin_search(&root_pos);
        }
        let ev: &mut dyn Evaluator = match self.gleaf.as_mut() {
            Some(g) if use_g => g,
            _ => self.eval.as_mut(),
        };
        let reused_n = reused.as_ref().map(|t| t.node(t.root).n);
        let fresh_key = child_key(self.cfg.seed ^ if knobs.split { knobs.chance } else { 0 } ^ decisions.wrapping_mul(0x2545_f491_4f6c_dd1d), usize::from(actor), 3);
        let tree = match reused {
            Some(mut t) => {
                stats.reused += 1;
                stats.reused_nodes += t.len() as u64;
                let root = t.root;
                t.node_mut(root).pos = Some(root_pos);
                t
            }
            None => new_root(root_pos, cands.clone(), lm, fresh_key, ev, &mut stats)?,
        };
        // The sharp-prior shortcut (`ptop`, default off).
        let budget = match tree.node(tree.root).dec() {
            Some(d) if cfg.ptop > 0.0 && crate::gumbel::softmax(&d.logits).iter().copied().fold(0.0f32, f32::max) >= cfg.ptop => budget.min(cfg.ptopn),
            _ => budget,
        };
        let rng_shadow = shadow_pos.as_ref().map(|_| rng.clone());
        let mut s = Searcher::new(&cfg, ev, tree);
        s.stats = stats;
        let result = s.run(budget, &mut rng, full)?;
        let first_error = s.first_error.take();
        let tree = s.tree;
        if let (Some(sp), Some(rng0)) = (shadow_pos, rng_shadow) {
            // Fresh-tree searches of the same root per shadow budget (recorded only; nothing of the agent changes).
            crate::speed::pause(true);
            let mut lines = Vec::new();
            for &(f, fa) in &shadows {
                let scfg = Config { sims_full: f, sims_fast: fa, kind_sims: Vec::new(), ptop: 0.0, ..cfg.clone() };
                let b = scfg.budget(kind, full);
                let mut st = Stats::default();
                let Ok(t) = new_root(sp.fork_search(), cands.clone(), lm, fresh_key, ev, &mut st) else { break };
                let mut ss = Searcher::new(&scfg, ev, t);
                let Ok(r) = ss.run(b, &mut rng0.clone(), full) else { break };
                lines.push(crate::speed::RootLine::of(&r));
            }
            crate::speed::pause(false);
            let top = crate::speed::argmax(&result.prior);
            self.speed.shadow.push(crate::speed::ShadowRow { kind: u8::try_from(kind.index()).unwrap_or(0), full, round: round_now, max_vp, top_prior: top, prior_max_pm: (result.prior.get(top).copied().unwrap_or(0.0) * 1000.0).round() as u16, reused: reused_n.is_some(), real: crate::speed::RootLine::of(&result), shadow: lines });
        }
        if diag {
            self.speed.note(kind, full, round_now, &result, reused_n);
        }
        if let Some(e) = first_error
            && self.error_samples.len() < 4
        {
            self.error_samples.push(format!("decision {decisions} seat {actor}: {e}"));
        }
        self.stats.add(&result.stats);
        self.counts.searched += 1;
        self.counts.by_kind[kind.index()] += 1;
        self.counts.full += u64::from(full);
        // A fused root's tree is not kept: its children are behind two answers (the cursor follows one at a time).
        if keep && result.fused.is_none() {
            self.cursor = Some(tree.root);
            self.tree = Some(tree);
        }
        if self.record {
            self.records.push(result.clone());
        }
        if let Some(rec) = self.recorder.as_mut() {
            rec.note(pos, choice, &result);
        }
        self.last = Some(result.clone());
        Ok(result)
    }
}

impl MctsAgent {
    /// The K-averaged search of a decision (`kavg=K`, [`crate::kavg`]): K fresh-tree searches, search `j` seeded by
    /// `kavg::sub_seed(cfg.seed, j)` (its determinisation, Gumbel and chance streams derived from it exactly as the single search derives
    /// them from `cfg.seed`; the `full` draw and the budget are the single search's), each with `Config::kavg_budget(budget, K)`
    /// simulations; their results averaged. No tree is kept (every search is independent; the next decision starts fresh).
    #[allow(clippy::too_many_arguments)]
    fn search_averaged(&mut self, pos: &Position, choice: &Choice, cands: &[usize], lm: Option<(u8, MoveKey)>, full: bool, budget: usize, k: usize) -> Result<SearchResult, String> {
        let actor = choice.actor.0;
        let kind = tree_kind_of(choice).ok_or("no tree kind")?;
        let decisions = pos.decisions() as u64;
        let per = self.cfg.kavg_budget(budget, k);
        self.clear_tree();
        let cfg = Config { fakeopp: None, ..self.cfg.clone() };
        let mut results = Vec::with_capacity(k);
        for j in 0..k {
            let seed = crate::kavg::sub_seed(self.cfg.seed, j);
            let mut rng = SearchRng::at(seed, &[decisions, u64::from(actor), 0x726f_6f74]);
            // The place of the single search's `full` draw (the stream then goes on as there).
            let _ = crate::gumbel::uniform(&mut rng);
            let mut root_pos = self.determinizer.root(pos, choice.actor, &mut rng);
            let refused = matches!(kind, TreeKind::Score | TreeKind::Imperial)
                && cands.iter().any(|c| choice.pick(*c).is_none_or(|p| root_pos.fork_search().answer(p).is_err()));
            if refused || root_pos.choice() != Some(choice) {
                self.counts.undetermined += 1;
                if self.error_samples.len() < 4 {
                    self.error_samples.push(format!("decision {decisions} seat {actor}: kavg search {j}: the determinised root asks another question or refuses a candidate ({kind:?})"));
                }
                root_pos = pos.fork_search();
            }
            root_pos.trim_ledger();
            let mut stats = Stats::default();
            let key = child_key(seed ^ decisions.wrapping_mul(0x2545_f491_4f6c_dd1d), usize::from(actor), 3);
            let tree = new_root(root_pos, cands.to_vec(), lm, key, self.eval.as_mut(), &mut stats)?;
            let b = match tree.node(tree.root).dec() {
                Some(d) if cfg.ptop > 0.0 && crate::gumbel::softmax(&d.logits).iter().copied().fold(0.0f32, f32::max) >= cfg.ptop => per.min(cfg.ptopn),
                _ => per,
            };
            let mut s = Searcher::new(&cfg, self.eval.as_mut(), tree);
            s.stats = stats;
            let r = s.run(b, &mut rng, full)?;
            if let Some(e) = s.first_error.take()
                && self.error_samples.len() < 4
            {
                self.error_samples.push(format!("decision {decisions} seat {actor}: {e}"));
            }
            results.push(r);
        }
        let mut pick_rng = SearchRng::at(self.cfg.seed, &[decisions, u64::from(actor), 0x6b61_7667]);
        let (result, mismatch) = crate::kavg::average(results, choice, &mut pick_rng, self.cfg.gumbel_scale, self.cfg.kavg_argmax)?;
        self.counts.kavg += 1;
        self.counts.kavg_mismatch += u64::from(mismatch);
        self.stats.add(&result.stats);
        self.counts.searched += 1;
        self.counts.by_kind[kind.index()] += 1;
        self.counts.full += u64::from(full);
        if self.record {
            self.records.push(result.clone());
        }
        if let Some(rec) = self.recorder.as_mut() {
            rec.note(pos, choice, &result);
        }
        self.last = Some(result.clone());
        Ok(result)
    }
}

/// Whether `answer` to `choice` is its decline.
fn declines(choice: &Choice, answer: &Answer) -> bool {
    use ti4_engine_core::choice::{Opt, Pick};
    match answer {
        Answer::Pick(Pick::Opt(o)) => o.is_decline(),
        Answer::Index(i) => choice.opts.as_slice().get(*i).is_some_and(Opt::is_decline),
        Answer::Id(id) => id == "decline",
        Answer::Pick(_) => false,
    }
}

impl SeatAgent for MctsAgent {
    fn decide(&mut self, pos: &Position, choice: &Choice) -> Result<Decision, String> {
        let d = self.decide_inner(pos, choice)?;
        // The own-seat split rule (docs/MCTS_OWNSEAT.md, default on): only which answer this seat gives, never the rules.
        Ok(if self.cfg.own_split { crate::diversity::own_split(pos, choice, d) } else { d })
    }

    fn observe(&mut self, pos: &Position, applied: &Applied) {
        self.observe_inner(pos, applied);
    }
}

impl MctsAgent {
    fn decide_inner(&mut self, pos: &Position, choice: &Choice) -> Result<Decision, String> {
        // The tree kinds of this seat's net, the new ones at its own questions only (docs/MCTS_NEWKINDS.md); everything below (the
        // search, the encoders' notion of a tree question, the recorder) sees this scope.
        let _scope = ti4_mcts_features::kind::scope(self.cfg.kinds, Some(choice.actor.0));
        // The follow-up of a fused pair: answered with the pair's second option when the game asks it (docs/MCTS_NEWKINDS.md).
        if let Some((seat, opt)) = self.pending.take() {
            if seat == choice.actor.0
                && let Some(pick) = choice.opts.iter().position(|o| *o == opt).and_then(|j| choice.pick(j))
            {
                self.counts.fused_second += 1;
                self.counts.fused_second_by[crate::fuse::follow_index(choice)] += 1;
                return Ok(Answer::Pick(pick).into());
            }
            self.counts.fused_missed += 1;
        }
        if pos.table().seats.len() != SEATS {
            return Err(format!("the MCTS agent plays {SEATS}-seat tables, this one has {}", pos.table().seats.len()));
        }
        let replayed_window = self.play_declined.take() == Some(pos.decisions()) && tree_kind_of(choice) == Some(ti4_mcts_features::kind::TreeKind::Window);
        if replayed_window || !default_tree(pos, choice) || tree_kind_of(choice).is_some_and(|k| self.cfg.rule_kinds & (1 << k.index()) != 0) {
            self.counts.delegated += 1;
            let d = self.fallback.decide(pos, choice)?;
            if matches!(choice.ask, ti4_engine_core::choice::Ask::Cards(ti4_engine_core::choice::cards::Ask::PlayCard { .. })) && declines(choice, &d.answer) {
                self.play_declined = Some(pos.decisions() + 1);
            }
            return Ok(d);
        }
        let actor = choice.actor.0;
        let lm = self.last_move.filter(|(s, _)| is_move(choice) && *s == actor);
        let leaf_search = self.gleaf.is_some() && tree_kind_of(choice).is_some_and(crate::round::is_major);
        let skip_greedy = leaf_search && self.greedy.as_ref().is_some_and(|g| pos.round() >= g.spec.from_round);
        if let Some(g) = self.greedy.as_mut().filter(|_| !skip_greedy) {
            if pos.round() >= g.spec.from_round {
                if let Some(option) = g.choose(pos, choice, lm) {
                    self.counts.greedy += 1;
                    if g.spec.diag {
                        let cands = candidates(pos, choice, lm);
                        if cands.len() > 1 {
                            let rule = self.fallback.pick(pos).ok().map(|(i, _, _, _)| i);
                            // The search of this seat (a copy of the agent's search; its tree is not kept).
                            let searched = self.search(pos, choice, cands, lm).ok().map(|r| r.option);
                            self.tree = None;
                            self.cursor = None;
                            if let Some(g) = self.greedy.as_mut() {
                                g.stats.diag_n += 1;
                                g.stats.diag_rule += u64::from(rule == Some(option));
                                g.stats.diag_search += u64::from(searched == Some(option));
                                g.stats.diag_rule_search += u64::from(searched.is_some() && searched == rule);
                            }
                        }
                    }
                    self.tree = None;
                    self.cursor = None;
                    let pick = choice.pick(option).ok_or("the chosen option has no pick")?;
                    self.last_move = after_pick(choice, choice.opts.as_slice().get(option));
                    return Ok(Answer::Pick(pick).into());
                }
            } else if g.spec.early_rule {
                self.counts.delegated += 1;
                self.last_move = None;
                return self.fallback.decide(pos, choice);
            }
        }
        let cands = crate::waste::candidates(pos, choice, candidates(pos, choice, lm), &self.cfg.waste, choice.actor.0, true);
        let option = if cands.len() == 1 {
            self.counts.forced += 1;
            self.tree = None;
            self.cursor = None;
            cands[0]
        } else {
            let r = self.search(pos, choice, cands, lm)?;
            if let Some((_, opt)) = r.second {
                self.pending = Some((actor, opt));
                self.counts.fused_chosen += 1;
            }
            r.option
        };
        let pick = choice.pick(option).ok_or("the chosen option has no pick")?;
        self.last_move = after_pick(choice, choice.opts.as_slice().get(option));
        Ok(Answer::Pick(pick).into())
    }

    fn observe_inner(&mut self, pos: &Position, applied: &Applied) {
        let _scope = ti4_mcts_features::kind::scope(self.cfg.kinds, None);
        match applied {
            Applied::Decision { seat, choice, .. } if tree_kind_of(choice).is_some() && self.last_move.is_some_and(|(s, _)| s != *seat) => {
                self.last_move = None;
            }
            _ => {}
        }
        let (Some(tree), Some(cur)) = (&self.tree, self.cursor) else { return };
        let node = tree.node(cur);
        let next = match (&node.body, applied) {
            // A fused node's children are behind two answers: the kept tree is dropped.
            (Body::Decision(d), Applied::Decision { .. }) if d.fused.is_some() => Some(None),
            (Body::Decision(d), Applied::Decision { choice, pick, .. }) if d.choice == **choice && node.decisions + 1 == pos.decisions() => {
                Some(pick.and_then(|p| d.picks.iter().position(|x| *x == p)).and_then(|slot| d.children[slot]))
            }
            (Body::Chance(c), Applied::Chance { request, faces }) if c.req == *request => {
                Some(hits(request, faces).and_then(|h| c.class_of_hits.get(h).copied()).and_then(|slot| c.children[slot]))
            }
            _ => None,
        };
        if let Some(next) = next {
            self.cursor = next;
            if next.is_none() {
                self.tree = None;
            }
        }
    }
}

/// A seat agent shared with its caller (the driver owns a `Box<dyn SeatAgent>`; the caller keeps a handle to read the counters after
/// the game).
pub struct Shared<A>(pub Rc<RefCell<A>>);

impl<A> Shared<A> {
    /// The seat for the driver and the caller's handle.
    #[must_use]
    pub fn new(agent: A) -> (Self, Rc<RefCell<A>>) {
        let rc = Rc::new(RefCell::new(agent));
        (Self(Rc::clone(&rc)), rc)
    }
}

impl<A: SeatAgent> SeatAgent for Shared<A> {
    fn decide(&mut self, pos: &Position, choice: &Choice) -> Result<Decision, String> {
        self.0.borrow_mut().decide(pos, choice)
    }

    fn observe(&mut self, pos: &Position, applied: &Applied) {
        self.0.borrow_mut().observe(pos, applied);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ti4_engine_core::choice::{cards, Ask, Opt, Pick};
    use ti4_engine_search::{mcts_spec, start, Node};

    /// The window-loop guard (docs/MCTS_TOKENSPLIT.md, "Window loop") reads the rule bot's answer to the card question behind a window's
    /// action-card slot: its decline in every answer form, and no card play, is a decline.
    #[test]
    fn the_card_question_decline_is_recognised_in_every_answer_form() {
        let mut seen = 0;
        for seed in 1u64..=6 {
            let mut pos = start(&mcts_spec(seed)).unwrap();
            let mut bot = RuleBotAgent::seeing();
            while let Node::Decide(choice) = pos.node() {
                let choice = choice.clone();
                if matches!(choice.ask, Ask::Cards(cards::Ask::PlayCard { .. })) {
                    let at = choice.opts.iter().position(Opt::is_decline).expect("the card question has a decline");
                    assert!(declines(&choice, &Answer::Index(at)) && declines(&choice, &Answer::Id("decline".into())) && declines(&choice, &Answer::Pick(Pick::Opt(Opt::Decline))));
                    for (i, o) in choice.opts.iter().enumerate().filter(|(_, o)| !o.is_decline()) {
                        assert!(!declines(&choice, &Answer::Index(i)) && !declines(&choice, &Answer::Pick(Pick::Opt(*o))));
                    }
                    seen += 1;
                }
                let d = bot.decide(&pos, &choice).unwrap();
                pos.apply(d).unwrap();
            }
        }
        assert!(seen > 0, "the games reach a card question");
    }
}
