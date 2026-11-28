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
//! | `rule` | tree kinds (`draft+secondary`, names of `TreeKind::name`) whose root question the rule bot answers | none |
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
//! | `waste` | `prune`, `pen`, `both` or `off`: the waste pruning / penalty of the own seat ([`crate::waste`]) | `off` |
//! | `wpen` | the waste penalty in win share (after `waste=`) | `0.02` |
//! | `wmove` | `1`: drop "done moving" at the own seat's movement step while the activation would stay dead (`crate::waste::done_moving_dead`) | `0` |
//! | `wdip` | `1`: drop the paid Diplomacy follow when the readied planets cannot be spent this round (`crate::waste::diplomacy_no_outlet`) | `0` |
//! | `tokv` | leaf shaping: win share per tactical + strategy token the own seat holds at the leaf | `0` (off) |
//! | `nodes` | the tree cap per search (overrides `TI4_MAX_NODES`) | `2048` |
//! | `cvisit`, `cscale` | `sigma`'s constants of the improved policy (root pick, target, selection below the root) | `50`, `1` |
//! | `qnorm` | completed-Q normalisation: `minmax` (per node to [0,1]), `none` (raw win probability), `floorEPS` (divide by max(spread, EPS)) | `minmax` |
//! | `tcscale` | `c_scale` of the recorded policy target only (play keeps `cscale`) | `cscale` |
//! | `kavg` | K-averaged search: K independent searches per searched decision, budget split K ways, averaged improved policy played and recorded ([`crate::kavg`]) | off |
//! | `kmul` | per-search budget multiplier of `kavg` (`kavg=4,kmul=4`: four full-budget searches) | `1` |
//! | `kavgk` | the kinds `kavg` averages (`menu+activate`, or `-draft`: every kind but draft) | all |
//! | `kpick` | `sample` (Gumbel-max of the averaged policy over the visited candidates, scale `gumbel`) or `argmax` | `sample` |
//! | `ens` | `PATH+PATH+..`: more nets of the same layout; priors (probability mean) and values averaged with `net=` ([`crate::eval::Ensemble`]) | off |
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
use ti4_engine_search::Position;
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

/// Choose the rule bot version of every later [`play_table`]: a shipped version (1 to `MAX_BOT_VERSION`) or the staging table 7
/// (`docs/BOT_XXCHA.md`).
///
/// # Errors
/// Any other number.
pub fn set_bot_version(version: u32) -> Result<(), String> {
    if !(1..=ti4_rule_bot::tuning::MAX_BOT_VERSION).contains(&version) && !(7..=10).contains(&version) {
        return Err(format!("bot version {version}: 1 to {} or the staging 7-10", ti4_rule_bot::tuning::MAX_BOT_VERSION));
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

/// The rule bot version of the research binaries when neither `--bot-version` nor an earlier [`set_bot_version`] chose one (user
/// decision 2026-11-17, docs/MCTS_INT_V10.md): v10 for the harness, the generators and the benches. The shipped version of the alpha
/// server and the browser ([`ti4_rule_bot::tuning::BOT_VERSION`]) is a separate constant and does not follow this one.
pub const DEFAULT_BOT_VERSION: u32 = 10;

/// `--bot-version N` of a binary's arguments: installs it ([`set_bot_version`]) and returns the version played. Without the flag, a
/// binary whose version is still unset plays [`DEFAULT_BOT_VERSION`] (`--bot-version 6` = the shipped tuning).
///
/// # Errors
/// A value that is not a known version.
pub fn bot_version_from_args(args: &[String]) -> Result<u32, String> {
    if let Some(text) = args.iter().position(|a| a == "--bot-version").and_then(|i| args.get(i + 1)) {
        set_bot_version(text.parse().map_err(|_| format!("--bot-version {text}: not a number"))?)?;
    } else if BOT_VERSION.load(std::sync::atomic::Ordering::SeqCst) == 0 {
        set_bot_version(DEFAULT_BOT_VERSION)?;
    }
    bot_set_from_args(args)?;
    Ok(bot_version())
}

/// `--prod-explore EPS --prod-k K --prod-log PATH` (stage 0 exploration tags, `prodplan`): all default off. `default_log` is the log path
/// used when `--prod-log` is given without a value other than `auto` (the shard directory's `prodlog.jsonl`).
///
/// # Errors
/// A bad number or an unwritable log.
pub fn prod_flags_from_args(args: &[String], default_log: Option<&std::path::Path>) -> Result<(), String> {
    let get = |f: &str| args.iter().position(|a| a == f).and_then(|i| args.get(i + 1)).cloned();
    if let Some(e) = get("--prod-explore") {
        let eps: f64 = e.parse().map_err(|_| format!("--prod-explore {e}: not a number"))?;
        let k: usize = get("--prod-k").map_or(Ok(8), |k| k.parse().map_err(|_| format!("--prod-k {k}: not a number")))?;
        crate::prodplan::set_explore(eps, k);
    }
    if let Some(l) = get("--prod-log") {
        let path = if l == "auto" { default_log.ok_or("--prod-log auto needs an output directory")?.join("prodlog.jsonl") } else { std::path::PathBuf::from(l) };
        crate::prodplan::set_log(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    }
    Ok(())
}

static OVERRIDES: std::sync::Mutex<Vec<(String, String)>> = std::sync::Mutex::new(Vec::new());

/// Install the rule bot's tuning on this thread: the chosen version plus the `--bot-set` overrides; when an override names a staged
/// production knob (`prod_*`) the knobs are gated to the seats wrapped by [`crate::prodplan::ProdAgent`] (the seat under test).
pub fn install_tuning() {
    let mut t = ti4_rule_bot::tuning::for_version(bot_version());
    let ov = OVERRIDES.lock().expect("overrides lock");
    let mut gated = false;
    for (k, v) in ov.iter() {
        let _ = t.set_key(k, v);
        gated |= k.starts_with("prod_");
    }
    ti4_rule_bot::tuning::set(t);
    ti4_rule_bot::tuning::set_gate(gated.then_some(false));
}

/// `--no-support-trade`: the rule-bot knob `no_support_trade` for every seat (no Support for the Throne changes hands), as a `--bot-set` override.
pub fn set_no_support_trade(on: bool) {
    if on {
        OVERRIDES.lock().expect("overrides lock").push(("no_support_trade".to_owned(), "true".to_owned()));
    }
}

/// `--rule-leadership-multi`: the rule-bot knob `leadership_multi` for every rule-bot seat (the product's several-token Leadership purchase,
/// `docs/MCTS_RULEBOT_LEADERSHIP.md`), as a `--bot-set` override.
pub fn set_rule_leadership_multi(on: bool) {
    if on {
        OVERRIDES.lock().expect("overrides lock").push(("leadership_multi".to_owned(), "true".to_owned()));
    }
}

/// Whether staged production knobs are set (the net seat then needs the [`crate::prodplan::ProdAgent`] wrapper that opens their gate).
#[must_use]
pub fn knobs_set() -> bool {
    OVERRIDES.lock().expect("overrides lock").iter().any(|(k, _)| k.starts_with("prod_"))
}

/// `--bot-set key=value,key=value`: rule-bot tuning overrides on top of the version (staged `prod_*` knobs, `docs/MCTS_PRODUCTION_STAGE0.md`).
///
/// # Errors
/// An unknown key or a value that does not parse.
pub fn bot_set_from_args(args: &[String]) -> Result<(), String> {
    if let Some(text) = args.iter().position(|a| a == "--bot-set").and_then(|i| args.get(i + 1)) {
        let mut probe = ti4_rule_bot::tuning::Tuning::default();
        let mut ov = OVERRIDES.lock().expect("overrides lock");
        for kv in text.split(',').filter(|s| !s.is_empty()) {
            let (k, v) = kv.split_once('=').ok_or_else(|| format!("--bot-set {kv}: key=value"))?;
            probe.set_key(k, v)?;
            ov.push((k.to_owned(), v.to_owned()));
        }
    }
    // `--leaders off|on`: the leader fixes of docs/MCTS_LEADERFIX.md (`commander_free_infantry`, `jolnar_commander_reroll`) switched off (the version-7 answers: the
    // old bench references stay reproducible with `--bot-version 8 --leaders off`) or on in another version.
    if let Some(v) = args.iter().position(|a| a == "--leaders").and_then(|i| args.get(i + 1)) {
        let on = match v.as_str() {
            "on" => "true",
            "off" => "false",
            _ => return Err(format!("--leaders {v}: want on or off")),
        };
        let mut ov = OVERRIDES.lock().expect("overrides lock");
        for k in ["commander_free_infantry", "jolnar_commander_reroll"] {
            ov.push((k.to_owned(), on.to_owned()));
        }
    }
    // `--heuristics off|on`: the four heuristic knobs of bot version 9 (docs/MCTS_HEURISTICS.md) switched off (`--bot-version 9 --heuristics off` is version 8) or on in another version.
    if let Some(v) = args.iter().position(|a| a == "--heuristics").and_then(|i| args.get(i + 1)) {
        let on = match v.as_str() {
            "on" => "true",
            "off" => "false",
            _ => return Err(format!("--heuristics {v}: want on or off")),
        };
        let mut ov = OVERRIDES.lock().expect("overrides lock");
        for k in ti4_rule_bot::tuning::HEURISTIC_KNOBS {
            ov.push(((*k).to_owned(), on.to_owned()));
        }
    }
    Ok(())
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

/// Option-feature weights of a chooser: a JSON array of numbers in a file.
fn read_weights(path: &str) -> Result<Vec<f32>, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?;
    let v: Vec<f32> = serde_json::from_str(&text).map_err(|e| format!("{path}: {e}"))?;
    Ok(v)
}

/// The seat's net, when its evaluator is a net.
fn seat_net(spec: &MctsSpec) -> Option<Arc<Net>> {
    match &spec.eval {
        EvalSpec::Net(n) => Some(Arc::clone(n)),
        EvalSpec::NetValue { net, .. } => Some(Arc::clone(net)),
        _ => None,
    }
}

/// An MCTS seat's settings.
#[derive(Debug, Clone)]
pub struct MctsSpec {
    pub cfg: Config,
    pub eval: EvalSpec,
    pub peek: bool,
    /// The afterstate chooser (`prod=budget`, `lead=pay`; `docs/MCTS_BUDGET_BUILD.md`).
    pub choose: crate::choose::ChooseSpec,
    pub greedy: Option<crate::greedy::GreedySpec>,
    /// `time=gamma|neg`, `tw`, `tgamma`, `tscale`: the solo time head as an extra leaf term (`docs/MCTS_SOLO.md`).
    pub time: Option<crate::eval::TimeMix>,
    /// `hgate=1`: the encoders of this seat zero the objective progress of a seat that cannot score for a lost home (`docs/MCTS_HOMEGATE.md`).
    pub hgate: bool,
    /// `reach=1`: the recorder and greedy encoders of this seat write feature version 4 (the reach of all seats, `docs/MCTS_REACH_FEATURES.md`); a net seat's own version is its header's.
    pub reach: bool,
    /// `ens=PATH+PATH`: more nets evaluated with the seat's `net=` at every node, averaged ([`crate::eval::Ensemble`]; empty: off).
    pub ens: Vec<Arc<Net>>,
}

/// Who plays a seat.
#[derive(Debug, Clone)]
pub enum SeatSpec {
    Rule,
    Mcts(Box<MctsSpec>),
    /// `goal(HEAD,gp=..):INNER`: the goal wrapper (`crate::goals`) around any other seat spec.
    Goal(Box<crate::goals::GoalSeat>),
    /// `dummy(KEY=VALUE,..)`: the solo line's passive seat (`docs/MCTS_SOLO.md`, `ti4_engine_search::dummy`).
    Dummy(Box<DummySpec>),
}

/// A dummy seat's settings: `dummy` or `dummy(src=net|rule,tables=PATH,timing=table|flat|asap,tokmin=N,tok=+N,follow=0|1)`.
#[derive(Debug, Clone)]
pub struct DummySpec {
    /// The tables' JSON text (`tables=PATH`, else the committed `tools/mcts/solo/tables_<src>.json`).
    pub json: Arc<String>,
    pub timing: ti4_engine_search::dummy::Timing,
    pub tok_add: i32,
    pub tok_min: i32,
    pub follow: bool,
    pub dseed: Option<u64>,
}

impl DummySpec {
    /// # Errors
    /// An unknown key, a bad value or unreadable tables.
    pub fn parse(text: &str) -> Result<Self, String> {
        let inner = text.strip_prefix("dummy").unwrap_or(text);
        let inner = inner.strip_prefix('(').and_then(|r| r.strip_suffix(')')).unwrap_or("");
        let (mut src, mut path, mut spec) = ("net".to_owned(), None, Self { json: Arc::new(String::new()), timing: ti4_engine_search::dummy::Timing::Table, tok_add: 0, tok_min: 10, follow: false, dseed: None });
        for part in inner.split(',').filter(|p| !p.is_empty()) {
            let (k, v) = part.split_once('=').ok_or_else(|| format!("seat {text}: {part} is not KEY=VALUE"))?;
            let bad = |e: &dyn std::fmt::Display| format!("seat {text}: {k}={v}: {e}");
            match k {
                "src" => src = v.to_owned(),
                "tables" => path = Some(v.to_owned()),
                "timing" => {
                    spec.timing = match v {
                        "table" => ti4_engine_search::dummy::Timing::Table,
                        "flat" => ti4_engine_search::dummy::Timing::Flat,
                        "asap" => ti4_engine_search::dummy::Timing::Asap,
                        _ => return Err(bad(&"want table, flat or asap")),
                    }
                }
                "tok" => spec.tok_add = v.trim_start_matches('+').parse().map_err(|e| bad(&e))?,
                "tokmin" => spec.tok_min = v.parse().map_err(|e| bad(&e))?,
                "follow" => spec.follow = v == "1",
                "dseed" => spec.dseed = Some(v.parse().map_err(|e| bad(&e))?),
                _ => return Err(format!("seat {text}: unknown key {k}")),
            }
        }
        spec.json = Arc::new(match path {
            Some(p) => std::fs::read_to_string(&p).map_err(|e| format!("{p}: {e}"))?,
            None => match src.as_str() {
                "net" => include_str!("../../../tools/mcts/solo/tables_net.json").to_owned(),
                "rule" => include_str!("../../../tools/mcts/solo/tables_rule.json").to_owned(),
                _ => return Err(format!("seat {text}: src={src}: want net or rule")),
            },
        });
        Ok(spec)
    }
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
        if text == "dummy" || text.starts_with("dummy(") {
            return DummySpec::parse(text).map(|d| Self::Dummy(Box::new(d)));
        }
        if text.starts_with("goal(") {
            return crate::goals::GoalSeat::parse(text, |inner| Self::parse(inner, nets)).map(|g| Self::Goal(Box::new(g)));
        }
        let Some(rest) = text.strip_prefix("mcts:").or_else(|| (text == "mcts").then_some("")) else {
            return Err(format!("seat {text}: want rule or mcts:KEY=VALUE,..."));
        };
        let mut cfg = Config { gumbel_scale: 0.0, ..Config::default() };
        let mut eval = None;
        let mut peek = false;
        let mut ch = crate::choose::ChooseSpec::default();
        let (mut jointwin, mut hr) = (false, 1u32);
        let (mut time_mode, mut time_w, mut time_gamma, mut time_scale, mut time_w2) = (None::<bool>, 0.5f32, 0.67f32, 8.0f32, 0.0f32);
        let mut time_ramp: Option<(f32, f32, f32)> = None;
        let mut hgate = false;
        let mut reach = false;
        let mut kinds_key: Option<usize> = None;
        let mut ens: Vec<Arc<Net>> = Vec::new();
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
                "rule" => {
                    for name in v.split('+').filter(|n| !n.is_empty()) {
                        let kind = ti4_mcts_features::kind::TreeKind::ALL.iter().find(|k| k.name() == name).ok_or_else(|| bad(&format!("unknown tree kind {name}")))?;
                        cfg.rule_kinds |= 1 << kind.index();
                    }
                }
                "peek" => peek = v == "1",
                // docs/MCTS_NEWKINDS.md: search at most the first N tree kinds (13: the old tree even with a net that knows more).
                "kinds" => kinds_key = Some(v.parse().map_err(|e| bad(&e))?),
                "prod" => match v {
                    "budget" => ch.prod = true,
                    "off" | "rule" => ch.prod = false,
                    _ => return Err(format!("seat {text}: prod={v}: want budget or off")),
                },
                "lead" => match v {
                    "pay" => ch.lead = true,
                    "product" => ch.lead_product = true,
                    "plain" => ch.lead_plain = true,
                    "off" | "rule" => ch.lead = false,
                    _ => return Err(format!("seat {text}: lead={v}: want pay or off")),
                },
                "po" => ch.playout = v.parse().map_err(|e| bad(&e))?,
                "phor" => ch.horizon = v.parse().map_err(|e| bad(&e))?,
                "ln" => ch.plain_n = v.parse().map_err(|e| bad(&e))?,
                "lg" => ch.plain_keep = v.parse().map_err(|e| bad(&e))?,
                "pnet" => ch.prod_net = Some(nets.get(v)?),
                "lnet" => ch.lead_net = Some(nets.get(v)?),
                "pmargin" => ch.prod_margin = v.parse().map_err(|e| bad(&e))?,
                "lmargin" => ch.lead_margin = v.parse().map_err(|e| bad(&e))?,
                "pvp" => ch.prod_vp_w = v.parse().map_err(|e| bad(&e))?,
                "lvp" => ch.lead_vp_w = v.parse().map_err(|e| bad(&e))?,
                "prodw" => ch.prod_w = read_weights(v).map_err(|e| bad(&e))?,
                "leadw" => ch.lead_w = read_weights(v).map_err(|e| bad(&e))?,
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
                "time" => time_mode = Some(match v { "gamma" => true, "neg" => false, _ => return Err(format!("seat {text}: time={v}: want gamma or neg")) }),
                "tw" => time_w = v.parse().map_err(|e| bad(&e))?,
                "tgamma" => time_gamma = v.parse().map_err(|e| bad(&e))?,
                "tscale" => time_scale = v.parse().map_err(|e| bad(&e))?,
                "fb" => cfg.fb = v.parse().map_err(|e| bad(&e))?,
                "fbz" => cfg.fbz = v.parse().map_err(|e| bad(&e))?,
                "fbopp" => cfg.fbopp = match v { "off" => 0, "rel" => 1, "lead" => 2, "both" => 3, _ => return Err(bad(&"want off, rel, lead or both")) },
                "fbstart" => cfg.fbstart = v.parse().map_err(|e| bad(&e))?,
                "fbtol" => cfg.fbtol = v.parse().map_err(|e| bad(&e))?,
                "tw2" => time_w2 = v.parse().map_err(|e| bad(&e))?,
                "twr" => {
                    let p: Vec<f32> = v.split(':').map(|x| x.parse::<f32>().map_err(|e| bad(&e))).collect::<Result<_, _>>()?;
                    if p.len() != 3 {
                        return Err(bad(&"want r0:r1:W"));
                    }
                    time_ramp = Some((p[0], p[1], p[2]));
                }
                "hgate" => hgate = v == "1",
                // The own-seat split rule (docs/MCTS_OWNSEAT.md): default on since 2026-11-16; `split=off` replays the references before it.
                "split" => cfg.own_split = match v {
                    "on" | "1" => true,
                    "off" | "0" => false,
                    _ => return Err(format!("seat {text}: split={v}: want on or off")),
                },
                "reach" => reach = v == "1",
                "reuse" => cfg.reuse = v == "1",
                "nodes" => cfg.max_nodes = v.parse().map_err(|e| bad(&e))?,
                "cvisit" => cfg.c_visit = v.parse().map_err(|e| bad(&e))?,
                "cscale" => cfg.c_scale = v.parse().map_err(|e| bad(&e))?,
                "qnorm" => match v {
                    "minmax" => {
                        cfg.rescale_q = true;
                        cfg.qfloor = 0.0;
                    }
                    "none" => cfg.rescale_q = false,
                    _ => {
                        let eps: f32 = v.strip_prefix("floor").ok_or_else(|| bad(&"want minmax, none or floorEPS"))?.parse().map_err(|e| bad(&e))?;
                        if !(eps > 0.0 && eps.is_finite()) {
                            return Err(bad(&"floorEPS wants EPS > 0"));
                        }
                        cfg.rescale_q = true;
                        cfg.qfloor = eps;
                    }
                },
                "tcscale" => cfg.target_c_scale = Some(v.parse().map_err(|e| bad(&e))?),
                "kavg" => cfg.kavg = v.parse().map_err(|e| bad(&e))?,
                "kmul" => cfg.kavg_mul = v.parse().map_err(|e| bad(&e))?,
                "kavgk" => cfg.kavg_kinds = crate::search::kinds_mask(v).map_err(|e| bad(&e))?,
                "kpick" => cfg.kavg_argmax = match v {
                    "argmax" => true,
                    "sample" => false,
                    _ => return Err(bad(&"want sample or argmax")),
                },
                "ens" => {
                    for path in v.split('+').filter(|p| !p.is_empty()) {
                        ens.push(nets.get(path)?);
                    }
                }
                "kb" => cfg.kind_sims.push(crate::search::KindRule::parse(v).map_err(|e| bad(&e))?),
                "ptop" => cfg.ptop = v.parse().map_err(|e| bad(&e))?,
                "ptopn" => cfg.ptopn = v.parse().map_err(|e| bad(&e))?,
                "waste" => cfg.waste.set_mode(v).map_err(|e| bad(&e))?,
                "wpen" => cfg.waste.pen = v.parse().map_err(|e| bad(&e))?,
                "tokv" => cfg.waste.tokv = v.parse().map_err(|e| bad(&e))?,
                "wmove" => cfg.waste.wmove = v == "1",
                "wdip" => cfg.waste.wdip = v == "1",
                "fakeopp" => cfg.fakeopp = match v {
                    "1" | "on" => Some(cfg.fakeopp.unwrap_or_default()),
                    "0" | "off" => None,
                    _ => return Err(format!("seat {text}: fakeopp={v}: want 1 or 0")),
                },
                k if k.starts_with("fakeopp_") => {
                    let mut f = cfg.fakeopp.unwrap_or_default();
                    if !f.set(k, v).map_err(|e| format!("seat {text}: {e}"))? {
                        return Err(format!("seat {text}: unknown key {k}"));
                    }
                    if cfg.fakeopp.is_none() {
                        return Err(format!("seat {text}: {k} needs fakeopp=1 first"));
                    }
                    cfg.fakeopp = Some(f);
                }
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
        // The kinds the seat searches: its net's (`dims.kinds`, 13 for every net before docs/MCTS_NEWKINDS.md), at most `kinds=`.
        let net_kinds = match &eval {
            Some(EvalSpec::Net(n) | EvalSpec::NetValue { net: n, .. }) => n.dims.kinds,
            _ => ti4_mcts_features::kind::BASE_KINDS,
        };
        if !ens.is_empty() {
            // The ensemble's members have the seat net's layout (checked here, loudly, not at the first evaluation).
            let Some(EvalSpec::Net(n)) = &eval else {
                return Err(format!("seat {text}: ens= needs net=PATH"));
            };
            crate::eval::Ensemble::new(std::iter::once(Arc::clone(n)).chain(ens.iter().cloned()).collect()).map_err(|e| format!("seat {text}: {e}"))?;
        }
        if cfg.kavg_mul <= 0.0 || !cfg.kavg_mul.is_finite() {
            return Err(format!("seat {text}: kmul must be positive"));
        }
        cfg.kinds = kinds_key.map_or(net_kinds, |k| k.min(net_kinds)).clamp(ti4_mcts_features::kind::BASE_KINDS, ti4_mcts_features::kind::TreeKind::ALL.len());
        Ok(Self::Mcts(Box::new(MctsSpec { cfg, eval: eval.unwrap_or(EvalSpec::RulePrior), peek, choose: ch, greedy, time: time_mode.map(|gamma_mode| crate::eval::TimeMix { w: time_w, gamma_mode, gamma: time_gamma, scale: time_scale, w2: time_w2, ramp: time_ramp }), hgate, reach, ens })))
    }

    #[must_use]
    pub fn is_mcts(&self) -> bool {
        match self {
            Self::Mcts(_) => true,
            Self::Goal(g) => g.inner.is_mcts(),
            Self::Rule | Self::Dummy(_) => false,
        }
    }

    /// The seat without its goal wrappers (the paths that do not support goals play the base seat).
    #[must_use]
    pub fn base(&self) -> &Self {
        match self {
            Self::Goal(g) => g.inner.base(),
            s => s,
        }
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
    /// The goal wrappers' counters of the seat, outermost first (`crate::goals`).
    pub goals: Vec<crate::goals::GoalReport>,
    /// Lane speed-c's counters (`TI4_MCTS_SPEED=1`).
    pub speed: Option<crate::speed::SpeedDiag>,
}

/// A game with seat specs.
pub struct TableGame {
    pub seed: u64,
    pub factions: Vec<String>,
    pub outcome: Outcome,
    pub steps: usize,
    pub decisions: usize,
    pub error: Option<String>,
    /// The Support for the Throne points each seat holds at the end (net of the loans returned).
    pub support_vp: Vec<i32>,
    pub secs: f64,
    /// Per seat (MCTS seats only have counters).
    pub seats: Vec<SeatReport>,
    /// The recorders of the recorded MCTS seats (seat, recorder).
    pub recorders: Vec<(u8, Recorder)>,
    /// `--goal-monitor`: the head's per-seat numbers at the first decision of each round, and at the end.
    pub monitor: Option<crate::goals::MonitorLog>,
    /// The solo line (`ti4_engine_search::dummy`): the position's clock at the end, the dummies' counters, the trace of real-play events.
    pub clock: ti4_engine_search::dummy::Clock,
    pub dummy_counters: BTreeMap<String, u64>,
    pub trace: Vec<serde_json::Value>,
    /// The home system of every seat (the map position).
    pub homes: Vec<String>,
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
    if BOT_VERSION.load(std::sync::atomic::Ordering::SeqCst) != 0 {
        install_tuning();
    }
    install_dummies(specs)?;
    let mut pos = start(&mcts_spec(seed))?;
    if specs.len() != pos.table().seats.len() {
        return Err(format!("{} specs for {} seats", specs.len(), pos.table().seats.len()));
    }
    let factions = pos.table().factions.clone();
    let homes: Vec<String> = pos.table().base.players.iter().map(|p| p.home_system.as_ref().map_or(String::new(), ToString::to_string)).collect();
    let mut handles: Vec<(u8, Rc<RefCell<MctsAgent>>)> = Vec::new();
    let mut agents: Vec<Box<dyn SeatAgent>> = Vec::new();
    let mut goal_handles: Vec<(u8, crate::goals::SharedReport)> = Vec::new();
    for (s, spec) in specs.iter().enumerate() {
        let seat = u8::try_from(s).unwrap_or(u8::MAX);
        let mut cx = BuildCx { seed, record, recorded, handles: &mut handles, goals: &mut goal_handles };
        let built = build_seat(spec, seat, None, &mut cx);
        let prod_wrapped = matches!(spec.base(), SeatSpec::Mcts(m) if mcts_needs_prod(m, seat));
        let agent = xp_wrap(seat, seed, built, prod_wrapped, spec.is_mcts());
        agents.push(if crate::waste::meter_on() { Box::new(crate::waste::MeterAgent { inner: agent }) } else { agent });
    }
    let t = Instant::now();
    crate::waste::meter_begin(&pos);
    let mut mon = crate::goals::monitor().map(|h| (h, crate::goals::Monitor::default()));
    let ended = play(&mut pos, &mut agents, limits, !handles.is_empty(), |p, _| {
        if let Some((h, m)) = mon.as_mut() {
            m.note(h.as_ref(), p);
        }
        crate::waste::meter_after(p);
    });
    crate::waste::meter_finish(&pos);
    let secs = t.elapsed().as_secs_f64();
    drop(agents);
    let monitor = mon.map(|(h, mut m)| {
        m.end = crate::goals::sample(h.as_ref(), &pos);
        m
    });
    let support_vp = pos.support_vp();
    let mut seats = vec![SeatReport::default(); specs.len()];
    let mut recorders = Vec::new();
    for (seat, h) in goal_handles {
        if let Some(r) = seats.get_mut(usize::from(seat)) {
            crate::goals::finish(&h, &pos);
            r.goals.push(h.borrow().clone());
        }
    }
    for (seat, h) in handles {
        let mut a = h.borrow_mut();
        if let Some(r) = seats.get_mut(usize::from(seat)) {
            r.counts = a.counts;
            r.stats = a.stats;
            r.speed = crate::speed::on().then(|| std::mem::take(&mut a.speed));
            r.error_samples = std::mem::take(&mut a.error_samples);
            r.greedy = a.greedy.as_ref().map(|g| g.stats);
            r.leaf = a.gleaf.as_ref().map(|g| g.greedy.stats);
        }
        if let Some(rec) = a.recorder.take() {
            recorders.push((seat, rec));
        }
    }
    Ok(TableGame { seed, factions, outcome: ended.outcome, steps: ended.steps, decisions: ended.decisions, error: ended.error, support_vp, secs, seats, recorders, monitor, clock: *pos.clock(), dummy_counters: ti4_engine_search::dummy::take_counters(), trace: ti4_engine_search::dummy::take_trace(), homes })
}

/// Install the dummy configuration of a table on this thread (none when no seat is a dummy).
fn install_dummies(specs: &[SeatSpec]) -> Result<(), String> {
    let mut mask = 0u8;
    let mut first: Option<&DummySpec> = None;
    for (s, sp) in specs.iter().enumerate() {
        if let SeatSpec::Dummy(d) = sp {
            mask |= 1 << s;
            first.get_or_insert(d);
        }
    }
    ti4_engine_search::dummy::set_cfg(first.map(|d| ti4_engine_search::dummy::DummyCfg { mask, tables: Rc::new(ti4_engine_search::dummy::Tables::from_json(&d.json).unwrap_or_default()), timing: d.timing, tok_add: d.tok_add, tok_min: d.tok_min, follow: d.follow, dseed: d.dseed }));
    Ok(())
}

/// What building the agents of a table shares.
struct BuildCx<'a> {
    seed: u64,
    record: Option<u32>,
    recorded: Option<&'a [u8]>,
    handles: &'a mut Vec<(u8, Rc<RefCell<MctsAgent>>)>,
    goals: &'a mut Vec<(u8, crate::goals::SharedReport)>,
}

/// The agent of one seat spec; a goal wrapper builds its inner seat first (`bonus`: the `gw` goal of a wrapper above, added to the value
/// of the search seat below).
fn build_seat(spec: &SeatSpec, seat: u8, bonus: Option<&crate::goals::GoalSpec>, cx: &mut BuildCx<'_>) -> Box<dyn SeatAgent> {
    let seed = cx.seed;
    match spec {
        SeatSpec::Rule | SeatSpec::Dummy(_) => Box::new(RuleBotAgent::seeing()),
        SeatSpec::Goal(g) => {
            let inner = build_seat(&g.inner, seat, if g.spec.gw > 0.0 { Some(&g.spec) } else { bonus }, cx);
            let (agent, handle) = crate::goals::wrap(&g.spec, seed, seat, inner);
            cx.goals.push((seat, handle));
            agent
        }
        SeatSpec::Mcts(m) => {
            let cfg = Config { seed: m.cfg.seed ^ seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) ^ (u64::from(seat) << 56), own_split: own_split_of(m, seat), ..m.cfg.clone() };
            crate::eval::set_time_mix(m.time);
            // Every encoder built for this seat (leaf net, greedy, chooser, recorder) takes the gate at construction.
            ti4_mcts_features::encode::set_home_gate(m.hgate);
            ti4_mcts_features::encode::set_reach(m.reach);
            let built_eval: Box<dyn crate::eval::Evaluator> = match &m.eval {
                EvalSpec::Net(n) if !m.ens.is_empty() => Box::new(crate::eval::Ensemble::new(std::iter::once(Arc::clone(n)).chain(m.ens.iter().cloned()).collect()).expect("checked at parse")),
                e => e.build(),
            };
            crate::eval::set_time_mix(None);
            let mut agent = MctsAgent::new(cfg, crate::goals::wrap_eval(bonus, seat, built_eval));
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
            // Records only for plain search seats: a greedy seat, or a search whose value carries a goal bonus (`gw`), would teach goal play;
            // a fake-opponent (turn-horizon) seat only with `fakeopp_record=1` (its targets are searched against a random opponent model).
            if let Some(net) = cx.record.filter(|_| cx.recorded.is_none_or(|r| r.contains(&seat)) && m.greedy.is_none() && bonus.is_none() && fakeopp_recordable(m)) {
                agent.recorder = Some(Recorder::new(seed, seed, net));
            }
            let (shared, handle) = Shared::new(agent);
            cx.handles.push((seat, handle));
            let out: Box<dyn SeatAgent> = if mcts_needs_prod(m, seat) {
                let mut p = crate::prodplan::ProdAgent::new(seat, seed, Box::new(shared)).with_chooser(m.choose.clone(), seat_net(m));
                if let Some(x) = crate::diversity::seat_xp(seat) {
                    if x.prod > 0.0 {
                        p.xp = Some(crate::prodplan::Explore { eps: x.prod, k: x.prod_k.max(1) });
                    }
                    if x.tally {
                        p.tally = Some(Vec::new());
                    }
                }
                Box::new(p)
            } else {
                Box::new(shared)
            };
            ti4_mcts_features::encode::set_home_gate(false);
            ti4_mcts_features::encode::set_reach(false);
            out
        }
    }
}

/// Whether a recording run may record this MCTS seat as far as the fake-opponent search goes: a `fakeopp=1` seat only with
/// `fakeopp_record=1` (docs/MCTS_TURNHORIZON_GENERATION.md); every other seat yes.
#[must_use]
pub fn fakeopp_recordable(m: &MctsSpec) -> bool {
    m.cfg.fakeopp.is_none_or(|f| f.record)
}

/// The own-seat split rule of an MCTS seat (docs/MCTS_OWNSEAT.md): the table line's per-seat xp `"own_split"` when given, else the seat
/// spec's (`split=`, default on).
fn own_split_of(m: &MctsSpec, seat: u8) -> bool {
    crate::diversity::seat_own_split(seat).unwrap_or(m.cfg.own_split)
}

/// Whether `seat` of a table plays the own-seat split rule (for the result lines: a split-on result must not be compared with a split-off
/// reference unnoticed). Call with the table's xp installed ([`crate::diversity::set_table_xp`]).
#[must_use]
pub fn own_split_on(spec: &SeatSpec, seat: u8) -> bool {
    match spec.base() {
        SeatSpec::Mcts(m) => own_split_of(m, seat),
        _ => crate::diversity::seat_own_split(seat) == Some(true),
    }
}

/// Whether an MCTS seat is wrapped by a [`crate::prodplan::ProdAgent`] (chooser flags, process-wide production switches, or the seat's own
/// exploration / tally).
fn mcts_needs_prod(m: &MctsSpec, seat: u8) -> bool {
    crate::diversity::seat_xp(seat).is_some_and(|x| x.prod > 0.0 || x.tally) || crate::prodplan::wanted() || m.choose.prod || m.choose.lead || m.choose.lead_product || m.choose.lead_plain
}

/// Throwaway: like play_table with every seat agent wrapped.
/// [`play_table`] recording only the MCTS seats in `recorded` (`None`: every MCTS seat): a league table records the learner's seats, not
/// the earlier generations'.
///
/// # Errors
/// As [`play_table`].
pub fn play_table_wrapped(seed: u64, specs: &[SeatSpec], limits: Limits, mut wrap: impl FnMut(u8, Box<dyn SeatAgent>) -> Box<dyn SeatAgent>) -> Result<TableGame, String> {
    if BOT_VERSION.load(std::sync::atomic::Ordering::SeqCst) != 0 {
        install_tuning();
    }
    let mut pos = start(&mcts_spec(seed))?;
    if specs.len() != pos.table().seats.len() {
        return Err(format!("{} specs for {} seats", specs.len(), pos.table().seats.len()));
    }
    let factions = pos.table().factions.clone();
    let mut handles: Vec<(u8, Rc<RefCell<MctsAgent>>)> = Vec::new();
    let mut agents: Vec<Box<dyn SeatAgent>> = Vec::new();
    for (s, spec) in specs.iter().enumerate() {
        let seat = u8::try_from(s).unwrap_or(u8::MAX);
        match spec.base() {
            SeatSpec::Rule | SeatSpec::Goal(_) | SeatSpec::Dummy(_) => agents.push(wrap(seat, Box::new(RuleBotAgent::seeing()))),
            SeatSpec::Mcts(m) => {
                let cfg = Config { seed: m.cfg.seed ^ seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) ^ (u64::from(seat) << 56), own_split: own_split_of(m, seat), ..m.cfg.clone() };
                let mut agent = MctsAgent::new(cfg, m.eval.build());
                if m.peek {
                    agent = agent.with_determinizer(Box::new(PerfectInformation));
                }
                if let Some(net) = None::<u32> {
                    agent.recorder = Some(Recorder::new(seed, seed, net));
                }
                let (shared, handle) = Shared::new(agent);
                handles.push((seat, handle));
                let inner: Box<dyn SeatAgent> = if crate::prodplan::wanted() || m.choose.prod || m.choose.lead || m.choose.lead_product || m.choose.lead_plain { Box::new(crate::prodplan::ProdAgent::new(seat, seed, Box::new(shared)).with_chooser(m.choose.clone(), seat_net(m))) } else { Box::new(shared) };
                agents.push(wrap(seat, inner));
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
            r.speed = crate::speed::on().then(|| std::mem::take(&mut a.speed));
            r.error_samples = std::mem::take(&mut a.error_samples);
        }
        if let Some(rec) = a.recorder.take() {
            recorders.push((seat, rec));
        }
    }
    Ok(TableGame { seed, factions, outcome: ended.outcome, steps: ended.steps, decisions: ended.decisions, error: ended.error, support_vp, secs, seats, recorders, monitor: None, clock: *pos.clock(), dummy_counters: BTreeMap::new(), trace: Vec::new(), homes: Vec::new() })
}

/// Fresh agents for every seat of a table (the continuation of a forked position): the search seeds mix `salt`. `wrap` may wrap the
/// agent of an MCTS seat or a rule seat. Returns the agents and whether any is an MCTS seat.
pub fn build_agents(seed: u64, specs: &[SeatSpec], salt: u64, mut wrap: impl FnMut(u8, Box<dyn SeatAgent>) -> Box<dyn SeatAgent>) -> (Vec<Box<dyn SeatAgent>>, bool) {
    let mut agents: Vec<Box<dyn SeatAgent>> = Vec::new();
    let mut any = false;
    for (s, spec) in specs.iter().enumerate() {
        let seat = u8::try_from(s).unwrap_or(u8::MAX);
        match spec.base() {
            SeatSpec::Rule | SeatSpec::Goal(_) | SeatSpec::Dummy(_) => agents.push(wrap(seat, Box::new(RuleBotAgent::seeing()))),
            SeatSpec::Mcts(m) => {
                any = true;
                let cfg = Config { seed: m.cfg.seed ^ seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) ^ (u64::from(seat) << 56) ^ salt.wrapping_mul(0xc2b2_ae3d_27d4_eb4f), own_split: own_split_of(m, seat), ..m.cfg.clone() };
                let mut agent = MctsAgent::new(cfg, m.eval.build());
                if m.peek {
                    agent = agent.with_determinizer(Box::new(PerfectInformation));
                }
                let (shared, _h) = Shared::new(agent);
                agents.push(wrap(seat, Box::new(shared)));
            }
        }
    }
    (agents, any)
}

/// Play `pos` (a position part-way through the table game of `seed`) on with fresh agents (`salt` mixed into the search seeds).
pub fn play_from(pos: &mut Position, seed: u64, specs: &[SeatSpec], limits: Limits, salt: u64) -> (Outcome, Option<String>) {
    if BOT_VERSION.load(std::sync::atomic::Ordering::SeqCst) != 0 {
        install_tuning();
    }
    let (mut agents, any) = build_agents(seed, specs, salt, |_, a| a);
    let ended = play(pos, &mut agents, limits, any, |_, _| {});
    (ended.outcome, ended.error)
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

/// The seat's exploration and tuning variant around `base` (`crate::diversity`); `prod_wrapped`: `base` is a [`crate::prodplan::ProdAgent`]
/// already (an MCTS seat that needs one). A rule seat with production exploration or the dock knob gets its own ProdAgent.
fn xp_wrap(seat: u8, seed: u64, base: Box<dyn SeatAgent>, prod_wrapped: bool, mcts: bool) -> Box<dyn SeatAgent> {
    let Some(xp) = crate::diversity::seat_xp(seat) else { return base };
    let tuning = if xp.knobs.is_empty() { None } else { Some(xp.tuning(ti4_rule_bot::tuning::get()).unwrap_or_else(|e| panic!("seat {seat} knobs: {e}"))) };
    let mut base = base;
    if !prod_wrapped && (xp.prod > 0.0 || xp.tally || tuning.is_some_and(|t| t.prod_dock_activation)) {
        let mut p = crate::prodplan::ProdAgent::new(seat, seed, base);
        if xp.prod > 0.0 {
            p.xp = Some(crate::prodplan::Explore { eps: xp.prod, k: xp.prod_k.max(1) });
        }
        if xp.tally {
            p.tally = Some(Vec::new());
        }
        base = Box::new(p);
    }
    let own_split = !mcts && xp.own_split == Some(true);
    let mut d = crate::diversity::DiversityAgent::new(seat, seed, base, xp, tuning);
    d.own_split = own_split;
    Box::new(d)
}

#[cfg(test)]
mod own_split_tests {
    use super::{NetCache, SeatSpec, own_split_on};

    /// docs/MCTS_OWNSEAT.md: the split rule is on for every MCTS seat by default; `split=off` and the table line's `"own_split": false`
    /// switch it off; a rule seat plays it only with `"own_split": true`.
    #[test]
    fn own_split_default_on_with_off_switches() {
        let mut nets = NetCache::default();
        let on = SeatSpec::parse("mcts", &mut nets).unwrap();
        let off = SeatSpec::parse("mcts:split=off", &mut nets).unwrap();
        assert!(SeatSpec::parse("mcts:split=maybe", &mut nets).is_err());
        assert!(crate::search::Config::default().own_split);
        crate::diversity::set_table_xp(Vec::new());
        assert!(own_split_on(&on, 0));
        assert!(!own_split_on(&off, 0));
        assert!(!own_split_on(&SeatSpec::Rule, 0));
        let xp = |v: bool| Some(crate::diversity::SeatXp::from_json(&serde_json::json!({"own_split": v})).unwrap());
        crate::diversity::set_table_xp(vec![xp(false), xp(true), xp(true)]);
        assert!(!own_split_on(&on, 0));
        assert!(own_split_on(&off, 1));
        assert!(own_split_on(&SeatSpec::Rule, 2));
        crate::diversity::set_table_xp(Vec::new());
    }
}

#[cfg(test)]
mod turnhorizon_record_tests {
    use super::{NetCache, SeatSpec, fakeopp_recordable};

    /// docs/MCTS_TURNHORIZON_GENERATION.md: a turn-horizon (fake-opponent) seat is not recorded unless `fakeopp_record=1`.
    #[test]
    fn a_fake_opponent_seat_is_recorded_only_with_the_record_key() {
        let mut nets = NetCache::default();
        let mut rec = |t: &str| match SeatSpec::parse(t, &mut nets).unwrap() {
            SeatSpec::Mcts(m) => fakeopp_recordable(&m),
            _ => panic!("{t}"),
        };
        assert!(rec("mcts"));
        assert!(!rec("mcts:fakeopp=1,fakeopp_horizon=turn,fakeopp_blend=0"));
        assert!(!rec("mcts:fakeopp=1,fakeopp_horizon=turn,fakeopp_blend=0,fakeopp_record=0"));
        assert!(rec("mcts:fakeopp=1,fakeopp_horizon=turn,fakeopp_blend=0,fakeopp_record=1"));
        drop(rec);
        assert!(SeatSpec::parse("mcts:fakeopp=1,fakeopp_record=yes", &mut nets).is_err());
        assert!(SeatSpec::parse("mcts:fakeopp_record=1", &mut nets).is_err());
    }
}
