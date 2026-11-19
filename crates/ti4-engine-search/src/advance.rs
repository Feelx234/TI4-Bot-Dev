//! Depth-first helpers: play a search position on to the next point the tree branches on.

use ti4_chance::Request;
use ti4_engine_core::choice::{Choice, Origin};

use crate::agent::{Answer, SeatAgent};
use crate::chance::{SearchRng, is_hit_node};
use crate::position::{Node, Position, SearchError};

/// The default rule for the asks the tree decides (`docs/MCTS_BOT_PLAN.md` 2.2, `ti4_mcts_features::kind`): the draft, the action menu,
/// the closing menu, the activation (and Thunder's Edge Warfare's free one), each movement, scoring and Imperial's point, with at least
/// two legal answers, and never a question an action card asks (the search plays on past action cards without branching).
#[must_use]
///
/// The new kinds of docs/MCTS_NEWKINDS.md (searched only inside a seat's `kind::scope`) are tree decisions under an action card too: the
/// action-card targets and Skilled Retreat are such questions.
pub fn default_tree(pos: &Position, choice: &Choice) -> bool {
    !crate::dummy::is_dummy(choice.actor.0)
        && ti4_mcts_features::kind::tree_kind_of(choice).is_some_and(|k| k.is_new() || !matches!(choice.ctx.origin, Origin::ActionCard(_)))
        && pos.legal().len() >= 2
}

/// Identical non-decline answers to one reaction window in a row (only card questions between them) after which the window is declined
/// instead: [`CycleGuard`].
pub const CYCLE_LIMIT: u32 = 16;

/// The search's guard against a reaction-window cycle (docs/MCTS_HUNG_GAMES.md): a seat picks the window's repeatable action-card slot,
/// declines the card the slot then asks for (nothing changes), the window offers the slot again, and so on without end; every answer
/// replays the window, so the loop also slows down quadratically and pins a worker inside one decision. The game driver has its own
/// guard (`driver::play`, the third identical answer); inside a search (the rule-bot delegate, round mode's minor answers) nothing broke
/// the cycle. The guard counts, per seat, identical non-decline answers to an equal reaction question with only reaction and card
/// questions in between (any other question resets every seat, the seat's own decline its count) and turns the answer after [`CYCLE_LIMIT`] of them into the window's decline. A legal sequence
/// of plays into one window is bounded by the cards in hand, far below the limit, so a search that never cycles is unchanged.
#[derive(Debug, Default, Clone)]
pub struct CycleGuard {
    /// Per seat: its last non-decline reaction answer and how many identical ones it gave in a row. Per seat because the window
    /// re-asks the other seats after every pick (their declines are part of the cycle, not progress).
    seats: [(Option<(Choice, Answer)>, u32); 8],
    /// How often the guard declined a window.
    pub fired: u64,
}

impl CycleGuard {
    /// `answer` to `choice`, or the decline when it continues a cycle.
    pub fn answer(&mut self, choice: &Choice, answer: Answer) -> Answer {
        use ti4_engine_core::choice::Ask;
        match choice.ask {
            Ask::Reaction(_) => {}
            Ask::Cards(_) => return answer,
            _ => {
                if self.seats.iter().any(|s| s.1 > 0) {
                    self.seats = Default::default();
                }
                return answer;
            }
        }
        let Some(slot) = self.seats.get_mut(usize::from(choice.actor.0)) else { return answer };
        let Some(decline) = choice.decline_index() else { return answer };
        let declines = match &answer {
            Answer::Index(i) => *i == decline,
            Answer::Id(id) => id == "decline",
            Answer::Pick(p) => choice.pick(decline) == Some(*p),
        };
        if declines {
            *slot = (None, 0);
            return answer;
        }
        if slot.0.as_ref().is_some_and(|(c, a)| c == choice && *a == answer) {
            slot.1 += 1;
        } else {
            *slot = (Some((choice.clone(), answer.clone())), 1);
        }
        if slot.1 > CYCLE_LIMIT {
            *slot = (None, 0);
            self.fired += 1;
            return Answer::Index(decline);
        }
        answer
    }

    /// [`Self::answer`] for an option index.
    pub fn index(&mut self, choice: &Choice, at: usize) -> usize {
        match self.answer(choice, Answer::Index(at)) {
            Answer::Index(i) => i,
            _ => at,
        }
    }
}

/// Where [`advance_to_tree_decision`] stopped.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Halt {
    /// A question the tree decides ([`Position::choice`]).
    Tree,
    /// A chance node ([`Rules::chance_node`]); answer it with `Position::answer_chance`.
    Chance(Request),
    /// The game is over ([`Position::outcome`]).
    End,
}

/// What the search branches on.
#[derive(Clone, Copy)]
pub struct Rules {
    /// The questions that are tree decisions (else the delegate answers).
    pub tree: fn(&Position, &Choice) -> bool,
    /// The chance requests that are chance nodes (else answered once from the search's own stream).
    pub chance_node: fn(&Request) -> bool,
    /// A tree question with a single legal answer is answered at once (never a node).
    pub skip_single: bool,
    /// At most this many answers are given before giving up (a stalled game).
    pub max_answers: usize,
}

impl Default for Rules {
    fn default() -> Self {
        Self { tree: default_tree, chance_node: is_hit_node, skip_single: true, max_answers: 200_000 }
    }
}

/// What one call answered on the way.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Walked {
    /// Questions the delegate answered.
    pub delegated: usize,
    /// Tree questions with one legal answer, answered at once.
    pub single: usize,
    /// Chance requests answered from the search stream.
    pub sampled: usize,
}

/// Play `pos` on until a tree decision, a chance node or the end. On the way: the questions the tree does not decide go to `delegate`
/// (the rule bot inside the search), a tree question with one answer is taken, and a chance request that is no node is answered with
/// faces from `rng`. In [`crate::Mode::Play`] no chance request is seen (the game's streams answer them); a search uses a
/// `Position::fork_search` copy.
///
/// # Errors
/// A delegate error, a failed position, or more than `rules.max_answers` answers.
pub fn advance_to_tree_decision(pos: &mut Position, delegate: &mut dyn SeatAgent, rng: &mut SearchRng, rules: &Rules) -> Result<(Halt, Walked), SearchError> {
    advance_guarded(pos, delegate, rng, rules, &mut CycleGuard::default())
}

/// [`advance_to_tree_decision`] with the caller's [`CycleGuard`] (a cycle whose answers alternate between the caller and the delegate)
/// and the game's deadline (`driver::past_deadline`: a timeout error).
///
/// # Errors
/// As [`advance_to_tree_decision`]; past the deadline, a failure that starts with "timeout".
pub fn advance_guarded(pos: &mut Position, delegate: &mut dyn SeatAgent, rng: &mut SearchRng, rules: &Rules, guard: &mut CycleGuard) -> Result<(Halt, Walked), SearchError> {
    let mut walked = Walked::default();
    for _ in 0..rules.max_answers {
        if crate::driver::past_deadline() {
            return Err(SearchError::Failed(format!("{}: the game's deadline passed inside a search", crate::driver::TIMEOUT_ERROR)));
        }
        match pos.node() {
            Node::End => return Ok((Halt::End, walked)),
            Node::Failed(why) => return Err(SearchError::Failed(why.to_owned())),
            Node::Chance(req) => {
                if (rules.chance_node)(&req) {
                    return Ok((Halt::Chance(req), walked));
                }
                let faces = rng.sample(&req);
                pos.answer_chance(faces)?;
                walked.sampled += 1;
            }
            Node::Decide(choice) => {
                if (rules.tree)(pos, choice) {
                    return Ok((Halt::Tree, walked));
                }
                if rules.skip_single && ti4_mcts_features::kind::tree_kind_of(choice).is_some() && pos.legal().len() == 1 {
                    pos.answer_index(0)?;
                    walked.single += 1;
                    continue;
                }
                let choice = choice.clone();
                let mut decision = delegate.decide(pos, &choice).map_err(SearchError::Failed)?;
                decision.answer = guard.answer(&choice, decision.answer);
                pos.apply(decision)?;
                walked.delegated += 1;
            }
        }
    }
    Err(SearchError::Failed(format!("no tree decision within {} answers", rules.max_answers)))
}

/// Play `pos` to the end with `delegate` answering every question and `rng` every chance request (a rollout). Returns the answers
/// given.
///
/// # Errors
/// As [`advance_to_tree_decision`].
pub fn rollout(pos: &mut Position, delegate: &mut dyn SeatAgent, rng: &mut SearchRng, max_answers: usize) -> Result<usize, SearchError> {
    let mut guard = CycleGuard::default();
    for n in 0..max_answers {
        if crate::driver::past_deadline() {
            return Err(SearchError::Failed(format!("{}: the game's deadline passed inside a rollout", crate::driver::TIMEOUT_ERROR)));
        }
        match pos.node() {
            Node::End => return Ok(n),
            Node::Failed(why) => return Err(SearchError::Failed(why.to_owned())),
            Node::Chance(req) => {
                let faces = rng.sample(&req);
                pos.answer_chance(faces)?;
            }
            Node::Decide(choice) => {
                let choice = choice.clone();
                let mut decision = delegate.decide(pos, &choice).map_err(SearchError::Failed)?;
                decision.answer = guard.answer(&choice, decision.answer);
                pos.apply(decision)?;
            }
        }
    }
    Err(SearchError::Failed(format!("not over within {max_answers} answers")))
}
