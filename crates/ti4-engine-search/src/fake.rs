//! The fake opponent menu (`docs/FAKE_MENU_SPEC.md`, `docs/MCTS_FAKE_OPPONENT_SEARCH.md`): inside a search's own world, an opponent's
//! action-phase turn is ONE choice among five options (tactical, strategy 1, strategy 2, other, pass) instead of the real menu and its
//! sub-questions. OFF unless a search turns it on for a fork ([`Position::fake_begin`]); a position in play never takes a fake turn.
//!
//! * Legality ([`legal`]) reads the fork's real token counts and exhausted cards plus the fake world's bookkeeping ([`FakeBook`]).
//! * The opponent's pick: [`fake_menu_policy`] (uniform over the legal options in the proof of concept; weights per option as a
//!   parameter; the hook a learned opponent model plugs into).
//! * Leadership (user refinement 2026-11-18): a fake seat playing Leadership gains the 3 free tokens plus an expected number of bought
//!   tokens; when the searching seat plays Leadership each fake seat follows with probability `lead_follow_p` and gains the expected
//!   bought tokens; bought tokens are capped by the seat's influence at the root (3 influence per token, spent from [`FakeBook::infl`]).
//!   Everything gained goes to the tactic pool (the pool that decides the `tactical` option).
//! * The engine side ([`Position::fake_turn`]): `tactical` takes one tactic token and ends the turn, `other` ends the turn, a strategy
//!   option opens the card's follower window for the searching seat only (the real ask) and exhausts the card, `pass` is the real pass.
//!   No primary ability runs, no other seat follows, nothing on the board changes.

use ti4_engine_core::choice::{Ask, Choice, Opt, strategy, turn};
use ti4_engine_core::generated::StrategyCardKind;

use crate::Position;
use crate::dummy::MAXSEATS;

/// The five options, in the spec's index order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FakeOpt {
    Tactical = 0,
    Strategy1 = 1,
    Strategy2 = 2,
    Other = 3,
    Pass = 4,
}

impl FakeOpt {
    pub const ALL: [Self; 5] = [Self::Tactical, Self::Strategy1, Self::Strategy2, Self::Other, Self::Pass];
    pub const NAMES: [&'static str; 5] = ["tactical", "strategy1", "strategy2", "other", "pass"];

    #[must_use]
    pub const fn index(self) -> usize {
        self as usize
    }
}

/// The fake world's bookkeeping a position carries (copied by `fork`). `on` false: no fake turns (the default, every real game).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FakeBook {
    pub on: bool,
    /// The searching seat: it keeps its real menus.
    pub own: u8,
    /// The round the fake world began in (the search's root).
    pub root_round: u32,
    /// The search's horizon is the searching seat's next action menu (`fakeopp_horizon=turn`), not only the round's end.
    pub turn_horizon: bool,
    /// The other seats play their REAL turns (the delegate, the rule bot, answers all their questions; no fake menu): the same round
    /// search against real opponents (`fakeopp_opp=real`, the cost comparison).
    pub real_opp: bool,
    /// `other` choices per seat in the fake world (this round).
    pub other: [u8; MAXSEATS],
    /// Influence left per seat for bought Leadership tokens (the root's spendable influence and trade goods).
    pub infl: [i32; MAXSEATS],
    /// Fake turns taken per option (diagnostics).
    pub taken: [u32; 5],
    /// The searching seat's action-menu answers in the fake world (its own turns, passes included).
    pub own_turns: u32,
    /// Tactic tokens the fake world gave through Leadership: [fake primaries, (unused), fake followers of the searching seat's card].
    pub lead_tokens: [u32; 3],
}

/// The empirical opponent model (version two, first form): option frequencies of real rule-bot turns conditional on the round (1..5,
/// 6+), the cards played (none, the first, the second, both) and the tactic pool (0, 1, 2, 3+): 96 cells. Masked by the legal options
/// and renormalised; a missing or all-illegal cell falls back to uniform over the legal options. Source: the enemy-menu student lane's
/// `docs/enemymenu/rb10/opp_model_eval.json` (4,703 rule-bot v10 games), copied to `tools/mcts/fakeopp/opp_table_rb10.json`.
#[derive(Debug, Clone, PartialEq)]
pub struct OppTable {
    cells: Vec<Option<[f32; 5]>>,
}

impl OppTable {
    fn index(round: u32, played: usize, tactic: i32) -> usize {
        let r = (round.clamp(1, 6) - 1) as usize;
        r * 16 + played.min(3) * 4 + tactic.clamp(0, 3) as usize
    }

    /// # Errors
    /// Text that is not the table JSON (`{"cells": {"r<R> played=<none|card1|card2|both> tactic=<0|1|2|3+>": [t, s1, s2, o, p, n]}}`).
    pub fn from_json(text: &str) -> Result<Self, String> {
        let v: serde_json::Value = serde_json::from_str(text).map_err(|e| e.to_string())?;
        let cells = v.get("cells").and_then(serde_json::Value::as_object).ok_or("no cells")?;
        let mut out = vec![None; 96];
        for (k, x) in cells {
            let parts: Vec<&str> = k.split(' ').collect();
            let [r, pl, tc] = parts.as_slice() else { return Err(format!("cell key {k}")) };
            let round: u32 = r.trim_start_matches('r').parse().map_err(|_| format!("cell key {k}"))?;
            let played = match pl.trim_start_matches("played=") {
                "none" => 0,
                "card1" => 1,
                "card2" => 2,
                "both" => 3,
                _ => return Err(format!("cell key {k}")),
            };
            let tactic: i32 = tc.trim_start_matches("tactic=").trim_end_matches('+').parse().map_err(|_| format!("cell key {k}"))?;
            let a = x.as_array().ok_or_else(|| format!("cell {k}"))?;
            let mut p = [0.0f32; 5];
            for (i, slot) in p.iter_mut().enumerate() {
                *slot = a.get(i).and_then(serde_json::Value::as_f64).unwrap_or(0.0) as f32;
            }
            out[Self::index(round, played, tactic)] = Some(p);
        }
        Ok(Self { cells: out })
    }

    /// The cell of a seat's state.
    #[must_use]
    pub fn cell(&self, round: u32, played: usize, tactic: i32) -> Option<[f32; 5]> {
        self.cells.get(Self::index(round, played, tactic)).copied().flatten()
    }
}

/// The fake menu's parameters (seat keys of the search; `docs/FAKE_MENU_SPEC.md` for the calibration).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FakeCfg {
    /// `other` at most this many times per seat and round.
    pub k_other: u8,
    /// Expected TACTIC tokens a fake seat gains from its own Leadership primary (free and bought together).
    pub lead_primary_tactic: f32,
    /// Probability that a fake seat follows the searching seat's Leadership.
    pub lead_follow_p: f32,
    /// Expected TACTIC tokens a follower gains.
    pub lead_follow_tactic: f32,
    /// Influence a follower spends per tactic token gained (3 per bought token, and about 1.86 tokens bought per tactic token gained).
    pub follow_infl_per_tactic: f32,
    /// Option weights of the opponent policy (tactical, s1, s2, other, pass); all equal: uniform over the legal options.
    pub weights: [f32; 5],
    /// The empirical opponent model (`fakeopp_policy=table`); `None`: the weights.
    pub table: Option<&'static OppTable>,
}

impl Default for FakeCfg {
    fn default() -> Self {
        // The enemy-menu student lane's calibration on 4,703 rule-bot v10 games (docs/enemymenu/rb10/calibration.md of
        // core-mcts-enemy-menu-student-1): K_other = 2 covers 95 % of seat-rounds; a Leadership primary changes the pools by +4.18
        // tokens of which +2.41 tactic; a follower gains +2.48 net (+3.48 with the token it spends) of which +1.33 tactic, and rule bots
        // follow Leadership 88 % of the time.
        Self { k_other: 2, lead_primary_tactic: 2.41, lead_follow_p: 0.88, lead_follow_tactic: 1.33, follow_infl_per_tactic: 3.0 * 2.48 / 1.33, weights: [1.0; 5], table: None }
    }
}

/// The searching seat's real seat is `book.own`; is `seat` a fake seat of this position?
#[must_use]
pub fn is_fake_seat(pos: &Position, seat: u8) -> bool {
    let b = pos.fake_book();
    b.on && seat != b.own
}

/// The legal fake options of `seat` (index order of [`FakeOpt`]).
#[must_use]
pub fn legal(pos: &Position, seat: u8, cfg: &FakeCfg) -> [bool; 5] {
    let (held, exhausted) = pos.held_cards(seat);
    let b = pos.fake_book();
    let s = usize::from(seat).min(MAXSEATS - 1);
    let open = |k: usize| held.get(k).is_some() && !exhausted.get(k).copied().unwrap_or(true);
    let all_played = (0..held.len()).all(|k| !open(k));
    let mut l = [pos.tactic_tokens(seat) > 0, open(0), open(1), b.other[s] < cfg.k_other, all_played];
    // The searching seat has passed: an opponent passes whenever it may.
    if l[4] && pos.clock().passed >> b.own & 1 == 1 {
        l = [false, false, false, false, true];
    }
    // Nothing legal (no tactic token, `other` used up, a card left): the card is played (it always is legal then).
    if !l.iter().any(|x| *x) {
        l[4] = true;
    }
    l
}

/// The opponent model: a distribution over the five options (zero for the illegal ones). Version one: the weights of `cfg` over the
/// legal options (uniform by default). The hook a conditional table or a learned policy replaces.
#[must_use]
pub fn fake_menu_policy(pos: &Position, seat: u8, cfg: &FakeCfg) -> [f32; 5] {
    let l = legal(pos, seat, cfg);
    let w = cfg.table.and_then(|t| {
        let (held, ex) = pos.held_cards(seat);
        let played = usize::from(ex.first().copied().unwrap_or(held.is_empty())) + 2 * usize::from(ex.get(1).copied().unwrap_or(held.len() < 2));
        t.cell(pos.round(), played, pos.tactic_tokens(seat))
    });
    let w = w.unwrap_or(cfg.weights);
    let mut p = [0.0f32; 5];
    for i in 0..5 {
        if l[i] {
            p[i] = w[i].max(0.0);
        }
    }
    let total: f32 = p.iter().sum();
    if total <= 0.0 {
        // Weights that zero out every legal option: uniform over the legal ones.
        for i in 0..5 {
            p[i] = if l[i] { 1.0 } else { 0.0 };
        }
    }
    let total: f32 = p.iter().sum();
    p.map(|x| x / total)
}

/// Draw an option from `dist` by `u` in [0, 1).
#[must_use]
pub fn draw(dist: &[f32; 5], u: f64) -> FakeOpt {
    let mut x = u as f32;
    let mut last = FakeOpt::Pass;
    for (i, w) in dist.iter().enumerate() {
        if *w <= 0.0 {
            continue;
        }
        last = FakeOpt::ALL[i];
        if x < *w {
            return last;
        }
        x -= w;
    }
    last
}

/// `floor(e)` plus one with probability `frac(e)`.
fn round_stochastic(e: f32, u: f64) -> i32 {
    let f = e.max(0.0).floor();
    f as i32 + i32::from((u as f32) < e.max(0.0) - f)
}

/// A follower's tactic tokens: the expectation rounded by `u`, capped by the influence left (`per` influence per tactic token), the
/// influence spent.
fn buy(pos: &mut Position, seat: u8, expected: f32, per: f32, u: f64) -> i32 {
    let s = usize::from(seat).min(MAXSEATS - 1);
    let left = pos.fake_book().infl[s] as f32;
    let n = round_stochastic(expected, u).min((left / per.max(0.1)).floor() as i32).max(0);
    pos.fake_book_mut().infl[s] -= (per * n as f32).round() as i32;
    n
}

/// Take the fake turn of the opponent at the action menu: the option drawn by `u_pick` from [`fake_menu_policy`], `u_buy` for the
/// Leadership purchase. Returns the option taken.
///
/// # Errors
/// The position does not stand at a fake seat's action menu, or the engine failed.
pub fn play_fake_turn(pos: &mut Position, cfg: &FakeCfg, u_pick: f64, u_buy: f64) -> Result<FakeOpt, crate::SearchError> {
    let seat = pos.choice().filter(|c| c.ask == Ask::Turn(turn::Ask::ActionMenu)).map(|c| c.actor.0).ok_or(crate::SearchError::NotAsking)?;
    let dist = fake_menu_policy(pos, seat, cfg);
    let opt = draw(&dist, u_pick);
    if let FakeOpt::Strategy1 | FakeOpt::Strategy2 = opt {
        let (held, _) = pos.held_cards(seat);
        if let Some(card) = held.get(opt.index() - 1)
            && card.data().kind == StrategyCardKind::Leadership
        {
            // The free tokens pay for the primary's tactic gain on average (2.41 < 3): no influence cap.
            let n = round_stochastic(cfg.lead_primary_tactic, u_buy);
            pos.gain_tactic(seat, n);
            pos.fake_book_mut().lead_tokens[0] += n.max(0) as u32;
        }
    }
    if opt == FakeOpt::Other {
        let s = usize::from(seat).min(MAXSEATS - 1);
        pos.fake_book_mut().other[s] += 1;
    }
    pos.fake_turn(opt)?;
    pos.fake_book_mut().taken[opt.index()] += 1;
    Ok(opt)
}

/// The answer of a fake seat to a question other than its action menu, or `None` to leave it to the delegate (the rule bot): a follow
/// question is skipped (a Leadership follow gains the expected bought tokens with probability `lead_follow_p`), the closing menu ends
/// the turn. `u`: the draws.
pub fn answer_fake_seat(pos: &mut Position, choice: &Choice, cfg: &FakeCfg, u_follow: f64, u_buy: f64) -> Option<usize> {
    let seat = choice.actor.0;
    let find = |f: &dyn Fn(&Opt) -> bool| choice.opts.as_slice().iter().position(f);
    match choice.ask {
        Ask::Strategy(strategy::Ask::Follow { card, .. }) => {
            if card.data().kind == StrategyCardKind::Leadership && (u_follow as f32) < cfg.lead_follow_p {
                let n = buy(pos, seat, cfg.lead_follow_tactic, cfg.follow_infl_per_tactic, u_buy);
                pos.gain_tactic(seat, n);
                pos.fake_book_mut().lead_tokens[2] += n as u32;
            }
            find(&|o| matches!(o, Opt::Strategy(strategy::Opt::Skip))).or_else(|| find(&Opt::is_decline))
        }
        Ask::Strategy(strategy::Ask::CrisisPact { .. }) => find(&|o| matches!(o, Opt::Strategy(strategy::Opt::Skip))).or_else(|| find(&Opt::is_decline)),
        Ask::Turn(turn::Ask::Closing { .. }) => find(&|o| matches!(o, Opt::Turn(turn::Opt::EndTurn))),
        _ => None,
    }
}
