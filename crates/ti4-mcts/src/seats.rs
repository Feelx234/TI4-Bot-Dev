//! Seat specs and whole games with any mix of seats (lane L8): the evaluation harness (`mcts_eval` with `mcts:` agents) and the
//! self-play generator (`mcts_selfplay`) play through here.
//!
//! A spec is `rule` (the rule bot with its view, the benchmark seat) or
//! `mcts:KEY=VALUE,...` with the keys
//!
//! | key | value | default |
//! |---|---|---|
//! | `net` | a `.t4w` file: the [`crate::eval::NetEvaluator`] | (or `eval`) |
//! | `eval` | any [`EvalSpec`] text (`uniform`, `rule`, `rule-flat`, `rollout:H`, `net:PATH`, `rule-net:PATH`, `flat-net:PATH`) | `rule` |
//! | `pw` | the rule bot's prior mass of `eval=rule-net:PATH` (after it) | `0.6` |
//! | `sims` | `FULL/FAST` simulations (playout cap), or one number for both | `32/8` |
//! | `full` | the fraction of full searches | `0.25` |
//! | `gumbel` | the root's Gumbel scale (0 at evaluation, 1 at self-play) | `0` |
//! | `m` | root candidates considered | `8` |
//! | `seed` | the search seed (mixed with the game seed and the seat) | `Config::default` |
//! | `peek` | `1`: perfect information (tests only); `0`: determinised roots | `0` |
//! | `reuse` | `0`/`1` tree reuse | `1` |
//! | `greedy` | a `.t4w` with the greedy head: from round `from` the tree questions are answered by the greedy chooser ([`crate::greedy`]); earlier rounds by this seat's search (`early=rule`: the rule bot) | off |
//! | `from` | the first greedy round | `2` |
//! | `early` | `search` or `rule` (rounds before `from`) | `search` |
//! | `crit` | `mean` (mine minus the rivals' mean), `max`, `own` | `mean` |
//! | `top` | the expected-gain value of the top class (5 or more) | `5.5` |
//! | `maxc` | candidates evaluated at most (0: all) | `0` |
//! | `dice` | samples of the dice before an afterstate | `1` |
//! | `winnet`, `winw` | hook of the later hybrid: a win net and its weight in gain points | off |
//! | `leaf` | `greedy` (stage 2): the major questions are searched round-deep (`mode=round`) with the greedy net as the leaf value (gain differential), from round `from`; needs `greedy=`; priors from `net=` or uniform | off |
//! | `endbonus` | gain points added to the winner of a game that ends inside the searched round | `2` |
//! | `crit` extra values `sum` (mine - sum of rivals) and `soft` (softmax share, temperature `ctemp`); `winw` > 0 with `leaf=greedy` mixes the seat's own net's win head into the leaf: `winw*(p-1/4)/wscale + (1-winw)*score/gscale` (defaults wscale 0.26, gscale by criterion: mean 0.61, max 0.79, sum 1.8, soft 0.11, totmax 2.75) | off |
//! | `jointwin` | `1`: the hybrid reads the win head of the greedy net itself (one forward pass); `hrounds=N`: the horizon in rounds (leaf and round search; head 2 of a triple net counts the next round) | `0`, `1` |
//! | `diag` | `1`: at every greedy decision also ask the rule bot and this seat's search; count the agreements (slow) | `0` |
//! | `mode` | `round`: the round-deep search ([`crate::round`]; its keys `k`, `c`, `temp`, `horizon`, `leaf`, `minor`, `chance` follow) | `default` |
//!
//! Nets are loaded once per path ([`NetCache`]) and shared between the seats and the worker threads.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Instant;

use ti4_engine_search::agent::{RuleBotAgent, SeatAgent};
use ti4_engine_search::driver::{Limits, play};
use ti4_engine_search::{Outcome, mcts_spec, start};
use ti4_mcts_net::Net;

use crate::agent::{Counts, MctsAgent, PerfectInformation, Shared};
use crate::eval::NetEvaluator;
use crate::play::EvalSpec;
use crate::search::{Config, Stats};
use crate::selfplay::Recorder;

/// The rule bot version the tables play (0: not set, the thread's tuning as it is, i.e. the shipped version). [`play_table`] installs its
/// tuning on the calling thread before every game: the rule-bot seats, the agents' delegated questions and the rule bot inside the search
/// all answer with it.
static BOT_VERSION: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// The `no_support_trade` knob of the rule bot for every later [`play_table`] (greedy lane: no Support for the Throne changes hands).
static NO_SUPPORT_TRADE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Set the harness-wide `no_support_trade` knob (`--no-support-trade` of the binaries).
pub fn set_no_support_trade(on: bool) {
    NO_SUPPORT_TRADE.store(on, std::sync::atomic::Ordering::SeqCst);
}

/// Install the harness's rule-bot tuning (the chosen version, the `no_support_trade` knob) on the calling thread; [`play_table`] does it
/// before every game, other game loops call it themselves.
pub fn install_tuning() {
    let no_support = NO_SUPPORT_TRADE.load(std::sync::atomic::Ordering::SeqCst);
    if BOT_VERSION.load(std::sync::atomic::Ordering::SeqCst) != 0 || no_support {
        ti4_rule_bot::tuning::set(ti4_rule_bot::tuning::Tuning { no_support_trade: no_support, ..ti4_rule_bot::tuning::for_version(bot_version()) });
    }
}

/// Choose the rule bot version of every later [`play_table`]: a shipped version (1 to `MAX_BOT_VERSION`) or the staging table 7
/// (`docs/BOT_XXCHA.md`).
///
/// # Errors
/// Any other number.
pub fn set_bot_version(version: u32) -> Result<(), String> {
    if !(1..=ti4_rule_bot::tuning::MAX_BOT_VERSION).contains(&version) && version != 7 {
        return Err(format!("bot version {version}: 1 to {} or the staging 7", ti4_rule_bot::tuning::MAX_BOT_VERSION));
    }
    BOT_VERSION.store(version, std::sync::atomic::Ordering::SeqCst);
    Ok(())
}

/// The rule bot version the tables play (the shipped one unless [`set_bot_version`] chose another).
#[must_use]
pub fn bot_version() -> u32 {
    match BOT_VERSION.load(std::sync::atomic::Ordering::SeqCst) {
        0 => ti4_rule_bot::tuning::BOT_VERSION,
        v => v,
    }
}

/// `--bot-version N` of a binary's arguments: installs it ([`set_bot_version`]) and returns the version played.
///
/// # Errors
/// A value that is not a known version.
pub fn bot_version_from_args(args: &[String]) -> Result<u32, String> {
    if let Some(text) = args.iter().position(|a| a == "--bot-version").and_then(|i| args.get(i + 1)) {
        set_bot_version(text.parse().map_err(|_| format!("--bot-version {text}: not a number"))?)?;
    }
    Ok(bot_version())
}

/// A cache of loaded nets by path.
#[derive(Default)]
pub struct NetCache(BTreeMap<String, Arc<Net>>);

impl NetCache {
    /// # Errors
    /// Weights that do not load or do not fit.
    pub fn get(&mut self, path: &str) -> Result<Arc<Net>, String> {
        if let Some(n) = self.0.get(path) {
            return Ok(Arc::clone(n));
        }
        let net = Arc::new(NetEvaluator::load(std::path::Path::new(path))?);
        self.0.insert(path.to_owned(), Arc::clone(&net));
        Ok(net)
    }
}

/// An MCTS seat's settings.
#[derive(Debug, Clone)]
pub struct MctsSpec {
    pub cfg: Config,
    pub eval: EvalSpec,
    pub peek: bool,
    pub greedy: Option<crate::greedy::GreedySpec>,
}

/// Who plays a seat.
#[derive(Debug, Clone)]
pub enum SeatSpec {
    Rule,
    Mcts(Box<MctsSpec>),
}

impl SeatSpec {
    /// Parse a spec (see the module doc).
    ///
    /// # Errors
    /// An unknown name or key, a bad value, weights that do not load.
    pub fn parse(text: &str, nets: &mut NetCache) -> Result<Self, String> {
        if text == "rule" {
            return Ok(Self::Rule);
        }
        let Some(rest) = text.strip_prefix("mcts:").or_else(|| (text == "mcts").then_some("")) else {
            return Err(format!("seat {text}: want rule or mcts:KEY=VALUE,..."));
        };
        let mut cfg = Config { gumbel_scale: 0.0, ..Config::default() };
        let mut eval = None;
        let mut peek = false;
        let (mut jointwin, mut hr) = (false, 1u32);
        let (mut diag, mut gleaf, mut endb, mut ctemp, mut wscale, mut gscale) = (false, false, 2.0f32, 1.0f32, 0.26f32, 0.0f32);
        let (mut greedy_net, mut from, mut early_rule, mut crit, mut top, mut maxc, mut dice, mut winnet, mut winw) = (None, 2u32, false, crate::greedy::Criterion::Mean, 5.5f32, 0usize, 1usize, None, 0.0f32);
        for part in rest.split(',').filter(|p| !p.is_empty()) {
            let (k, v) = part.split_once('=').ok_or_else(|| format!("seat {text}: {part} is not KEY=VALUE"))?;
            let bad = |e: &dyn std::fmt::Display| format!("seat {text}: {k}={v}: {e}");
            match k {
                "net" => eval = Some(EvalSpec::Net(nets.get(v)?)),
                "eval" => {
                    eval = Some(if let Some(path) = v.strip_prefix("net:") {
                        EvalSpec::Net(nets.get(path)?)
                    } else if let Some(path) = v.strip_prefix("rule-net:") {
                        EvalSpec::NetValue { net: nets.get(path)?, rule_weight: Some(crate::eval::RuleBotPrior::default().weight) }
                    } else if let Some(path) = v.strip_prefix("flat-net:") {
                        EvalSpec::NetValue { net: nets.get(path)?, rule_weight: None }
                    } else {
                        EvalSpec::parse(v)?
                    });
                }
                "pw" => {
                    let w: f32 = v.parse().map_err(|e| bad(&e))?;
                    match &mut eval {
                        Some(EvalSpec::NetValue { rule_weight: Some(rw), .. }) => *rw = w,
                        _ => return Err(format!("seat {text}: pw needs eval=rule-net:PATH first")),
                    }
                }
                "sims" => {
                    let (f, s) = v.split_once('/').unwrap_or((v, v));
                    cfg.sims_full = f.parse().map_err(|e| bad(&e))?;
                    cfg.sims_fast = s.parse().map_err(|e| bad(&e))?;
                }
                "full" => cfg.full_fraction = v.parse().map_err(|e| bad(&e))?,
                "gumbel" => cfg.gumbel_scale = v.parse().map_err(|e| bad(&e))?,
                "m" => cfg.max_considered = v.parse().map_err(|e| bad(&e))?,
                "seed" => cfg.seed = v.parse().map_err(|e| bad(&e))?,
                "peek" => peek = v == "1",
                "greedy" => greedy_net = Some(nets.get(v)?),
                "from" => from = v.parse().map_err(|e| bad(&e))?,
                "early" => early_rule = v == "rule",
                "crit" => {
                    crit = match v {
                        "mean" => crate::greedy::Criterion::Mean,
                        "max" => crate::greedy::Criterion::Max,
                        "own" => crate::greedy::Criterion::Own,
                        "sum" => crate::greedy::Criterion::Sum,
                        "soft" => crate::greedy::Criterion::Soft,
                        "totmax" => crate::greedy::Criterion::TotMax,
                        _ => return Err(format!("seat {text}: crit={v}: want mean, max or own")),
                    }
                }
                "top" => top = v.parse().map_err(|e| bad(&e))?,
                "maxc" => maxc = v.parse().map_err(|e| bad(&e))?,
                "dice" => dice = v.parse().map_err(|e| bad(&e))?,
                "winnet" => winnet = Some(nets.get(v)?),
                "diag" => diag = v == "1",
                "jointwin" => jointwin = v == "1",
                "hrounds" => {
                    hr = v.parse::<u32>().map_err(|e| bad(&e))?.max(1);
                    let mut r = cfg.round.unwrap_or_default();
                    r.rounds = hr;
                    cfg.round = Some(r);
                }
                "ctemp" => ctemp = v.parse().map_err(|e| bad(&e))?,
                "wscale" => wscale = v.parse().map_err(|e| bad(&e))?,
                "gscale" => gscale = v.parse().map_err(|e| bad(&e))?,
                "endbonus" => endb = v.parse().map_err(|e| bad(&e))?,
                "winw" => winw = v.parse().map_err(|e| bad(&e))?,
                "reuse" => cfg.reuse = v == "1",
                "mode" => match v {
                    "round" => cfg.round = Some(cfg.round.unwrap_or_default()),
                    "default" => cfg.round = None,
                    _ => return Err(format!("seat {text}: mode={v}: want round or default")),
                },
                "leaf" if v == "greedy" => {
                    gleaf = true;
                    cfg.round = Some(cfg.round.unwrap_or_default());
                }
                _ => {
                    let mut r = cfg.round.unwrap_or_default();
                    if !r.set(k, v).map_err(|e| format!("seat {text}: {e}"))? {
                        return Err(format!("seat {text}: unknown key {k}"));
                    }
                    if cfg.round.is_none() {
                        return Err(format!("seat {text}: {k} needs mode=round first"));
                    }
                    cfg.round = Some(r);
                }
            }
        }
        // The typical spread of the gain score per criterion (measured on the hybrid's leaves, docs/MCTS_GREEDY_VALUE.md), unless `gscale=` is given.
        if gscale <= 0.0 {
            gscale = match crit {
                crate::greedy::Criterion::Mean => 0.61,
                crate::greedy::Criterion::Max => 0.79,
                crate::greedy::Criterion::Own => 0.5,
                crate::greedy::Criterion::Sum => 1.8,
                crate::greedy::Criterion::Soft => 0.11,
                crate::greedy::Criterion::TotMax => 2.75,
            };
        }
        let greedy = greedy_net.map(|net| crate::greedy::GreedySpec { net, from_round: from, early_rule, criterion: crit, top_value: top, max_cands: maxc, win_net: winnet, win_weight: winw, dice, seed: cfg.seed, diag, leaf_search: gleaf, end_bonus: endb, ctemp, wscale, gscale, joint_win: jointwin, hrounds: hr });
        Ok(Self::Mcts(Box::new(MctsSpec { cfg, eval: eval.unwrap_or(EvalSpec::RulePrior), peek, greedy })))
    }

    #[must_use]
    pub const fn is_mcts(&self) -> bool {
        matches!(self, Self::Mcts(_))
    }
}

/// One seat's share of a game.
#[derive(Debug, Clone, Default)]
pub struct SeatReport {
    pub counts: Counts,
    pub stats: Stats,
    /// The first failed expansions' messages.
    pub error_samples: Vec<String>,
    /// The greedy chooser's counters (seats with `greedy=`).
    pub greedy: Option<crate::greedy::GreedyStats>,
    /// The stage 2 leaf's counters (`gleaf`).
    pub leaf: Option<crate::greedy::GreedyStats>,
}

/// A game with seat specs.
pub struct TableGame {
    pub seed: u64,
    pub factions: Vec<String>,
    pub outcome: Outcome,
    pub steps: usize,
    pub decisions: usize,
    pub error: Option<String>,
    /// The Support for the Throne points each seat holds at the end (net of the loans returned): final points minus this = the points from play.
    pub support_vp: Vec<i32>,
    pub secs: f64,
    /// Per seat (MCTS seats only have counters).
    pub seats: Vec<SeatReport>,
    /// The recorders of the recorded MCTS seats (seat, recorder).
    pub recorders: Vec<(u8, Recorder)>,
}

/// Play the MCTS game of `seed` with `specs[seat]` at each seat. `record`: give each MCTS seat a [`Recorder`] (game `seed`, net
/// generation `net`). The search seed of a seat is its spec's seed mixed with the game seed and the seat (as [`crate::play::play_game`]).
///
/// # Errors
/// The start of the game, or a table of another size.
pub fn play_table(seed: u64, specs: &[SeatSpec], limits: Limits, record: Option<u32>) -> Result<TableGame, String> {
    play_table_recording(seed, specs, limits, record, None)
}

/// [`play_table`] recording only the MCTS seats in `recorded` (`None`: every MCTS seat): a league table records the learner's seats, not
/// the earlier generations'.
///
/// # Errors
/// As [`play_table`].
pub fn play_table_recording(seed: u64, specs: &[SeatSpec], limits: Limits, record: Option<u32>, recorded: Option<&[u8]>) -> Result<TableGame, String> {
    install_tuning();
    let mut pos = start(&mcts_spec(seed))?;
    if specs.len() != pos.table().seats.len() {
        return Err(format!("{} specs for {} seats", specs.len(), pos.table().seats.len()));
    }
    let factions = pos.table().factions.clone();
    let mut handles: Vec<(u8, Rc<RefCell<MctsAgent>>)> = Vec::new();
    let mut agents: Vec<Box<dyn SeatAgent>> = Vec::new();
    for (s, spec) in specs.iter().enumerate() {
        let seat = u8::try_from(s).unwrap_or(u8::MAX);
        match spec {
            SeatSpec::Rule => agents.push(Box::new(RuleBotAgent::seeing())),
            SeatSpec::Mcts(m) => {
                let cfg = Config { seed: m.cfg.seed ^ seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) ^ (u64::from(seat) << 56), ..m.cfg.clone() };
                let mut agent = MctsAgent::new(cfg, m.eval.build());
                if m.peek {
                    agent = agent.with_determinizer(Box::new(PerfectInformation));
                }
                if let Some(g) = &m.greedy {
                    let mut g = g.clone();
                    g.seed = cfg_seed_of(&g, seed, seat);
                    if g.leaf_search {
                        let policy = matches!(m.eval, EvalSpec::Net(_)).then(|| m.eval.build());
                        agent.gleaf = Some(crate::greedy::GreedyLeaf::new(g.clone(), policy));
                    }
                    agent.greedy = Some(crate::greedy::Greedy::new(g));
                }
                if let Some(net) = record.filter(|_| recorded.is_none_or(|r| r.contains(&seat))) {
                    agent.recorder = Some(Recorder::new(seed, seed, net));
                }
                let (shared, handle) = Shared::new(agent);
                handles.push((seat, handle));
                agents.push(Box::new(shared));
            }
        }
    }
    let t = Instant::now();
    let ended = play(&mut pos, &mut agents, limits, !handles.is_empty(), |_, _| {});
    let secs = t.elapsed().as_secs_f64();
    drop(agents);
    let support_vp = pos.support_vp();
    let mut seats = vec![SeatReport::default(); specs.len()];
    let mut recorders = Vec::new();
    for (seat, h) in handles {
        let mut a = h.borrow_mut();
        if let Some(r) = seats.get_mut(usize::from(seat)) {
            r.counts = a.counts;
            r.stats = a.stats;
            r.error_samples = std::mem::take(&mut a.error_samples);
            r.greedy = a.greedy.as_ref().map(|g| g.stats);
            r.leaf = a.gleaf.as_ref().map(|g| g.greedy.stats);
        }
        if let Some(rec) = a.recorder.take() {
            recorders.push((seat, rec));
        }
    }
    Ok(TableGame { seed, factions, outcome: ended.outcome, steps: ended.steps, decisions: ended.decisions, error: ended.error, support_vp, secs, seats, recorders })
}

fn cfg_seed_of(g: &crate::greedy::GreedySpec, seed: u64, seat: u8) -> u64 {
    g.seed ^ seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) ^ (u64::from(seat) << 56)
}

/// The outcome as the harness scores it: `z` (1 for the winner; a game stopped unfinished: the seats with the most points share it) and
/// the points.
#[must_use]
pub fn score(o: &Outcome) -> (Vec<f32>, Vec<f32>) {
    let z = crate::value::outcome_value(o).to_vec();
    (z, o.vp.iter().map(|v| f32::from(*v)).collect())
}
