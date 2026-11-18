//! The fake-opponent round search (user design 2026-11-18, `docs/MCTS_FAKE_OPPONENT_SEARCH.md`, the menu `docs/FAKE_MENU_SPEC.md`).
//!
//! At the seat's searched questions in the ACTION PHASE (seat key `fakeopp=1`; default off: the search is unchanged), the tree branches
//! on the seat's OWN questions only (the prior: the seat's policy net, one forward pass per own node). Every other seat's action-phase
//! turn is ONE fake-menu choice drawn from [`ti4_engine_search::fake::fake_menu_policy`] (uniform over the legal options), applied by
//! `Position::fake_turn` (no board change; a strategy card is exhausted through its follower window, offered to the searching seat
//! alone). The other seats' remaining questions (combat answers, scoring at the status phase) go to the rule bot delegate; their
//! secondaries are skipped (Leadership: expected tokens). Every combat roll is sampled (no chance nodes).
//!
//! Every simulation runs to the END OF THE ROUND: below a new own node the line goes on with the seat's own questions answered by the
//! policy's argmax (`fakeopp_roll=policy`, a forward pass each) or the rule bot (`fakeopp_roll=rule`), the other seats as above, then
//! the real status phase (objective and secret scoring). The horizon is the first question of the agenda phase or of the next round, or
//! the game's end. The leaf value is exact: the seat's VP there minus its VP at the root (`fakeopp_value=gain`, default), or the seat's
//! VP minus the best rival's (`fakeopp_value=margin`). No value net. Backup: the mean. The decision: the root candidate with the best
//! mean value over its simulations (ties: the higher prior); unvisited candidates are not chosen.
//!
//! Seat keys: `fakeopp=1`, `fakeopp_kother=N` (K_other, default 2), `fakeopp_leadtac=X` (tactic tokens of a fake Leadership primary,
//! default 2.41), `fakeopp_follow=P` (a fake seat follows the searching seat's Leadership, default 0.88), `fakeopp_followtac=X`
//! (tactic tokens of a follower, default 1.33), `fakeopp_followinfl=X` (influence per follower tactic token), `fakeopp_policy=uniform|table|PATH`
//! (the opponent model), `fakeopp_horizon=round|turn`, `fakeopp_w=t:s1:s2:o:p` (option weights of the opponent policy, default uniform),
//! `fakeopp_roll=policy|rule`, `fakeopp_value=gain|margin|net`, `fakeopp_halving=D[:KEEP[:MARGIN]]`, `fakeopp_halving_pick=score|value`,
//! `fakeopp_halving_backup=last|mean`, `fakeopp_halving_crn=1`.

use ti4_engine_core::choice::{Ask, Choice, turn};
use ti4_engine_search::Position;
use ti4_engine_search::advance::default_tree;
use ti4_engine_search::fake::FakeCfg;

/// The rule-bot v10 opponent table (`fakeopp_policy=table`).
pub const OPP_TABLE_RB10: &str = include_str!("../../../tools/mcts/fakeopp/opp_table_rb10.json");

/// How the searching seat's questions below the tree are answered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Roll {
    /// The policy net's top candidate (a forward pass each).
    Policy,
    /// The rule bot.
    Rule,
}

/// What a leaf is worth.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LeafValue {
    /// The seat's VP gained from the root to the horizon.
    Gain,
    /// The seat's VP minus the best rival's VP at the horizon.
    Margin,
    /// The policy net's value at the horizon (a forward pass; the game's end: the outcome): the oracle-horizon leaf.
    Net,
}

/// Where a line ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Horizon {
    /// The end of the round (after the status phase's scoring).
    Round,
    /// The searching seat's next action menu (its next turn), or the round's end if that comes first.
    Turn,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FakeOppCfg {
    pub menu: FakeCfg,
    pub roll: Roll,
    pub value: LeafValue,
    pub horizon: Horizon,
    /// The blended leaf (`fakeopp_blend=LAMBDA`, with `value = Net`): the net's value at the horizon plus
    /// `LAMBDA * VP_WIN_SLOPE * (VP gained over the simulated stretch)` per seat. 0: the plain net value.
    pub blend: f32,
    /// `fakeopp_opp=real`: the other seats play their real turns by the rule bot (no fake menu).
    pub real_opp: bool,
    /// Sequential halving across own turns (`fakeopp_halving=D[:KEEP[:MARGIN]]`, docs/MCTS_TURN_HALVING.md); `None`: off.
    pub halving: Option<Halving>,
    /// `fakeopp_resample=1` (docs/MCTS_TURN_HORIZON_FIRMING.md): a simulation that reaches a stored leaf (the horizon or the game's
    /// end) does not reuse its stored value but plays the leaf's last stretch again from its parent with a fresh random stream (other
    /// fake-opponent draws and dice) and backs up that new sample. Off (default): the stored value is backed up again, at no cost.
    pub resample: bool,
    /// `fakeopp_record=1` (docs/MCTS_TURNHORIZON_GENERATION.md): a recording run (`mcts_tables --record`) writes this seat's training
    /// records as for any plain search seat. Off (default): the seat is never recorded, because its action-phase policy targets come from
    /// lines played against the random fake-opponent model, not against the real table.
    pub record: bool,
}

/// Sequential halving across the searching seat's own turns (docs/MCTS_TURN_HALVING.md): stage 0 = the turn-horizon search's
/// simulations per root candidate (its lines end at the seat's next action menu, the W5f value read there); each later stage keeps the
/// best `keep` share of the candidates (at least 2) and extends every line of a survivor by one more own turn (the policy's argmax,
/// fake opponents in between), reading the value again; up to `depth` own-turn boundaries.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Halving {
    /// Stages = own-turn boundaries a surviving line reaches (2 or more; 1 = the plain turn-horizon search with this pick rule).
    pub depth: u8,
    /// The share of the candidates kept after a stage (at least 2 are kept while 2 or more are left).
    pub keep: f32,
    /// Early termination: a candidate whose stage mean value (the seat's win probability) is more than this below the best
    /// candidate's is dropped as well (infinite: off).
    pub margin: f32,
    /// The final pick: the Gumbel score `g + logit + sigma(completed q)` of the final stage (false, default) or the best mean value
    /// at the final stage, ties by the prior (`fakeopp_halving_pick=value`).
    pub pick_value: bool,
    /// `fakeopp_halving_backup=mean`: a line's value is the mean of its values at every boundary it reached (default `last`: the
    /// value at its last boundary).
    pub mean_backup: bool,
    /// `fakeopp_halving_crn=1`: common random numbers, the j-th line of every candidate is extended with the same random streams.
    pub crn: bool,
}

/// Win probability per VP of lead, rounds 2-5 (the 960 reference games of the 480-seed bench, W5f 64/16 and 256/64 against rule bots
/// v10: least-squares slope of the final win on the VP margin to the best rival at the end of round 2 / 3 / 4 / 5 = 0.037 / 0.054 /
/// 0.060 / 0.075). With `fakeopp_blend=1` one VP gained in the simulation counts as about this much win probability on top of the net.
pub const VP_WIN_SLOPE: f32 = 0.05;

impl Default for FakeOppCfg {
    fn default() -> Self {
        Self { menu: FakeCfg::default(), roll: Roll::Policy, value: LeafValue::Gain, horizon: Horizon::Round, blend: 0.0, real_opp: false, halving: None, resample: false, record: false }
    }
}

impl FakeOppCfg {
    /// A `fakeopp_*` seat key; `Ok(false)` for a key that is not one.
    ///
    /// # Errors
    /// A value that does not parse.
    pub fn set(&mut self, k: &str, v: &str) -> Result<bool, String> {
        let bad = |e: &dyn std::fmt::Display| format!("{k}={v}: {e}");
        match k {
            "fakeopp_kother" => self.menu.k_other = v.parse().map_err(|e| bad(&e))?,
            "fakeopp_leadtac" => self.menu.lead_primary_tactic = v.parse().map_err(|e| bad(&e))?,
            "fakeopp_follow" => self.menu.lead_follow_p = v.parse().map_err(|e| bad(&e))?,
            "fakeopp_followtac" => self.menu.lead_follow_tactic = v.parse().map_err(|e| bad(&e))?,
            "fakeopp_followinfl" => self.menu.follow_infl_per_tactic = v.parse().map_err(|e| bad(&e))?,
            "fakeopp_policy" => {
                self.menu.table = match v {
                    "uniform" => None,
                    path => {
                        // `table` = the committed rule-bot v10 table (tools/mcts/fakeopp/opp_table_rb10.json, built in); else a path.
                        // Leaked: one process-long table per parsed spec.
                        let text = if path == "table" { OPP_TABLE_RB10.to_owned() } else { std::fs::read_to_string(path).map_err(|e| bad(&e))? };
                        Some(&*Box::leak(Box::new(ti4_engine_search::fake::OppTable::from_json(&text).map_err(|e| bad(&e))?)))
                    }
                }
            }
            "fakeopp_w" => {
                let w: Vec<f32> = v.split(':').map(|x| x.parse::<f32>().map_err(|e| bad(&e))).collect::<Result<_, _>>()?;
                if w.len() != 5 {
                    return Err(bad(&"want five weights t:s1:s2:o:p"));
                }
                self.menu.weights.copy_from_slice(&w);
            }
            "fakeopp_roll" => {
                self.roll = match v {
                    "policy" => Roll::Policy,
                    "rule" => Roll::Rule,
                    _ => return Err(bad(&"want policy or rule")),
                }
            }
            "fakeopp_value" => {
                self.value = match v {
                    "gain" => LeafValue::Gain,
                    "margin" => LeafValue::Margin,
                    "net" => LeafValue::Net,
                    _ => return Err(bad(&"want gain, margin or net")),
                }
            }
            "fakeopp_opp" => {
                self.real_opp = match v {
                    "fake" => false,
                    "real" => true,
                    _ => return Err(bad(&"want fake or real")),
                }
            }
            "fakeopp_blend" => {
                self.blend = v.parse().map_err(|e| bad(&e))?;
                self.value = LeafValue::Net;
            }
            "fakeopp_halving" => {
                let mut it = v.split(':');
                let depth: u8 = it.next().unwrap_or_default().parse().map_err(|e| bad(&e))?;
                let keep: f32 = it.next().map_or(Ok(0.5), str::parse).map_err(|e| bad(&e))?;
                let margin: f32 = it.next().map_or(Ok(f32::INFINITY), str::parse).map_err(|e| bad(&e))?;
                if depth == 0 || !(keep > 0.0 && keep <= 1.0) || margin.is_nan() || margin < 0.0 {
                    return Err(bad(&"want DEPTH>=1[:KEEP in (0,1][:MARGIN>=0]]"));
                }
                let old = self.halving.unwrap_or(Halving { depth, keep, margin, pick_value: false, mean_backup: false, crn: false });
                self.halving = Some(Halving { depth, keep, margin, ..old });
                // Halving reads the value net at the own-turn boundaries.
                self.horizon = Horizon::Turn;
                self.value = LeafValue::Net;
            }
            "fakeopp_halving_backup" => {
                let h = self.halving.as_mut().ok_or_else(|| bad(&"needs fakeopp_halving first"))?;
                h.mean_backup = match v {
                    "last" => false,
                    "mean" => true,
                    _ => return Err(bad(&"want last or mean")),
                };
            }
            "fakeopp_halving_crn" => {
                let h = self.halving.as_mut().ok_or_else(|| bad(&"needs fakeopp_halving first"))?;
                h.crn = v == "1";
            }
            "fakeopp_halving_pick" => {
                let h = self.halving.as_mut().ok_or_else(|| bad(&"needs fakeopp_halving first"))?;
                h.pick_value = match v {
                    "score" => false,
                    "value" => true,
                    _ => return Err(bad(&"want score or value")),
                };
            }
            "fakeopp_resample" => self.resample = v == "1",
            "fakeopp_record" => {
                self.record = match v {
                    "1" => true,
                    "0" => false,
                    _ => return Err(bad(&"want 1 or 0")),
                }
            }
            "fakeopp_horizon" => {
                self.horizon = match v {
                    "round" => Horizon::Round,
                    "turn" => Horizon::Turn,
                    _ => return Err(bad(&"want round or turn")),
                }
            }
            _ => return Ok(false),
        }
        Ok(true)
    }
}

/// The horizon of a fake-world line: the agenda phase or a later round than the root's.
#[must_use]
pub fn past_horizon(pos: &Position, root_round: u32) -> bool {
    pos.round() > root_round || pos.phase_ix() == 3
}

/// The tree rule of a fake-world search: past the horizon every question halts; a fake seat's action menu, closing menu and follow
/// questions halt (the search answers them by the fake menu); a fake seat's other questions go to the delegate; the searching seat's
/// questions as [`default_tree`].
#[must_use]
pub fn fake_tree(pos: &Position, choice: &Choice) -> bool {
    let b = pos.fake_book();
    if !b.on {
        return default_tree(pos, choice);
    }
    if past_horizon(pos, b.root_round) {
        return true;
    }
    if b.real_opp && choice.actor.0 != b.own {
        return false;
    }
    if choice.actor.0 == b.own {
        return (b.turn_horizon && choice.ask == Ask::Turn(turn::Ask::ActionMenu)) || default_tree(pos, choice);
    }
    matches!(
        choice.ask,
        Ask::Turn(turn::Ask::ActionMenu | turn::Ask::Closing { .. })
            | Ask::Strategy(ti4_engine_core::choice::strategy::Ask::Follow { .. } | ti4_engine_core::choice::strategy::Ask::CrisisPact { .. })
    )
}

/// No chance nodes: every roll is sampled from the search's stream.
#[must_use]
pub const fn no_chance_node(_: &ti4_chance::Request) -> bool {
    false
}

/// Counters of the fake-opponent searches (summed).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FakeStats {
    pub searches: u64,
    /// Leaves valued: at the horizon, at the game's end.
    pub leaves: u64,
    pub horizon: u64,
    pub end: u64,
    /// Sum over leaves of the seat's VP gained, and of its margin to the best rival.
    pub gain_sum: i64,
    pub margin_sum: i64,
    /// Fake turns taken per option (tactical, s1, s2, other, pass).
    pub opts: [u64; 5],
    /// The searching seat's own action-menu answers per simulation line (own turns; summed over leaves).
    pub own_turns: u64,
    /// Own questions answered in the lines below the tree.
    pub own_roll: u64,
    /// Fake-world Leadership tokens (primary free, primary bought, followers bought).
    pub lead: [u64; 3],
    /// Searches whose mean-value pick differs from the Gumbel halving's pick.
    pub differs_from_halving: u64,
    /// Turn halving (`fakeopp_halving`): searches, stage-0 simulations, line extensions (one own turn each), new lines started in later
    /// stages, extensions skipped because the line had ended (the round's or the game's end), candidates dropped by the margin, searches
    /// whose pick differs from the stage-0 ranking's best, stages run (summed), extension errors.
    pub halv: [u64; 9],
    /// Simulations backed up, wall time, evaluator calls (prior + rollout) and tree nodes of the fake-opponent searches.
    pub sims: u64,
    pub wall_ns: u64,
    pub evals: u64,
    pub nodes: u64,
    /// Time in the evaluator and in the engine (fork, answers, delegate), and the delegate's answers (mostly the other seats').
    pub eval_ns: u64,
    pub engine_ns: u64,
    pub delegated: u64,
    /// Simulations that ended at an already stored leaf (horizon or game end), and of them the ones resampled (`fakeopp_resample`).
    pub rehits: u64,
    pub resampled: u64,
}

impl FakeStats {
    pub fn add(&mut self, o: &Self) {
        self.searches += o.searches;
        self.leaves += o.leaves;
        self.horizon += o.horizon;
        self.end += o.end;
        self.gain_sum += o.gain_sum;
        self.margin_sum += o.margin_sum;
        for i in 0..5 {
            self.opts[i] += o.opts[i];
        }
        self.own_turns += o.own_turns;
        self.own_roll += o.own_roll;
        for i in 0..3 {
            self.lead[i] += o.lead[i];
        }
        self.differs_from_halving += o.differs_from_halving;
        for i in 0..self.halv.len() {
            self.halv[i] += o.halv[i];
        }
        self.sims += o.sims;
        self.wall_ns += o.wall_ns;
        self.evals += o.evals;
        self.nodes += o.nodes;
        self.eval_ns += o.eval_ns;
        self.engine_ns += o.engine_ns;
        self.delegated += o.delegated;
        self.rehits += o.rehits;
        self.resampled += o.resampled;
    }

    #[must_use]
    pub fn json(&self) -> serde_json::Value {
        let per = |x: f64, n: u64| if n == 0 { 0.0 } else { x / n as f64 };
        serde_json::json!({
            "searches": self.searches, "leaves": self.leaves,
            "share_horizon": per(self.horizon as f64, self.leaves), "share_end": per(self.end as f64, self.leaves),
            "mean_gain": per(self.gain_sum as f64, self.leaves), "mean_margin": per(self.margin_sum as f64, self.leaves),
            "fake_turns_per_leaf": self.opts.iter().map(|x| per(*x as f64, self.leaves)).collect::<Vec<_>>(),
            "own_turns_per_leaf": per(self.own_turns as f64, self.leaves),
            "own_roll_per_leaf": per(self.own_roll as f64, self.leaves),
            "lead_tokens": self.lead,
            "differs_from_halving": per(self.differs_from_halving as f64, self.searches),
            "sims_per_search": per(self.sims as f64, self.searches), "ms_per_search": per(self.wall_ns as f64 / 1e6, self.searches),
            "sims_per_s": if self.wall_ns == 0 { 0.0 } else { self.sims as f64 / (self.wall_ns as f64 / 1e9) },
            "eval_share": per(self.eval_ns as f64, self.wall_ns), "engine_share": per(self.engine_ns as f64, self.wall_ns),
            "delegated_per_leaf": per(self.delegated as f64, self.leaves),
            "halving": self.halv,
            "evals_per_search": per(self.evals as f64, self.searches), "nodes_per_search": per(self.nodes as f64, self.searches),
            "leaves_per_search": per(self.leaves as f64, self.searches), "rehits_per_search": per(self.rehits as f64, self.searches),
            "rehit_share": per(self.rehits as f64, self.sims), "resampled_per_search": per(self.resampled as f64, self.searches),
        })
    }
}

/// The blended leaf: `net + lambda * VP_WIN_SLOPE * gain`, per seat (`gain`: the VP gained since the root, from `fake_value`).
#[must_use]
pub fn blended(net: &crate::value::Value, gain: &crate::value::Value, lambda: f32) -> crate::value::Value {
    let mut out = *net;
    for (o, g) in out.iter_mut().zip(gain) {
        *o += lambda * VP_WIN_SLOPE * g;
    }
    out
}

#[cfg(test)]
mod halving_tests {
    use super::*;

    #[test]
    fn the_halving_key_parses_and_turns_on_the_turn_horizon_value_leaf() {
        let mut c = FakeOppCfg::default();
        assert!(c.set("fakeopp_halving", "3:0.5:0.04").unwrap());
        assert_eq!(c.halving, Some(Halving { depth: 3, keep: 0.5, margin: 0.04, pick_value: false, mean_backup: false, crn: false }));
        assert_eq!((c.horizon, c.value), (Horizon::Turn, LeafValue::Net));
        assert!(c.set("fakeopp_halving_pick", "value").unwrap());
        assert!(c.halving.is_some_and(|h| h.pick_value));
        let mut d = FakeOppCfg::default();
        assert!(d.set("fakeopp_halving", "2").unwrap());
        assert!(d.halving.is_some_and(|h| h.keep == 0.5 && h.margin.is_infinite()));
        assert!(d.set("fakeopp_halving", "0").is_err());
        assert!(d.set("fakeopp_halving", "2:1.5").is_err());
        assert!(FakeOppCfg::default().set("fakeopp_halving_pick", "value").is_err());
        assert_eq!(FakeOppCfg::default().halving, None);
        let mut r = FakeOppCfg::default();
        assert!(!r.resample);
        assert!(r.set("fakeopp_resample", "1").unwrap());
        assert!(r.resample);
    }

    #[test]
    fn the_stage_sizes_halve_but_keep_two() {
        use crate::search::halving_sizes;
        assert_eq!(halving_sizes(8, 3, 0.5), vec![8, 4, 2]);
        assert_eq!(halving_sizes(8, 2, 0.5), vec![8, 4]);
        assert_eq!(halving_sizes(2, 3, 0.5), vec![2, 2, 2]);
        assert_eq!(halving_sizes(3, 2, 0.5), vec![3, 2]);
        assert_eq!(halving_sizes(1, 3, 0.5), vec![1]);
        assert_eq!(halving_sizes(8, 4, 0.25), vec![8, 2, 2, 2]);
        assert_eq!(halving_sizes(5, 1, 0.5), vec![5]);
    }
}
