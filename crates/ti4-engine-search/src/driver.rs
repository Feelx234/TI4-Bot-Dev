//! The core driver (`docs/MCTS_BOT_PLAN.md` 4.4): a whole game through [`Position`], every seat a [`SeatAgent`], the game's own streams
//! answering the dice ([`crate::Mode::Play`]). With the rule bot at every seat it is the product's game.

use crate::Outcome;
use crate::agent::{Answer, Applied, SeatAgent};
use crate::position::{Node, Position};

/// When a game is stopped unfinished.
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    pub max_steps: usize,
    pub max_rounds: u32,
}

impl Default for Limits {
    fn default() -> Self {
        Self { max_steps: 20_000, max_rounds: 30 }
    }
}

/// How a game ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ended {
    pub outcome: Outcome,
    pub steps: usize,
    pub decisions: usize,
    pub error: Option<String>,
}

/// One answered question of a recorded game: what a replay gives back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Record {
    pub seat: u8,
    pub answer: Answer,
}

/// Play `pos` on with `agents[seat]` answering the questions of each seat, to the end or the limits. `record` receives every answer
/// in order (a replay of it through [`replay`] is the same game). `observe`: every agent is told every answer and every roll (off for
/// agents that keep no tree: it costs a clone of the answer per seat).
/// Watchdog of a game (the harness flags `--game-timeout SECS` and `--max-decisions N`, default off): a game that runs longer or answers more
/// questions than the cap ends with an error instead of hanging a worker (the v5c hang of 2026-11-15: a rule-bot answer loop under the v9 heuristics).
static WATCHDOG: std::sync::OnceLock<(u64, u64)> = std::sync::OnceLock::new();
/// `TI4_STEP_TRACE=N`: from decision N on, print every decision (seat, ask, answer) to stderr (diagnosis of a loop).
static TRACE_FROM: std::sync::OnceLock<Option<usize>> = std::sync::OnceLock::new();

/// Set the watchdog (seconds of wall time per game, decisions per game; 0 = off).
pub fn set_watchdog(secs: u64, decisions: u64) {
    let _ = WATCHDOG.set((secs, decisions));
}

thread_local! {
    /// The wall-clock deadline of the game this thread plays (`--game-timeout`, set by [`play`]; `None`: off). Long loops inside one
    /// decision (the MCTS simulation loop) poll [`past_deadline`] so a hung decision ends the game with a timeout (docs/MCTS_HUNG_GAMES.md).
    static DEADLINE: std::cell::Cell<Option<std::time::Instant>> = const { std::cell::Cell::new(None) };
}

/// Whether the game this thread plays is past its `--game-timeout` deadline (always false with the watchdog off or outside [`play`]).
#[must_use]
pub fn past_deadline() -> bool {
    DEADLINE.with(|d| d.get().is_some_and(|t| std::time::Instant::now() >= t))
}

/// Set (or clear) this thread's deadline; restored to the previous one on drop.
pub struct DeadlineGuard(Option<std::time::Instant>);

impl DeadlineGuard {
    #[must_use]
    pub fn set(at: Option<std::time::Instant>) -> Self {
        Self(DEADLINE.with(|d| d.replace(at)))
    }
}

impl Drop for DeadlineGuard {
    fn drop(&mut self) {
        DEADLINE.with(|d| d.set(self.0));
    }
}

/// The error of a game stopped by the deadline inside a decision (the result line's `error` starts with "timeout").
pub const TIMEOUT_ERROR: &str = "timeout";

pub fn play(pos: &mut Position, agents: &mut [Box<dyn SeatAgent>], limits: Limits, observe: bool, mut record: impl FnMut(&Position, &Record)) -> Ended {
    let mut error = None;
    let mut recent: Vec<(u8, String, String)> = Vec::new();
    let started = std::time::Instant::now();
    let (wd_secs, wd_decisions) = WATCHDOG.get().copied().unwrap_or((0, 0));
    let _deadline = DeadlineGuard::set((wd_secs > 0).then(|| started + std::time::Duration::from_secs(wd_secs)));
    let trace_from = *TRACE_FROM.get_or_init(|| std::env::var("TI4_STEP_TRACE").ok().and_then(|v| v.parse().ok()));
    loop {
        if pos.steps() >= limits.max_steps || pos.round() > limits.max_rounds {
            break;
        }
        if (wd_secs > 0 && started.elapsed().as_secs() >= wd_secs) || (wd_decisions > 0 && pos.decisions() as u64 >= wd_decisions) {
            error = Some(format!("watchdog: {} s, {} decisions, round {}", started.elapsed().as_secs(), pos.decisions(), pos.round()));
            break;
        }
        match pos.node() {
            Node::End => break,
            Node::Failed(why) => {
                error = Some(why.to_owned());
                break;
            }
            Node::Chance(req) => {
                error = Some(format!("a chance request in play: {req:?} (a search position was handed to the driver)"));
                break;
            }
            Node::Decide(choice) => {
                let seat = choice.actor.0;
                let Some(agent) = agents.get_mut(usize::from(seat)) else {
                    error = Some(format!("no agent for seat {seat}"));
                    break;
                };
                let choice = choice.clone();
                let decision = match agent.decide(pos, &choice) {
                    Ok(_) if past_deadline() => {
                        // A decision that ran past the deadline (a search cut short by it): the game ends here, never on its answer.
                        error = Some(format!("{TIMEOUT_ERROR}: {} s in a decision of seat {seat}, {} decisions, round {}", started.elapsed().as_secs(), pos.decisions(), pos.round()));
                        break;
                    }
                    Ok(d) => d,
                    Err(e) => {
                        error = Some(if past_deadline() { format!("{TIMEOUT_ERROR}: {} s in a decision of seat {seat} ({e}), {} decisions, round {}", started.elapsed().as_secs(), pos.decisions(), pos.round()) } else { e });
                        break;
                    }
                };
                let ask = format!("{:?}", choice.ask);
                // Loop guard (v5c hang 2026-11-15): a reaction window whose slot is answered with the same ability again and again while the follow-up card
                // choice is declined (state unchanged, the window offers the slot again) is a cycle; the third identical answer becomes the window's decline.
                let mut decision = decision;
                if matches!(choice.ask, ti4_engine_core::choice::Ask::Reaction(_)) {
                    let key = (seat, ask.clone(), format!("{:?}", decision.answer));
                    if recent.iter().filter(|r| **r == key).count() >= 2
                        && let Some(i) = choice.decline_index()
                    {
                        decision.answer = Answer::Index(i);
                    }
                    recent.push(key);
                    if recent.len() > 8 {
                        recent.remove(0);
                    }
                }
                let answer = decision.answer.clone();
                let logging = crate::answerlog::active();
                if trace_from.is_some_and(|n| pos.decisions() >= n) {
                    eprintln!("trace d{} seat {seat} round {} ask {ask} answer {answer:?}", pos.decisions(), pos.round());
                }
                let pick = if observe { pos.resolve(&answer) } else { None };
                if let Err(e) = pos.apply(decision) {
                    error = Some(format!("seat {seat}: {e} (ask {ask}, answer {answer:?})"));
                    break;
                }
                if logging {
                    crate::answerlog::note(&choice, &answer);
                }
                let rec = Record { seat, answer };
                record(pos, &rec);
                if observe {
                    let applied = Applied::Decision { seat, answer: rec.answer.clone(), choice: Box::new(choice), pick };
                    for a in agents.iter_mut() {
                        a.observe(pos, &applied);
                    }
                    for (request, faces) in pos.rolled().to_vec() {
                        let applied = Applied::Chance { request, faces };
                        for a in agents.iter_mut() {
                            a.observe(pos, &applied);
                        }
                    }
                }
            }
        }
    }
    if error.is_none() && crate::answerlog::active() {
        crate::answerlog::finish(pos);
    }
    Ended { outcome: pos.outcome(), steps: pos.steps(), decisions: pos.decisions(), error }
}

/// Replay recorded answers on `pos` (a fresh start of the same game): the same game, answer for answer.
///
/// # Errors
/// The first answer that is not taken, with its number.
pub fn replay(pos: &mut Position, records: &[Record]) -> Result<(), String> {
    for (i, r) in records.iter().enumerate() {
        match pos.node() {
            Node::Decide(choice) if choice.actor.0 == r.seat => {}
            other => return Err(format!("answer {i}: the game waits for {other:?}, the record is seat {}", r.seat)),
        }
        let result = match &r.answer {
            Answer::Pick(p) => pos.answer(*p),
            Answer::Index(k) => pos.answer_index(*k),
            Answer::Id(id) => pos.answer_id(id),
        };
        result.map_err(|e| format!("answer {i}: {e}"))?;
    }
    Ok(())
}
