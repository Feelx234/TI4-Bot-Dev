//! The forkable position and its step machine.
//!
//! The step is `ti4_engine::native::native_step` (the product), cut at every question like `live::pull` (lane C5), on the core alone:
//!
//! | `native_step` | here |
//! |---|---|
//! | `env_with_plays` at the start of the step | [`Cursor::step_env`], built when the step begins (`Rc`: shared by the forks, never changed) |
//! | up to 8 reconcile runs (`live_reconcile`), unless the glue flag is set; stop after a run that finished without a job left open | [`Phase::Reconcile`] |
//! | the arm (`step_arm`, `live_step`) | [`Phase::Arm`] |
//! | a run (`live_step_inner`): combat texts minted, `ask`, else `advance(None)`; answers; a question asked from inside the answer belongs to the run | [`Position::begin_run`], [`Position::resume`], [`Cursor::run_env`], [`Cursor::fresh`] |
//! | `run_live`: the staged events dropped at a table without a faction module | [`Position::after_run`] |
//! | the lone draft card answered without the decider (`LoneCard` / the table's `auto_resolve`), counted as asked | [`Position::stop_at`] |
//! | the hand-overs (`after_arm`), the code table, the glue flag of the next step | [`Position::commit`] |
//!
//! The wrapper's presentation (the string mirror, events, rolls, journal, observers, the auto-paid and skipped-seat notes) is not made:
//! none of it feeds the game.

use std::rc::Rc;

use ti4_chance::{Faces, Request};
use ti4_engine::live::{self, Cx};
use ti4_engine::render::Render;
use ti4_engine::wire::choice::Choice as WireChoice;
use ti4_engine_chance::{Mode, chance_asked};
use ti4_engine_core::choice::{Ask, Choice, Pick, strategy, turn as cturn};
use ti4_engine_core::driver::live::{AskFn, Asking, Env, Live, LiveError, LiveFn, Out, ask_arm_fn, is_open, live_arm};
use ti4_engine_core::driver::session::{Arm, AskArm, Facts, live_ask_arm, step_arm};
use ti4_engine_core::driver::turn::{self, TurnFlowWin};
use ti4_engine_core::generated::Agenda;
use ti4_engine_core::seen::Seen;
use ti4_engine_core::state::{CoreState, DriverFlags, WindowKind};

use crate::agent::{Answer, Decision};
use crate::table::Table;
use crate::{BotMemory, Outcome};

/// The most reconcile runs a step makes before its arm (`native_step`'s loop).
const RECONCILE_ROUNDS: u8 = 8;

/// What the game waits for.
#[derive(Debug, Clone, Copy)]
pub enum Node<'p> {
    /// A question of `choice.actor`.
    Decide(&'p Choice),
    /// A chance request (only in [`Mode::Search`]): answer it with [`Position::answer_chance`].
    Chance(Request),
    /// The game is over.
    End,
    /// The position failed (a core error or a panic); it cannot go on.
    Failed(&'p str),
}

/// Why an answer was not applied.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SearchError {
    /// The answer is no option of the question; the position is unchanged.
    Illegal,
    /// The position does not wait for this kind of answer (a pick at a chance request, faces at a question, anything at the end).
    NotAsking,
    /// The core failed while running on (the position is now [`Node::Failed`]).
    Failed(String),
}

impl std::fmt::Display for SearchError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Illegal => f.write_str("the answer is no option of the question"),
            Self::NotAsking => f.write_str("the position does not wait for this answer"),
            Self::Failed(why) => write!(f, "the game failed: {why}"),
        }
    }
}

impl std::error::Error for SearchError {}

/// Where the step is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    /// Between two steps.
    Boundary,
    /// Reconcile run `round` of the step; `left_open`: a turn job was open when it began.
    Reconcile { round: u8, left_open: bool },
    /// The run of the step's arm.
    Arm(Arm),
}

/// The step's own data between two calls (all of it immutable or `Copy`: a fork shares the `Env`s).
#[derive(Clone)]
struct Cursor {
    phase: Phase,
    /// The step's `Env` (built from the position the step began in).
    step_env: Option<Rc<Env<'static>>>,
    /// The run's `Env`: the step's with the combat texts of the position the run began in.
    run_env: Option<Rc<Env<'static>>>,
    /// The run's current segment began without an answer (the run's first call, and the chance answers after it): its question is the
    /// run's whatever its nesting. After an answer, only a question from inside the answer belongs to the run.
    fresh: bool,
    /// The questions the arm's run put (`StepOut::asked` of the arm; the glue flag reads it).
    arm_asked: usize,
}

/// The stop the position stands at.
#[derive(Clone)]
enum Stop {
    Decide(Rc<Asking>),
    Chance(Rc<Asking>, Request),
    End,
    Failed(Rc<str>),
}

/// A game cut at its next stop. See the crate doc.
pub struct Position {
    table: Rc<Table>,
    core: CoreState,
    render: Render,
    mode: Mode,
    cursor: Cursor,
    stop: Stop,
    steps: usize,
    decisions: usize,
    bot_memory: Rc<BotMemory>,
    /// The chance requests the last call answered in [`Mode::Play`] (from the streams), with their faces.
    rolled: Vec<(Request, Faces)>,
    /// Lane C8: the agendas each seat put back on the agenda deck with Politics in this line of play (the placer knows where they are;
    /// [`crate::determinize`] keeps them in place for that seat). Not part of the game: not compared by [`Self::differences`].
    placed: Rc<Vec<(ti4_engine_core::Seat, Agenda)>>,
    /// The solo line's counters (`crate::dummy`): own turns and actions per round, the clock, the win stamp.
    clock: crate::dummy::Clock,
    /// The fake opponent menu's bookkeeping (`crate::fake`; off in every real game).
    fake: crate::fake::FakeBook,
}

fn glued(arm: Arm) -> bool {
    matches!(arm, Arm::TurnPrelude | Arm::StrategyAnnounce)
}

fn after_glue(core: &CoreState) -> bool {
    core.pending().driver.has(DriverFlags::AFTER_GLUE)
}

fn set_after_glue(core: &mut CoreState, on: bool) {
    if after_glue(core) != on {
        core.pending_mut().driver.set(DriverFlags::AFTER_GLUE, on);
    }
}

/// `Game::legal_options().is_some()` on a bare core (`native_step`'s `asks_of`).
fn asks_of(core: &CoreState) -> bool {
    if is_open::<TurnFlowWin>(core) {
        return true;
    }
    let facts = Facts::of_core(core, false);
    match live_ask_arm(&facts) {
        AskArm::None | AskArm::Nothing => false,
        AskArm::Draft => turn::draft::question(core).is_some(),
        AskArm::StartingTech | AskArm::LeaderFollowers | AskArm::EventScoring | AskArm::Scoring | AskArm::Tokens | AskArm::Voting | AskArm::Diplomacy | AskArm::Aftermath | AskArm::AgendaTalks | AskArm::Tactical => true,
        AskArm::Secondary | AskArm::Closing | AskArm::Trade | AskArm::ActionMenu => core.meta().active.is_some() && !ti4_engine_core::driver::turn_flow::all_passed(core),
    }
}

/// The position a question is asked in (a nested question's own, else the one a question from inside a step carries, else the live core).
fn asked_in<'a>(asking: &'a Asking, core: &'a CoreState) -> &'a CoreState {
    asking.nested.as_ref().map(|(_, at)| &**at).or(asking.at.as_deref()).unwrap_or(core)
}

fn panic_text(p: &(dyn std::any::Any + Send)) -> String {
    p.downcast_ref::<String>().cloned().or_else(|| p.downcast_ref::<&str>().map(|s| (*s).to_owned())).unwrap_or_default()
}

/// What a run did after a call.
enum Flow {
    /// The position stands at a stop.
    Stopped,
    /// The run is over; `finished`: its window ended.
    RunEnded { finished: bool },
}

impl Position {
    /// The game at `core` (a step boundary), run on to its first stop, in [`Mode::Play`].
    pub(crate) fn open(table: Rc<Table>, core: CoreState, render: Render) -> Self {
        let mut pos = Self {
            table,
            core,
            render,
            mode: Mode::Play,
            cursor: Cursor { phase: Phase::Boundary, step_env: None, run_env: None, fresh: true, arm_asked: 0 },
            stop: Stop::End,
            steps: 0,
            decisions: 0,
            bot_memory: Rc::new(BotMemory::default()),
            rolled: Vec::new(),
            placed: Rc::new(Vec::new()),
            clock: crate::dummy::Clock::default(),
            fake: crate::fake::FakeBook::default(),
        };
        pos.guarded(|p| {
            let flow = p.begin_step()?;
            p.run_on(flow)
        });
        pos
    }

    // ---------------------------------------------------------------------------------------------------------------------------------
    // Reading
    // ---------------------------------------------------------------------------------------------------------------------------------

    /// What the game waits for.
    #[must_use]
    pub fn node(&self) -> Node<'_> {
        match &self.stop {
            Stop::Decide(a) => Node::Decide(&a.choice),
            Stop::Chance(_, req) => Node::Chance(*req),
            Stop::End => Node::End,
            Stop::Failed(why) => Node::Failed(why),
        }
    }

    /// The question waiting for an answer, if any.
    #[must_use]
    pub fn choice(&self) -> Option<&Choice> {
        match &self.stop {
            Stop::Decide(a) => Some(&a.choice),
            _ => None,
        }
    }

    /// The legal answers of the question, one per option in option order (`Choice::pick`: for a multi-pick the set that pays with that atom
    /// first; option `i` of the wire form is answer `i`). Empty when nothing is asked.
    #[must_use]
    pub fn legal(&self) -> Vec<Pick> {
        self.choice().map_or_else(Vec::new, |c| (0..c.opts.len()).filter_map(|i| c.pick(i)).collect())
    }

    /// Up to `limit` legal answers, a multi-pick's whole sets included (`Choice::answers`).
    #[must_use]
    pub fn answers(&self, limit: usize) -> Vec<Pick> {
        self.choice().map_or_else(Vec::new, |c| c.answers(limit))
    }

    /// The question as the product's table shows it (the rule bot's input; option `i` is `choice().opts[i]`). Rendering mints texts into
    /// the code table, as the product does for every question it puts: a caller that renders some questions and not others plays the same
    /// game with other code numbers.
    #[must_use]
    pub fn rendered(&self) -> Option<WireChoice> {
        let Stop::Decide(asking) = &self.stop else { return None };
        let env = self.cursor.step_env.as_ref()?;
        let cx = Cx::new(&self.render, env);
        Some(live::render_asking(&cx, &self.core, asking))
    }

    /// What the actor of the question may see, in the position the question is asked in (for a nested question: the position the core
    /// rolled back to). `None` when nothing is asked.
    #[must_use]
    pub fn seen(&self) -> Option<Seen<'_>> {
        let Stop::Decide(asking) = &self.stop else { return None };
        // A nested question sees the event of its window (public: announced), e.g. a played card's declarations at rules 37.
        Some(Seen::new(asked_in(asking, &self.core), self.table.kernel, asking.choice.actor).with_window(asking.nested.as_ref().map(|(f, _)| &f.event)))
    }

    /// What `seat` may see in the live position.
    #[must_use]
    pub fn seen_for(&self, seat: ti4_engine_core::Seat) -> Seen<'_> {
        Seen::new(&self.core, self.table.kernel, seat)
    }

    /// The core state (read-only; the MCTS waste detectors read the production and structure rules from it).
    #[must_use]
    pub const fn core(&self) -> &CoreState {
        &self.core
    }

    /// The game's tables.
    #[must_use]
    pub fn table(&self) -> &Table {
        &self.table
    }

    /// The table, shared.
    #[must_use]
    pub fn table_rc(&self) -> Rc<Table> {
        Rc::clone(&self.table)
    }

    #[must_use]
    pub const fn mode(&self) -> Mode {
        self.mode
    }

    /// Steps committed (the product's `Game::steps`).
    #[must_use]
    pub const fn steps(&self) -> usize {
        self.steps
    }

    /// Questions answered (a chance answer and the lone draft card are not counted): the rule bot's decision index of the next question.
    #[must_use]
    pub const fn decisions(&self) -> usize {
        self.decisions
    }

    #[must_use]
    pub fn round(&self) -> u32 {
        self.core.meta().round
    }

    /// Victory points in seat order.
    #[must_use]
    pub fn vp(&self) -> Vec<i16> {
        self.core.players().iter().map(|p| p.econ.victory_points).collect()
    }

    /// Whether the game is over (or failed).
    #[must_use]
    pub const fn is_terminal(&self) -> bool {
        matches!(self.stop, Stop::End | Stop::Failed(_))
    }

    /// The points, and the winner once the game is over.
    #[must_use]
    pub fn outcome(&self) -> Outcome {
        let vp = self.vp();
        let finished = self.core.meta().finished;
        let winner = finished
            .then(|| {
                let best = vp.iter().copied().max()?;
                let order = ti4_engine_core::query::seats::initiative_order(&self.core);
                order.iter().map(|s| usize::from(s.0)).find(|&i| vp.get(i) == Some(&best)).or_else(|| vp.iter().position(|&v| v == best))
            })
            .flatten();
        Outcome { finished, round: self.round(), vp, winner }
    }

    /// The rule bot's movement memory as this position's line of play left it.
    #[must_use]
    pub fn bot_memory(&self) -> &BotMemory {
        &self.bot_memory
    }

    /// The chance requests the last answer resolved from the streams ([`Mode::Play`] only), with their faces.
    #[must_use]
    pub fn rolled(&self) -> &[(Request, Faces)] {
        &self.rolled
    }

    /// How far each random stream was drawn (positions, never keys: nothing of the future can be read from it). For checks that a search
    /// leaves the game's streams alone.
    #[must_use]
    pub fn stream_positions(&self) -> Vec<(ti4_chance::Domain, u128)> {
        self.core.rng.positions().collect()
    }

    /// A hash of the position (the core's `Debug` text, the streams' positions included, and the step's place): equal positions hash equal.
    /// O(game) (the ledgers are printed): for tests and replay checks, not for a transposition table.
    #[must_use]
    pub fn state_hash(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        format!("{:?}", self.core).hash(&mut h);
        format!("{:?}", self.cursor.phase).hash(&mut h);
        (self.cursor.fresh, self.cursor.arm_asked, self.steps).hash(&mut h);
        if let Stop::Decide(a) | Stop::Chance(a, _) = &self.stop {
            format!("{:?}", a.choice).hash(&mut h);
        }
        h.finish()
    }

    /// A hash of the core's `Debug` text alone (the MCTS lab's position compares with it).
    #[must_use]
    pub fn core_hash(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        format!("{:?}", self.core).hash(&mut h);
        h.finish()
    }

    /// The core (this crate's tests: the streams are read there, never by the API).
    #[cfg(test)]
    pub(crate) const fn core_for_tests(&self) -> &CoreState {
        &self.core
    }

    /// The position as the string `GameState` JSON (what the product's fingerprint hashes: `NativeGame::fingerprint`).
    ///
    /// # Errors
    /// A position the materialiser cannot show.
    pub fn materialized_json(&self) -> Result<String, String> {
        let state = ti4_engine::core_sync::materialize::materialize(&self.core, &self.table.cx, &self.table.base).map_err(|e| e.to_string())?;
        serde_json::to_value(&state).map(|v| v.to_string()).map_err(|e| e.to_string())
    }

    /// Whether `other` is the same position (the core, the step's place, the stop, the counters). The core is compared with `==`, which
    /// reads the code numbers: two lines of play that rendered different questions are equal games with unequal positions.
    #[must_use]
    pub fn same_as(&self, other: &Self) -> bool {
        self.differences(other).is_empty()
    }

    /// The parts in which `other` differs (empty: the same position).
    #[must_use]
    pub fn differences(&self, other: &Self) -> Vec<&'static str> {
        let mut out = Vec::new();
        if self.core != other.core {
            out.push("core");
        }
        if self.cursor.phase != other.cursor.phase || self.cursor.fresh != other.cursor.fresh || self.cursor.arm_asked != other.cursor.arm_asked {
            out.push("step");
        }
        let stop = |s: &Stop| match s {
            Stop::Decide(a) => format!("decide {:?} {:?}", a.choice, a.nested.as_ref().map(|(f, at)| (format!("{f:?}"), at.ledger.events.len()))),
            Stop::Chance(a, r) => format!("chance {r:?} {:?}", a.choice),
            Stop::End => "end".to_owned(),
            Stop::Failed(w) => format!("failed {w}"),
        };
        if stop(&self.stop) != stop(&other.stop) {
            out.push("stop");
        }
        if (self.steps, self.decisions) != (other.steps, other.decisions) {
            out.push("counters");
        }
        if *self.bot_memory != *other.bot_memory {
            out.push("bot memory");
        }
        if self.mode != other.mode {
            out.push("mode");
        }
        out
    }

    // ---------------------------------------------------------------------------------------------------------------------------------
    // Forking
    // ---------------------------------------------------------------------------------------------------------------------------------

    /// Other dice from here on.
    pub fn reseed_chance(&mut self, salt: u64) {
        self.core.rng.reseed(salt);
    }

    /// An independent copy in the same mode: the core cloned (shared slices, `Cow`), the renderer copied warm, the step's data and the
    /// question shared (`Rc`, immutable).
    #[must_use]
    pub fn fork(&self) -> Self {
        Self {
            table: Rc::clone(&self.table),
            core: self.core.clone(),
            render: self.render.fork_warm(),
            mode: self.mode,
            cursor: self.cursor.clone(),
            stop: self.stop.clone(),
            steps: self.steps,
            decisions: self.decisions,
            bot_memory: Rc::clone(&self.bot_memory),
            rolled: Vec::new(),
            placed: Rc::clone(&self.placed),
            clock: self.clock,
            fake: self.fake,
        }
    }

    /// The parts of a fork one by one, cloned and dropped (the bench's bytes per part): 0 the core, 1 the renderer's warm copy, 2 a cold
    /// renderer (`Render::new` + the code table), 3 the step's data and the question.
    #[doc(hidden)]
    pub fn clone_part_for_bench(&self, part: u8) {
        match part {
            0 => drop(self.core.clone()),
            1 => drop(self.render.fork_warm()),
            2 => drop(Render::new(self.table.seats.clone()).with_factions(self.table.factions.clone()).with_codes(self.render.codes_snapshot())),
            _ => drop((self.cursor.clone(), self.stop.clone())),
        }
    }

    /// [`Self::fork`] in [`Mode::Search`]: from here on every chance request stops the run and is answered by the caller; the streams are
    /// never read or moved.
    #[must_use]
    pub fn fork_search(&self) -> Self {
        let mut f = self.fork();
        f.mode = Mode::Search;
        f
    }

    /// Lane C7: drop what no rule reads of the ledgers (a search position only). Kept: the last event (`turn::inline::last_plain_is`
    /// reads it) and the dice rows (the barrage and Space Cannon windows read the rows after a mark they took, the mark is an absolute
    /// count). Dropped: the older events and the victory-point and relic rows (output only). The game goes on identically; the
    /// materialised position and the hash do not (they print the ledgers).
    pub fn trim_ledger(&mut self) {
        let last = self.core.ledger.events.last().cloned();
        self.core.ledger.events = last.into_iter().collect();
        self.core.ledger.vp = ti4_engine_core::containers::Log::new();
        self.core.ledger.relics = ti4_engine_core::containers::Log::new();
    }

    /// The bytes the ledgers of this position hold (the records' inline size; shared chunks counted in full).
    #[must_use]
    pub fn ledger_bytes(&self) -> [usize; 4] {
        let l = &self.core.ledger;
        [
            l.events.len() * std::mem::size_of::<ti4_engine_core::state::Emit>(),
            l.dice.len() * std::mem::size_of::<ti4_engine_core::state::RollRec>(),
            l.vp.len() * std::mem::size_of::<ti4_engine_core::state::VpRec>(),
            l.relics.len() * std::mem::size_of::<ti4_engine_core::state::RelicRec>(),
        ]
    }

    /// The victory points each seat holds (net) from Support for the Throne exchanges: the sum of the ledger's `SupportForTheThrone` rows
    /// (a receipt adds one, the return of the loan subtracts it). Real games only (a search position trims the rows).
    #[must_use]
    pub fn support_vp(&self) -> Vec<i32> {
        let mut out = vec![0i32; self.core.players().len()];
        for r in self.core.ledger.vp.iter() {
            if r.reason == ti4_engine_core::state::LedgerReason::SupportForTheThrone
                && let Some(x) = out.get_mut(usize::from(r.player.0))
            {
                *x += r.delta;
            }
        }
        out
    }

    /// The records of each ledger (events, dice, victory points, relics).
    #[must_use]
    pub fn ledger_lens(&self) -> [usize; 4] {
        let l = &self.core.ledger;
        [l.events.len(), l.dice.len(), l.vp.len(), l.relics.len()]
    }

    // ---------------------------------------------------------------------------------------------------------------------------------
    // Answering
    // ---------------------------------------------------------------------------------------------------------------------------------

    /// Answer the question with a core pick and run on to the next stop.
    ///
    /// # Errors
    /// [`SearchError::Illegal`] (the position is unchanged), [`SearchError::NotAsking`], or [`SearchError::Failed`].
    pub fn answer(&mut self, pick: Pick) -> Result<(), SearchError> {
        if !matches!(self.stop, Stop::Decide(_)) || matches!(pick, Pick::Chance(_)) {
            return Err(SearchError::NotAsking);
        }
        self.decided(pick)
    }

    /// Answer with the legal answer `i` ([`Self::legal`]).
    ///
    /// # Errors
    /// As [`Self::answer`].
    pub fn answer_index(&mut self, i: usize) -> Result<(), SearchError> {
        let pick = self.choice().ok_or(SearchError::NotAsking)?.pick(i).ok_or(SearchError::Illegal)?;
        self.answer(pick)
    }

    /// Answer with a wire option id, as the product's live loop reads it (`live::trade::pick` for a free-form deal, else `live::pick_of`).
    ///
    /// # Errors
    /// As [`Self::answer`].
    pub fn answer_id(&mut self, id: &str) -> Result<(), SearchError> {
        let Stop::Decide(asking) = &self.stop else { return Err(SearchError::NotAsking) };
        let asking = Rc::clone(asking);
        // (A deal writes its terms into the window before the pick names them: kept aside for an answer that is no option.)
        let before = matches!(asking.choice.ask, Ask::Trade(_)).then(|| self.core.clone());
        let pick = match live::trade::pick(&mut self.core, &asking.choice, id) {
            Some(Ok(pick)) => Some(pick),
            Some(Err(why)) => {
                self.fail(format!("the deal {id} cannot be read: {why:?}"));
                return Err(SearchError::Failed(format!("{why:?}")));
            }
            None => live::pick_of(&self.render, &asking.choice, id),
        };
        let Some(pick) = pick else {
            if let Some(before) = before {
                self.core = before;
            }
            return Err(SearchError::Illegal);
        };
        match self.decided(pick) {
            Err(SearchError::Illegal) => {
                if let Some(before) = before {
                    self.core = before;
                }
                Err(SearchError::Illegal)
            }
            other => other,
        }
    }

    /// The core pick an answer names at the question (without answering it): a pick as it is, a legal index's pick, a wire id read as
    /// [`Self::answer_id`] reads it. `None` for a free-form deal (its id writes terms into the window) or an id that is no option. For an
    /// agent that follows the game's answers through a tree (lane L6's tree reuse).
    #[must_use]
    pub fn resolve(&self, answer: &Answer) -> Option<Pick> {
        let Stop::Decide(asking) = &self.stop else { return None };
        match answer {
            Answer::Pick(p) => Some(*p),
            Answer::Index(i) => asking.choice.pick(*i),
            Answer::Id(_) if matches!(asking.choice.ask, Ask::Trade(_)) => None,
            Answer::Id(id) => live::pick_of(&self.render, &asking.choice, id),
        }
    }

    /// Apply an agent's decision: the answer, then the bot memory it left.
    ///
    /// # Errors
    /// As [`Self::answer`].
    pub fn apply(&mut self, decision: Decision) -> Result<(), SearchError> {
        let Decision { answer, memory } = decision;
        let result = match answer {
            Answer::Pick(pick) => self.answer(pick),
            Answer::Index(i) => self.answer_index(i),
            Answer::Id(id) => self.answer_id(&id),
        };
        if result.is_ok()
            && let Some(memory) = memory
        {
            self.bot_memory = Rc::new(memory);
        }
        result
    }

    /// Set the rule bot's movement memory of this line of play.
    pub fn set_bot_memory(&mut self, memory: BotMemory) {
        self.bot_memory = Rc::new(memory);
    }

    /// Answer the chance request with `faces` ([`Mode::Search`]) and run on.
    ///
    /// # Errors
    /// [`SearchError::Illegal`] for faces the request does not accept (the position is unchanged), [`SearchError::NotAsking`],
    /// [`SearchError::Failed`].
    pub fn answer_chance(&mut self, faces: Faces) -> Result<(), SearchError> {
        let Stop::Chance(_, req) = &self.stop else { return Err(SearchError::NotAsking) };
        if !req.accepts(&faces) {
            return Err(SearchError::Illegal);
        }
        self.resume(Pick::Chance(faces), true)
    }

    fn decided(&mut self, pick: Pick) -> Result<(), SearchError> {
        crate::answerlog::pick_given(pick);
        let placed = self.politics_placement();
        let result = self.resume(pick, false);
        if result.is_ok() {
            self.decisions += 1;
            if let Some((seat, agendas)) = placed {
                Rc::make_mut(&mut self.placed).extend(agendas.into_iter().flatten().map(|a| (seat, a)));
            }
        }
        result
    }

    /// The agendas the question puts back on the deck when it is Politics' placement (lane C8: its actor learns where they go).
    fn politics_placement(&self) -> Option<(ti4_engine_core::Seat, [Option<Agenda>; 2])> {
        let Stop::Decide(asking) = &self.stop else { return None };
        match asking.choice.ask {
            Ask::Strategy(strategy::Ask::PoliticsAgendas { first, second }) => Some((asking.choice.actor, [Some(first), Some(second)])),
            Ask::Strategy(strategy::Ask::PoliticsAgenda { agenda }) => Some((asking.choice.actor, [Some(agenda), None])),
            _ => None,
        }
    }

    // ---------------------------------------------------------------------------------------------------------------------------------
    // Lane C8 (crate::determinize): the states a determinisation reads and rewrites
    // ---------------------------------------------------------------------------------------------------------------------------------

    /// The live core and the positions the stop's question was asked in (`Asking::at`, the nested question's own): every state that holds
    /// cards a determinisation must relabel alike.
    pub(crate) fn card_states(&self) -> Vec<&CoreState> {
        let mut out = vec![&self.core];
        if let Stop::Decide(a) | Stop::Chance(a, _) = &self.stop {
            out.extend(a.at.as_deref());
            out.extend(a.nested.as_ref().map(|(_, at)| &**at));
        }
        out
    }

    /// The stop's question, if any (a chance request's carrier question included).
    pub(crate) fn stop_choice(&self) -> Option<&Choice> {
        match &self.stop {
            Stop::Decide(a) | Stop::Chance(a, _) => Some(&a.choice),
            _ => None,
        }
    }

    /// Apply `f` to every state of [`Self::card_states`] (the stop's question copied, never the original's).
    pub(crate) fn rewrite_card_states(&mut self, f: &mut dyn FnMut(&mut CoreState)) {
        f(&mut self.core);
        let asking = match &mut self.stop {
            Stop::Decide(a) | Stop::Chance(a, _) if a.at.is_some() || a.nested.is_some() => a,
            _ => return,
        };
        let mut copy = (**asking).clone();
        if let Some(at) = copy.at.as_deref_mut() {
            f(at);
        }
        if let Some((_, at)) = copy.nested.as_mut() {
            f(at);
        }
        *asking = Rc::new(copy);
    }

    /// Whether the live core, asked again, puts the stop's question (`None`: no question is asked, or it cannot be asked again here). A
    /// determinisation must keep this: the question can depend on hidden cards (a scoring window skips the seats with nothing to score,
    /// their secrets included), and a copy whose core would ask another question refuses the stop's options.
    pub(crate) fn asks_its_stop(&self) -> Option<bool> {
        let Stop::Decide(asking) = &self.stop else { return None };
        let (_, ask) = self.fns().ok()?;
        let env = self.cursor.run_env.as_ref()?;
        match ask(&self.core, env) {
            Ok(Some(again)) => Some(again.choice == asking.choice),
            Ok(None) | Err(_) => Some(false),
        }
    }

    /// The agendas `seat` put back on the deck with Politics in this line of play, in the order it placed them.
    pub(crate) fn placed_by(&self, seat: ti4_engine_core::Seat) -> impl Iterator<Item = Agenda> + '_ {
        self.placed.iter().filter(move |(s, _)| *s == seat).map(|(_, a)| *a)
    }

    // ---------------------------------------------------------------------------------------------------------------------------------
    // The step machine
    // ---------------------------------------------------------------------------------------------------------------------------------

    fn fail(&mut self, why: String) {
        self.stop = Stop::Failed(why.into());
    }

    /// Run `f` (a part of the step machine that ends at a stop), a panic or an error failing the position.
    fn guarded(&mut self, f: impl FnOnce(&mut Self) -> Result<(), String>) {
        match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| f(self))) {
            Ok(Ok(())) => {}
            Ok(Err(why)) => self.fail(why),
            Err(p) => self.fail(format!("PANIC: {}", panic_text(&*p))),
        }
    }

    /// The live functions of the run the step is in.
    fn fns(&self) -> Result<(LiveFn, AskFn), String> {
        match self.cursor.phase {
            Phase::Reconcile { .. } => Ok((turn::advance_reconcile, turn::ask_job)),
            Phase::Arm(arm) => match (live_arm(arm), ask_arm_fn(arm)) {
                (Some(a), Some(q)) => Ok((a, q)),
                _ => Err(format!("the arm {} has no live function", live::arms::name(arm))),
            },
            Phase::Boundary => Err("no run at a step boundary".to_owned()),
        }
    }

    /// One call of the run's live function with `answer`, in the position's mode.
    fn call(&mut self, f: LiveFn, answer: Option<Pick>) -> Result<(Live, Out), LiveError> {
        let env = Rc::clone(self.cursor.run_env.as_ref().expect("a run is open"));
        let result = match self.mode {
            Mode::Play => {
                let rolled = &mut self.rolled;
                ti4_engine_chance::advance_observed(&mut self.core, &env, f, answer, &mut |r, faces| rolled.push((*r, *faces)))
            }
            Mode::Search => f(&mut self.core, &env, answer),
        };
        self.render.sync_codes(&mut self.core.texts.codes);
        result
    }

    /// Stop at `asking` (a question or, in Search mode, a chance request). The lone draft card is taken at once (the product's table
    /// answers it without its decider and counts it as asked).
    fn stop_at(&mut self, asking: Asking) -> Result<Flow, String> {
        if let Some(req) = chance_asked(&asking) {
            self.stop = Stop::Chance(Rc::new(asking), req);
            return Ok(Flow::Stopped);
        }
        if matches!(self.cursor.phase, Phase::Arm(_)) {
            self.cursor.arm_asked += 1;
        }
        if asking.choice.ask == Ask::Strategy(strategy::Ask::Draft) && asking.choice.opts.len() == 1 {
            // (Rendered as the product renders every question it puts: the render may mint texts into the code table.)
            if let Some(env) = self.cursor.step_env.as_ref() {
                let _ = live::render_asking(&Cx::new(&self.render, env), &self.core, &asking);
            }
            let pick = asking.choice.pick(0).ok_or("the lone draft card has no pick")?;
            let (f, _) = self.fns()?;
            self.cursor.fresh = false;
            let r = self.call(f, Some(pick)).map_err(|e| format!("the lone draft card: {e:?}"))?;
            return self.handle(r);
        }
        self.stop = Stop::Decide(Rc::new(asking));
        Ok(Flow::Stopped)
    }

    /// What a call's result means for the run.
    fn handle(&mut self, (live, out): (Live, Out)) -> Result<Flow, String> {
        match live {
            Live::Done => Ok(Flow::RunEnded { finished: !out.held }),
            Live::Asks(a) => {
                let belongs = self.cursor.fresh || a.nested.is_some() || self.core.pending().nested.is_some() || chance_asked(&a).is_some();
                if belongs { self.stop_at(*a) } else { Ok(Flow::RunEnded { finished: false }) }
            }
        }
    }

    /// Follow `flow` to the next stop: a run that ended hands on to the next run, the arm, the commit and the next step.
    fn run_on(&mut self, mut flow: Flow) -> Result<(), String> {
        loop {
            match flow {
                Flow::Stopped => return Ok(()),
                Flow::RunEnded { finished } => flow = self.after_run(finished)?,
            }
        }
    }

    /// Resume the run at its stop with `pick`; `chance`: a chance answer (the run's segment keeps its kind).
    fn resume(&mut self, pick: Pick, chance: bool) -> Result<(), SearchError> {
        let pre = (!chance).then(|| self.clock_pre(pick)).flatten();
        let r = self.resume_inner(pick, chance);
        if r.is_ok() {
            self.clock_post(pre);
        }
        r
    }

    fn resume_inner(&mut self, pick: Pick, chance: bool) -> Result<(), SearchError> {
        let (f, _) = self.fns().map_err(SearchError::Failed)?;
        let (fresh, rolled) = (self.cursor.fresh, std::mem::take(&mut self.rolled));
        if !chance {
            self.cursor.fresh = false;
        }
        let called = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| self.call(f, Some(pick))));
        let r = match called {
            Ok(Ok(r)) => r,
            Ok(Err(LiveError::Illegal)) => {
                // The core left the position as it was.
                self.cursor.fresh = fresh;
                self.rolled = rolled;
                return Err(SearchError::Illegal);
            }
            Ok(Err(e)) => {
                let why = format!("{e:?}");
                self.fail(why.clone());
                return Err(SearchError::Failed(why));
            }
            Err(p) => {
                let why = format!("PANIC: {}", panic_text(&*p));
                self.fail(why.clone());
                return Err(SearchError::Failed(why));
            }
        };
        self.guarded(|pos| {
            let flow = pos.handle(r)?;
            pos.run_on(flow)
        });
        match &self.stop {
            Stop::Failed(why) => Err(SearchError::Failed(why.to_string())),
            _ => Ok(()),
        }
    }

    /// The solo line's bookkeeping before an answer: what the answered question was (actor, kind).
    fn clock_pre(&mut self, pick: Pick) -> Option<(u8, u8)> {
        use ti4_engine_core::choice::Opt;
        let Stop::Decide(a) = &self.stop else { return None };
        if self.clock.round == 0 {
            self.clock.round = self.core.meta().round;
            self.clock.speaker0 = self.core.meta().speaker.0;
        }
        let seat = a.choice.actor.0;
        let ask = a.choice.ask;
        let real = self.mode == Mode::Play && crate::dummy::trace_on();
        match (ask, pick) {
            (Ask::Strategy(strategy::Ask::Draft), Pick::Opt(Opt::Strategy(strategy::Opt::Card(c)))) => {
                if real {
                    let av: Vec<usize> = a.choice.opts.iter().filter_map(|o| if let Opt::Strategy(strategy::Opt::Card(c)) = o { Some(crate::dummy::init_of(*c)) } else { None }).collect();
                    crate::dummy::trace(serde_json::json!({"k":"draft","r":self.round(),"i":self.clock.drafts,"s":seat,"av":av,"c":crate::dummy::init_of(c),"vp":self.vp()}));
                }
                self.clock.drafts = self.clock.drafts.saturating_add(1);
                Some((seat, 1))
            }
            (Ask::Turn(cturn::Ask::ActionMenu), Pick::Opt(o)) => {
                let s = usize::from(seat).min(crate::dummy::MAXSEATS - 1);
                let is_pass = matches!(o, Opt::Turn(cturn::Opt::Pass));
                if real {
                    let a_s = match o {
                        Opt::Turn(cturn::Opt::Pass) => "P".to_owned(),
                        Opt::Turn(cturn::Opt::Tactical) => "T".to_owned(),
                        Opt::Turn(cturn::Opt::Strategic { card, .. }) => format!("S{}", crate::dummy::init_of(card)),
                        _ => "O".to_owned(),
                    };
                    let tk = self.core.players().by_seat(ti4_engine_core::Seat(seat)).map_or([0, 0, 0], |p| [i32::from(p.econ.tactic_tokens), i32::from(p.econ.fleet_tokens), i32::from(p.econ.strategic_tokens)]);
                    crate::dummy::trace(serde_json::json!({"k":"menu","r":self.round(),"s":seat,"t":self.clock.turns[s] + 1,"a":a_s,"p":self.clock.passed.count_ones(),"tk":tk}));
                }
                self.clock.turns[s] = self.clock.turns[s].saturating_add(1);
                if self.fake.on && seat == self.fake.own {
                    self.fake.own_turns += 1;
                }
                if is_pass {
                    self.clock.passed |= 1 << s;
                } else {
                    self.clock.acts[s] = self.clock.acts[s].saturating_add(1);
                    self.clock.total[s] = self.clock.total[s].saturating_add(1);
                }
                Some((seat, 2))
            }
            (Ask::Combat(_), _) => {
                if real {
                    crate::dummy::trace(serde_json::json!({"k":"cq","r":self.round(),"s":seat}));
                }
                Some((seat, 0))
            }
            (_, Pick::Opt(o)) => {
                if real
                    && let ti4_engine_core::choice::Origin::StrategyCard { card, secondary: true } = a.choice.ctx.origin
                    && !matches!(o, Opt::Decline | Opt::Strategy(strategy::Opt::Skip))
                {
                    crate::dummy::trace(serde_json::json!({"k":"sec","r":self.round(),"s":seat,"c":crate::dummy::init_of(card)}));
                }
                Some((seat, 0))
            }
            _ => Some((seat, 0)),
        }
    }

    /// After an answer: a new round (counters, the dummy seats' tokens, the round-end points), the win stamp.
    fn clock_post(&mut self, _pre: Option<(u8, u8)>) {
        let round = self.core.meta().round;
        let real = self.mode == Mode::Play && crate::dummy::trace_on();
        if self.clock.round != round {
            let prev = self.clock.round;
            if prev >= 1 && (prev as usize) <= 16 {
                let vp = self.vp();
                for (i, v) in vp.iter().take(4).enumerate() {
                    self.clock.vp_end[prev as usize - 1][i] = *v;
                }
                // 61.16 at the round's end (the status phase's state; the next round's strategy phase has not changed the board): who is barred from scoring.
                if self.mode == Mode::Play {
                    self.clock.status_home_bars[prev as usize - 1] = (0..self.table.seats.len().min(4)).fold(0u8, |m, i| m | u8::from(self.seen_for(ti4_engine_core::Seat(i as u8)).home_bars_scoring(ti4_engine_core::Seat(i as u8))) << i);
                }
                if real {
                    let ix = self.core.board().planet_index();
                    let planets: Vec<usize> = (0..self.table.seats.len().min(8)).map(|s| ix.controlled[s].iter().count()).collect();
                    crate::dummy::trace(serde_json::json!({"k":"round_end","r":prev,"acts":self.clock.acts,"turns":self.clock.turns,"vp":vp,"planets":planets}));
                }
            }
            self.clock.reset_round(round);
            if real {
                let tk: Vec<[i32; 3]> = (0..self.table.seats.len()).map(|s| self.core.players().by_seat(ti4_engine_core::Seat(s as u8)).map_or([0, 0, 0], |p| [i32::from(p.econ.tactic_tokens), i32::from(p.econ.fleet_tokens), i32::from(p.econ.strategic_tokens)])).collect();
                crate::dummy::trace(serde_json::json!({"k":"round_start","r":round,"tk":tk}));
            }
        }
        if let Some(cfg) = crate::dummy::cfg()
            && self.clock.dummy_round < round
        {
            self.clock.dummy_round = round;
            for s in 0..self.table.seats.len().min(8) {
                if cfg.mask >> s & 1 == 1 {
                    let have = self.core.players().by_seat(ti4_engine_core::Seat(s as u8)).map_or(0, |p| i32::from(p.econ.tactic_tokens));
                    let n = (cfg.tok_min - have).max(0) + cfg.tok_add;
                    if n > 0 {
                        ti4_engine_core::kernel::fx::gain_token(&mut self.core, ti4_engine_core::Seat(s as u8), strategy::Pool::Tactic, n);
                    }
                }
            }
        }
        for (i, p) in self.core.players().iter().take(4).enumerate() {
            let v = p.econ.victory_points.clamp(0, 10) as i8;
            if v > self.clock.vp_seen[i] {
                let t = self.clock.t(i, round, self.phase_ix());
                for lvl in self.clock.vp_seen[i]..v {
                    self.clock.vp_t[i][lvl as usize] = t;
                }
                self.clock.vp_seen[i] = v;
            }
        }
        if self.clock.win.is_none() && self.core.meta().finished {
            let vp = self.vp();
            if let Some(best) = vp.iter().copied().max()
                && let Some(w) = vp.iter().position(|v| *v == best)
            {
                let phase = match self.core.meta().phase {
                    ti4_engine_core::state::Phase::Strategy => 0,
                    ti4_engine_core::state::Phase::Action => 1,
                    ti4_engine_core::state::Phase::Status => 2,
                    ti4_engine_core::state::Phase::Agenda => 3,
                };
                let w = w.min(crate::dummy::MAXSEATS - 1);
                let t = self.clock.t(w, round, phase);
                self.clock.win = Some(crate::dummy::Win { seat: w as u8, round, phase, acts_round: self.clock.acts[w], acts_total: self.clock.total[w], t });
            }
        }
    }

    /// The solo line's counters of this position.
    #[must_use]
    pub const fn clock(&self) -> &crate::dummy::Clock {
        &self.clock
    }

    /// The phase of the game now: 0 strategy, 1 action, 2 status, 3 agenda.
    #[must_use]
    pub fn phase_ix(&self) -> u8 {
        match self.core.meta().phase {
            ti4_engine_core::state::Phase::Strategy => 0,
            ti4_engine_core::state::Phase::Action => 1,
            ti4_engine_core::state::Phase::Status => 2,
            ti4_engine_core::state::Phase::Agenda => 3,
        }
    }

    /// The fractional-round clock of the game for `seat` now (see [`crate::dummy::Clock::t`]); the win stamp's moment once the game is over.
    #[must_use]
    pub fn clock_t(&self, seat: usize) -> f32 {
        self.clock.win.map_or_else(|| self.clock.t(seat.min(crate::dummy::MAXSEATS - 1), self.round(), self.phase_ix()), |w| w.t)
    }

    /// Begin a step at a boundary: the game over, or the step's `Env` and its first reconcile run.
    fn begin_step(&mut self) -> Result<Flow, String> {
        self.cursor = Cursor { phase: Phase::Boundary, step_env: None, run_env: None, fresh: true, arm_asked: 0 };
        if self.core.meta().finished {
            self.stop = Stop::End;
            return Ok(Flow::Stopped);
        }
        let env = live::env::env_with_plays(&self.render, &self.core, self.table.kernel, self.table.sources);
        self.cursor.step_env = Some(Rc::new(env));
        self.begin_reconcile(0)
    }

    /// Reconcile run `round`, or the arm when the reconcile is over (the glue flag set, or the rounds used up).
    fn begin_reconcile(&mut self, round: u8) -> Result<Flow, String> {
        if round >= RECONCILE_ROUNDS || after_glue(&self.core) {
            return self.begin_arm();
        }
        self.cursor.phase = Phase::Reconcile { round, left_open: is_open::<TurnFlowWin>(&self.core) };
        self.begin_run()
    }

    /// The step's arm (or the end of the game).
    fn begin_arm(&mut self) -> Result<Flow, String> {
        let facts = Facts::of_core(&self.core, false);
        let arm = step_arm(&facts, asks_of(&self.core));
        if arm == Arm::Finished {
            self.stop = Stop::End;
            return Ok(Flow::Stopped);
        }
        self.cursor.phase = Phase::Arm(arm);
        self.cursor.arm_asked = 0;
        self.begin_run()
    }

    /// The first call of a run (`live_step_inner`): the combat texts of the position minted, the code table synced, the pending question
    /// (or, in Search mode, a pending chance request), else the window run to its first stop.
    fn begin_run(&mut self) -> Result<Flow, String> {
        let (advance, ask) = self.fns()?;
        let step_env = self.cursor.step_env.as_ref().ok_or("a run outside a step")?;
        let mut prepared = (**step_env).clone();
        prepared.table.facts.combat = ti4_engine::ties::combat_live::combat_texts(&mut self.core, &self.render);
        self.cursor.run_env = Some(Rc::new(prepared));
        self.cursor.fresh = true;
        self.render.sync_codes(&mut self.core.texts.codes);
        let env = Rc::clone(self.cursor.run_env.as_ref().expect("set above"));
        match ask(&self.core, &env).map_err(|e| format!("ask: {e:?}"))? {
            Some(a) if chance_asked(&a).is_none() => self.stop_at(a),
            Some(a) if self.mode == Mode::Search => self.stop_at(a),
            // (A chance request left pending by a search, in play: the resolver answers it like any other.)
            _ => {
                let r = self.call(advance, None).map_err(|e| format!("{e:?}"))?;
                self.handle(r)
            }
        }
    }

    /// A run ended (`run_live` after a run that went well: the staged events dropped at a table that announces none), then the next run,
    /// the arm, or the commit and the next step.
    fn after_run(&mut self, finished: bool) -> Result<Flow, String> {
        if !self.cursor.run_env.as_ref().is_some_and(|e| e.table.facts.staging) {
            self.core.pending_mut().staged.clear();
        }
        self.cursor.run_env = None;
        match self.cursor.phase {
            Phase::Reconcile { round, left_open } => {
                if finished && !left_open {
                    self.begin_arm()
                } else {
                    self.begin_reconcile(round + 1)
                }
            }
            Phase::Arm(arm) => {
                self.commit(arm, finished);
                self.begin_step()
            }
            Phase::Boundary => Err("a run ended at a step boundary".to_owned()),
        }
    }

    /// The end of a step whose arm ran (`native_step` 4-5): the hand-over of a finished tactical action, the code table, the glue flag.
    fn commit(&mut self, arm: Arm, finished: bool) {
        let core = &mut self.core;
        if finished && arm == Arm::Tactical && core.pending().window(WindowKind::Tactical).is_none() && core.pending().window(WindowKind::Aftermath).is_none() && turn::open_job_of(core).is_none() {
            turn::open_finish(core);
        }
        let _ = self.render.sync_codes(&mut core.texts.codes);
        let handed_off = arm == Arm::Tactical && core.pending().window(WindowKind::Aftermath).is_some();
        let glue = finished && (glued(arm) || arm == Arm::Aftermath || handed_off || (after_glue(core) && arm == Arm::Tactical && self.cursor.arm_asked == 0));
        set_after_glue(core, glue);
        self.steps += 1;
    }
}

// ---------------------------------------------------------------------------------------------------------------------------------
// The fake opponent menu (`crate::fake`, docs/FAKE_MENU_SPEC.md): search forks only
// ---------------------------------------------------------------------------------------------------------------------------------

impl Position {
    /// The fake world's bookkeeping.
    #[must_use]
    pub const fn fake_book(&self) -> &crate::fake::FakeBook {
        &self.fake
    }

    pub fn fake_book_mut(&mut self) -> &mut crate::fake::FakeBook {
        &mut self.fake
    }

    /// Turn the fake opponent menu on for this (search) position: `own` keeps its real menus, every other seat takes fake turns at its
    /// action menu; the influence budgets for bought Leadership tokens are read now (spendable influence plus trade goods).
    pub fn fake_begin(&mut self, own: u8) {
        use ti4_engine_core::query::{economy, reach};
        let scope = reach::scope_of(self.table.kernel);
        let blanked = reach::blanked(&self.core);
        let mut book = crate::fake::FakeBook { on: true, own, root_round: self.round(), ..crate::fake::FakeBook::default() };
        for s in 0..self.table.seats.len().min(crate::dummy::MAXSEATS) {
            let seat = ti4_engine_core::Seat(s as u8);
            let tg = self.core.players().by_seat(seat).map_or(0, |p| i32::from(p.econ.trade_goods));
            book.infl[s] = i32::try_from(economy::spendable_total(&self.core, scope, blanked, seat, economy::Spend::Influence)).unwrap_or(0) + tg;
        }
        self.fake = book;
    }

    /// The strategy cards `seat` holds (initiative order) and whether each is exhausted (its strategic action used).
    #[must_use]
    pub fn held_cards(&self, seat: u8) -> (Vec<ti4_engine_core::generated::StrategyCard>, Vec<bool>) {
        self.core.players().by_seat(ti4_engine_core::Seat(seat)).map_or_else(
            || (Vec::new(), Vec::new()),
            |p| {
                let held: Vec<_> = p.strat.as_slice().to_vec();
                let ex = held.iter().map(|c| p.strat_exhausted.contains(*c)).collect();
                (held, ex)
            },
        )
    }

    /// The tactic tokens in `seat`'s pool.
    #[must_use]
    pub fn tactic_tokens(&self, seat: u8) -> i32 {
        self.core.players().by_seat(ti4_engine_core::Seat(seat)).map_or(0, |p| i32::from(p.econ.tactic_tokens))
    }

    /// `n` tokens into `seat`'s tactic pool (the fake world's Leadership).
    pub fn gain_tactic(&mut self, seat: u8, n: i32) {
        if n > 0 {
            ti4_engine_core::kernel::fx::gain_token(&mut self.core, ti4_engine_core::Seat(seat), strategy::Pool::Tactic, n);
        }
    }

    /// A fake turn of the seat at the action menu (a search position with the fake menu on, a seat other than the searching one):
    /// `Tactical` takes a tactic token and ends the turn, `Other` ends the turn, `Strategy1/2` exhausts that card through its follower
    /// window opened for the searching seat alone (no primary), `Pass` answers the real pass. Then the game runs on to its next stop.
    ///
    /// # Errors
    /// [`SearchError::NotAsking`] off a clean action menu (or the fake menu off, or the searching seat's own menu),
    /// [`SearchError::Illegal`] for a card already played or a pass the menu does not offer, [`SearchError::Failed`].
    pub fn fake_turn(&mut self, opt: crate::fake::FakeOpt) -> Result<(), SearchError> {
        use crate::fake::FakeOpt;
        use ti4_engine_core::state::{TurnJob, Window as OpenWindow};
        let Stop::Decide(a) = &self.stop else { return Err(SearchError::NotAsking) };
        let a = Rc::clone(a);
        let seat = a.choice.actor.0;
        if !self.fake.on || seat == self.fake.own || self.mode != Mode::Search || a.choice.ask != Ask::Turn(cturn::Ask::ActionMenu) || a.at.is_some() || a.nested.is_some() {
            return Err(SearchError::NotAsking);
        }
        if opt == FakeOpt::Pass {
            let i = a.choice.opts.as_slice().iter().position(|o| matches!(o, ti4_engine_core::choice::Opt::Turn(cturn::Opt::Pass))).ok_or(SearchError::Illegal)?;
            return self.answer_index(i);
        }
        let card = match opt {
            FakeOpt::Strategy1 | FakeOpt::Strategy2 => {
                let (held, ex) = self.held_cards(seat);
                let k = opt.index() - 1;
                if k >= held.len() || ex[k] {
                    return Err(SearchError::Illegal);
                }
                Some(held[k])
            }
            _ => None,
        };
        // The clock as the real answer would count it.
        let s = usize::from(seat).min(crate::dummy::MAXSEATS - 1);
        self.clock.turns[s] = self.clock.turns[s].saturating_add(1);
        self.clock.acts[s] = self.clock.acts[s].saturating_add(1);
        self.clock.total[s] = self.clock.total[s].saturating_add(1);
        let who = ti4_engine_core::Seat(seat);
        match card {
            Some(card) => {
                let own = ti4_engine_core::Seat(self.fake.own);
                let followers: Vec<_> = if self.core.players().by_seat(own).is_some() { vec![own] } else { Vec::new() };
                let w = ti4_engine_core::driver::windows::strategic::secondary_of(who, card, &followers, true);
                self.core.pending_mut().open(OpenWindow::StrategySecondary(w));
            }
            None => {
                if opt == FakeOpt::Tactical
                    && let Some(p) = self.core.players_mut().by_seat_mut(who)
                {
                    p.econ.tactic_tokens = p.econ.tactic_tokens.saturating_sub(1).max(0);
                }
                turn::open_job(&mut self.core, TurnJob::End);
            }
        }
        set_after_glue(&mut self.core, false);
        self.decisions += 1;
        self.guarded(|p| {
            let flow = p.begin_step()?;
            p.run_on(flow)
        });
        match &self.stop {
            Stop::Failed(why) => Err(SearchError::Failed(why.to_string())),
            _ => Ok(()),
        }
    }
}
