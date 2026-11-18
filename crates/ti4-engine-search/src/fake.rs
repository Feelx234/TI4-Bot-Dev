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
    /// `other` choices per seat in the fake world (this round).
    pub other: [u8; MAXSEATS],
    /// Influence left per seat for bought Leadership tokens (the root's spendable influence and trade goods).
    pub infl: [i32; MAXSEATS],
    /// Fake turns taken per option (diagnostics).
    pub taken: [u32; 5],
    /// The searching seat's action-menu answers in the fake world (its own turns, passes included).
    pub own_turns: u32,
    /// Tokens the fake world gave: [Leadership primary free, primary bought, secondary bought].
    pub lead_tokens: [u32; 3],
}

/// The fake menu's parameters (seat keys of the search; `docs/FAKE_MENU_SPEC.md` for the calibration).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FakeCfg {
    /// `other` at most this many times per seat and round.
    pub k_other: u8,
    /// Expected tokens a seat buys at its own Leadership primary (past the free 3).
    pub lead_primary_buy: f32,
    /// Probability that a fake seat follows the searching seat's Leadership.
    pub lead_follow_p: f32,
    /// Expected tokens a follower buys.
    pub lead_follow_buy: f32,
    /// Option weights of the opponent policy (tactical, s1, s2, other, pass); all equal: uniform over the legal options.
    pub weights: [f32; 5],
}

impl Default for FakeCfg {
    fn default() -> Self {
        // docs/STUDY_VP_PACE.md / docs/MCTS_RB_TOKENS.md (rule bots v9/v10, S2 flags): primary windows bought 822 tokens in 693 (1.19;
        // 1.28 in the multi-buy bench), secondary windows with a purchase 2.6-2.95 tokens; secondary purchases per seat-round 1.8 with
        // Leadership played about once a round: 3 followers x p x 2.8 = 1.8 x 4 / 3 gives p about 0.85.
        Self { k_other: 2, lead_primary_buy: 1.25, lead_follow_p: 0.85, lead_follow_buy: 2.8, weights: [1.0; 5] }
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
    let mut p = [0.0f32; 5];
    for i in 0..5 {
        if l[i] {
            p[i] = cfg.weights[i].max(0.0);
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

/// Bought tokens: the expectation rounded by `u`, capped by the influence left (3 per token), the influence spent.
fn buy(pos: &mut Position, seat: u8, expected: f32, u: f64) -> i32 {
    let s = usize::from(seat).min(MAXSEATS - 1);
    let left = pos.fake_book().infl[s];
    let n = round_stochastic(expected, u).min(left / 3).max(0);
    pos.fake_book_mut().infl[s] -= 3 * n;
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
            let n = buy(pos, seat, cfg.lead_primary_buy, u_buy);
            pos.gain_tactic(seat, 3 + n);
            let b = pos.fake_book_mut();
            b.lead_tokens[0] += 3;
            b.lead_tokens[1] += n as u32;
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
                let n = buy(pos, seat, cfg.lead_follow_buy, u_buy);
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
