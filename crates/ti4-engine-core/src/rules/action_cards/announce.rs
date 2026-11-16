//! The announce/resolve flow of a played action card (package B6; the string `reactions::announce`):
//!
//! 0. rules version 37 ([`RULES_DECLARE_BEFORE_SABOTAGE`]): the player first makes every declaration the card requires (its own
//!    questions up to the first random event, emitted event or question of another seat; [`Announce::declare`]), asked on a scratch
//!    copy of the position so nothing is applied yet;
//! 1. `ACTION_CARD_PLAYED` is announced through the windows around it (Sabotage and Instinct Training cancel it);
//! 2. a cancelled play is discarded and announced as discarded (the card stays spent, 1.15);
//! 3. otherwise the effect resolves: a stamp or flag ([`Simple`]), a card with questions ([`Play`]) or, for a
//!    card the string side has no effect for, `ACTION_CARD_UNRESOLVED`; from version 37 the questions declared in step 0 take
//!    their answers without being asked again (while each is the same question; the first that differs is asked);
//! 4. the card is discarded (Data Skimmer aside) and `ACTION_CARD_DISCARDED` is announced.
//!
//! One machine, three runners. [`Announce`] is a [`Window`] for the component action (its effect questions are
//! stages), and [`Announce::run_inline`] runs the same machine inside an ability effect (the reaction slot's play)
//! or at the close of a window (the cards declared in it), where every question goes to the tape. The machine
//! is written against [`Runner`], so there is one place per rule.
//!
//! Bails (each answers `Unknown`, the adapter falls back to the string run, one test each in `tests`):
//! * destructions staged by the played card (Direct Hit) in a table with no announcement of the removals (`AbilityTable::after_play`)
//!   (`Unknown::PendingDestructions`);
//! * a Data Skimmer that could take the discard (`Unknown::DataSkimmer`);
//! * a card whose effect the core does not play (`Announce::of` is `None`), or a play inside a window whose
//!   adapter facts are missing (`Unknown::PlayFacts`).

use crate::choice::{Choice, Pick};
use crate::containers::SmallList;
use crate::generated::{ActionCard, Planet, System, Unit};
use crate::ids::Seat;
use crate::kernel::ability::{AbilityTable, Inline, Runner, Unknown};
use crate::kernel::resolver::TimingError;
use crate::kernel::stage::{Illegal, Sx, Tape, Window};
use crate::kernel::{fx, Kernel, Next};
use crate::state::{CoreState, EventKind, EventRec, Key, Payload, Tally, Val};

use super::effects::{Fx, Play};
use super::{Env, Placed, Simple};

/// `ti4_model::state::RULES_DECLARE_BEFORE_SABOTAGE`: from this version the card's declarations come before its announcement.
pub const RULES_DECLARE_BEFORE_SABOTAGE: u32 = 37;

/// At most this many declarations per play (a guard: every card asks far fewer).
const MAX_DECLARED: usize = 64;

/// What the card's effect is.
#[derive(Debug, Clone)]
enum Effect {
    /// A stamp or flag.
    Simple(Simple),
    /// A card with questions.
    Play(Box<Play>),
    /// The string side has no effect for the card: announced unresolved.
    Unresolved,
    /// A rules package registered the effect (`AbilityTable::add_card_play`: the cards that read the combat or invasion
    /// area, Sabotage, Parley, Direct Hit, Skilled Retreat); it runs on the host of the window, so only inline.
    Registered,
}

/// The suspension points.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    /// Nothing announced yet.
    Start,
    /// The play stood; the effect may wait on a pick.
    Resolving,
    Done,
}

/// One announced card.
#[derive(Debug, Clone)]
pub struct Announce {
    who: Seat,
    card: ActionCard,
    env: Env,
    effect: Effect,
    stage: Stage,
    played: bool,
    /// Rules version 37: the questions of [`Effect::Play`] answered before the announcement, not yet taken by the effect (in order).
    declared: Vec<(Choice, Pick)>,
}

/// Rules version 37: what the played card's declarations name, as the table hears them before the windows (docs/MCTS_SABOTAGE2.md):
/// the seat, the system, the planet and the units (owner, form, count) of the declared answers. Only these public board facts: the payments,
/// technologies, amounts and predictions a card also declares are not summarised (a card picked from a hand never is).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Declared {
    /// The first declared seat (a target player, the seat a technology is taken from, the holder of a strategy card performed).
    pub target: Option<Seat>,
    /// The first declared system (of a system, planet, ship or unit answer; Skilled Retreat's destination).
    pub system: Option<System>,
    /// The first declared planet.
    pub planet: Option<Planet>,
    /// The declared units, tallied by owner and form, in the order first declared.
    pub units: SmallList<Tally, 4>,
}

impl Declared {
    /// The summary of `declared` (the answers given before the windows) in the position `s` they were given in; `None` when they name
    /// nothing of the board.
    #[must_use]
    pub fn of(s: &CoreState, declared: &[(Choice, Pick)]) -> Option<Self> {
        use crate::choice::{cards, combat, Opt};
        let mut d = Self::default();
        let mut unit = |d: &mut Self, owner: Option<Seat>, kind: Unit| {
            let Some(owner) = owner else { return };
            if let Some(t) = d.units.as_mut_slice().iter_mut().find(|t| t.owner == owner && t.unit == kind) {
                t.count += 1;
            } else {
                d.units.push(Tally { owner, unit: kind, count: 1 });
            }
        };
        for (_, pick) in declared {
            let Pick::Opt(o) = pick else { continue };
            match o {
                Opt::Cards(cards::Opt::Seat(x) | cards::Opt::Steal { from: x, .. } | cards::Opt::Perform { holder: Some(x), .. }) => {
                    d.target.get_or_insert(*x);
                }
                Opt::Cards(cards::Opt::System(x)) | Opt::Combat(combat::Opt::Withdraw { system: x, .. }) => {
                    d.system.get_or_insert(*x);
                }
                Opt::Cards(cards::Opt::Spot(system, planet)) => {
                    d.system.get_or_insert(*system);
                    d.planet.get_or_insert(*planet);
                }
                Opt::Cards(cards::Opt::Ship { system, owner, kind, .. }) => {
                    d.system.get_or_insert(*system);
                    unit(&mut d, Some(*owner), *kind);
                }
                Opt::Cards(cards::Opt::Troop { system, planet, index, kind }) => {
                    d.system.get_or_insert(*system);
                    d.planet.get_or_insert(*planet);
                    let owner = s.loaded.has(crate::state::Slice::Board).then(|| crate::query::board::planet_units(s, *planet).get(usize::from(*index)).map(|p| p.owner())).flatten();
                    unit(&mut d, owner, *kind);
                }
                _ => {}
            }
        }
        (d != Self::default()).then_some(d)
    }

    /// The summary an `ACTION_CARD_PLAYED` payload carries (`None`: none, as at every version below 37).
    #[must_use]
    pub fn from_payload(p: &Payload) -> Option<Self> {
        let d = Self { target: p.seat(Key::DeclaredTarget), system: p.system(Key::DeclaredSystem), planet: p.planet(Key::DeclaredPlanet), units: p.units.clone() };
        (d.target.is_some() || d.system.is_some() || d.planet.is_some()).then_some(d)
    }

    fn write(&self, p: &mut Payload) {
        if let Some(x) = self.target {
            p.set(Key::DeclaredTarget, Val::Seat(x));
        }
        if let Some(x) = self.system {
            p.set(Key::DeclaredSystem, Val::System(x));
        }
        if let Some(x) = self.planet {
            p.set(Key::DeclaredPlanet, Val::Planet(x));
        }
        p.units = self.units.clone();
    }
}

fn card_event(kind: EventKind, who: Option<Seat>, card: ActionCard) -> EventRec {
    let mut payload = Payload::new();
    if let Some(who) = who {
        payload.set(Key::Player, Val::Seat(who));
    }
    payload.set(Key::Card, Val::Action(card));
    fx::event(kind, payload)
}

impl Announce {
    /// The announcement of `card` played by `who`; `has_effect` is whether the string side has an effect for it
    /// (`action_cards::effect_for`); `registered` whether a rules package registered the effect of `card` (only the inline
    /// runner has the host to run it). `None` when the core does not play the effect (the bail: the string runs).
    #[must_use]
    pub fn of(core: &CoreState, card: ActionCard, who: Seat, env: Env, has_effect: bool, registered: bool) -> Option<Self> {
        let effect = if !has_effect {
            Effect::Unresolved
        } else if let Some(simple) = Simple::of(card) {
            Effect::Simple(simple)
        } else if let Some(play) = Play::of(core, card, who, env) {
            Effect::Play(Box::new(play))
        } else if registered && Fx::of(card).is_none_or(|fx| !fx.nested()) {
            // A card the Fx table owns that refuses the position (a bail of its own) stays the string's. A card whose window is not
            // played from inside another window (`Fx::nested`: it reads facts only its own window supplies) is played by the
            // registration there.
            Effect::Registered
        } else {
            return None;
        };
        Some(Self { who, card, env, effect, stage: Stage::Start, played: false, declared: Vec::new() })
    }

    /// Whether the play stood (`false`: it was cancelled while announced). Meaningful once finished.
    #[must_use]
    pub const fn played(&self) -> bool {
        self.played
    }

    /// The system the Diplomacy primary performed by Overrule placed tokens in and the seats that got one (empty for any other play).
    #[must_use]
    pub fn placed_tokens(&self) -> Option<(crate::generated::System, Vec<Seat>)> {
        match &self.effect {
            Effect::Play(play) => play.placed_tokens().map(|(system, seats)| (system, seats.to_vec())),
            _ => None,
        }
    }

    /// The dice the effect rolled, in order.
    #[must_use]
    pub fn faces(&self) -> Vec<u32> {
        match &self.effect {
            Effect::Play(play) => play.faces().to_vec(),
            _ => Vec::new(),
        }
    }

    /// The dice the effect rolled as an ability does, to be kept in the ledger when the play was inside a window (see
    /// [`Play::ability_roll`]).
    #[must_use]
    pub fn ability_roll(&self) -> Option<(Seat, Vec<u8>, Option<u8>)> {
        match &self.effect {
            Effect::Play(play) => play.ability_roll(),
            _ => None,
        }
    }

    /// Go on until the effect asks (the question) or the flow is finished (`None`).
    ///
    /// # Errors
    /// What the resolver refuses with.
    pub fn advance<R: Runner>(&mut self, rt: &mut R) -> Result<Option<Choice>, TimingError> {
        if self.stage == Stage::Start {
            self.stage = Stage::Resolving;
            rt.state().transient_mut().misc.action_card_plays.push((self.who, self.card));
            // Rules version 37: every declaration before the windows of the play (a cancelled card has revealed its targets, applied nothing).
            let version = {
                let s = rt.read().0;
                // A window lent no meta slice: the version the adapter's play facts carry.
                if s.loaded.has(crate::state::Slice::Meta) { s.meta().rules_version } else { self.env.facts.rules_version }
            };
            let declared = if version >= RULES_DECLARE_BEFORE_SABOTAGE && !self.env.facts.string_order { self.declare(rt) } else { Vec::new() };
            let mut event = card_event(EventKind::ActionCardPlayed, Some(self.who), self.card);
            // The declarations are public: the windows (and whoever decides in them) see what the card names (version 37 only: below it
            // nothing is declared and the payload is the old one).
            if let Some(d) = Declared::of(rt.read().0, &declared) {
                d.write(&mut event.payload);
            }
            let announced = rt.emit(event)?;
            if announced.cancelled {
                // The card is still spent when cancelled: 1.15 lets a WHEN ability cancel the event, not un-spend the card.
                self.discard(rt)?;
                self.stage = Stage::Done;
                return Ok(None);
            }
            match &mut self.effect {
                Effect::Simple(simple) => super::play_simple(rt.state(), self.who, *simple, self.env),
                Effect::Play(play) => {
                    rt.with_sx(|sx| play.begin(sx));
                    self.declared = declared;
                }
                Effect::Registered => {
                    // A registered effect asks through the tape: the tape hands it the declared answers.
                    let had = !declared.is_empty();
                    if had {
                        rt.with_sx(|sx| sx.tape.set_declared(declared));
                    }
                    let ran = rt.run_registered_play(self.who, self.card);
                    if had {
                        rt.with_sx(|sx| sx.tape.clear_declared());
                    }
                    ran?;
                }
                Effect::Unresolved => {
                    rt.emit(card_event(EventKind::ActionCardUnresolved, None, self.card))?;
                }
            }
        }
        if self.stage == Stage::Resolving {
            if let Effect::Play(play) = &mut self.effect {
                // The declared answers, while the effect asks the same questions (a position the windows of the play changed may make one
                // differ: from there on the effect asks).
                while play.asking() && !self.declared.is_empty() {
                    let now = {
                        let (s, k) = rt.read();
                        play.ask_of(s, k)
                    };
                    let (asked, pick) = self.declared.remove(0);
                    if now.as_ref() != Some(&asked) || rt.with_sx(|sx| play.choose(sx, pick)).is_err() {
                        self.declared.clear();
                    }
                }
                self.declared.clear();
            }
            if let Effect::Play(play) = &self.effect
                && play.asking()
            {
                let (s, k) = rt.read();
                return Ok(play.ask_of(s, k));
            }
            if let Effect::Play(play) = &self.effect
                && play.unsupported()
            {
                rt.unknown(Unknown::MissingFact);
            }
            self.discard(rt)?;
            // An effect may have staged a destruction (Direct Hit, Courageous to the End): a rules package that registered
            // the announcement of the removals gives them their windows; otherwise it is the string's.
            // The announcement is ONE pass over what the effect staged, as the string's (`reactions::announce`): what the announced
            // `SHIP_DESTROYED` windows stage in turn (the Yin flagship takes every ship with it) waits for the next announcement of the
            // enclosing window, the string's too. Only a table with no announcement leaves the effect's own removals unannounced.
            let announced = rt.after_play()?;
            if !announced && !rt.state().transient().combat.pending_destructions.is_empty() {
                rt.unknown(Unknown::PendingDestructions);
            }
            self.played = true;
            self.stage = Stage::Done;
        }
        Ok(None)
    }

    /// Rules version 37: the player's declarations, before the announcement. The effect is run on a scratch copy of the position (state,
    /// resolver, a tape of its own, so nothing real moves and no die is drawn) up to its next question; while that is a question of the
    /// player, put before any random event (a chance request on the scratch tape) and any emitted event, it is asked for real now and the
    /// scratch run starts again with the answers so far. The answers go to the effect when it resolves (`advance`; the tape for a
    /// registered effect). A stamp, a card with no effect and a card whose first stop is a die or another seat's question declare nothing.
    fn declare<R: Runner>(&self, rt: &mut R) -> Vec<(Choice, Pick)> {
        let mut declared: Vec<(Choice, Pick)> = Vec::new();
        if !matches!(self.effect, Effect::Play(_) | Effect::Registered) {
            return declared;
        }
        while declared.len() < MAX_DECLARED {
            let picks: Vec<Pick> = declared.iter().map(|(_, p)| *p).collect();
            let Some(choice) = rt.with_sx(|sx| self.scratch_next(sx, &picks)) else { break };
            let pick = rt.ask(&choice);
            declared.push((choice, pick));
        }
        declared
    }

    /// The player's next declaration after `picks` (see [`Self::declare`]); `None` when the declarations are over.
    fn scratch_next(&self, sx: &mut Sx<'_>, picks: &[Pick]) -> Option<Choice> {
        let mut state = sx.state.clone();
        let mut resolver = sx.resolver.clone();
        let mut tape = Tape::default();
        let first_id = *sx.next_id;
        let mut next_id = first_id;
        let mut emitted = Vec::new();
        let mut scratch = Sx { state: &mut state, kernel: sx.kernel, resolver: &mut resolver, table: sx.table, tape: &mut tape, next_id: &mut next_id, emitted: &mut emitted };
        let is_chance = |c: &Choice| matches!(c.ask, crate::choice::Ask::Generic(crate::choice::generic::Ask::Chance(_)));
        match &self.effect {
            Effect::Play(play) => {
                let mut play = (**play).clone();
                play.begin(&mut scratch);
                let mut given = picks.iter();
                loop {
                    if scratch.tape.needed().is_some() || *scratch.next_id != first_id || !play.asking() {
                        return None;
                    }
                    let choice = play.ask_of(scratch.state, scratch.kernel)?;
                    if choice.actor != self.who || is_chance(&choice) {
                        return None;
                    }
                    match given.next() {
                        None => return Some(choice),
                        Some(p) => play.choose(&mut scratch, *p).ok()?,
                    }
                }
            }
            Effect::Registered => {
                let card_play = scratch.table.card_play(self.card).copied()?;
                for p in picks {
                    scratch.tape.push(*p);
                }
                let mut host = crate::kernel::ability::RulesHost { state: &mut *scratch.state, kernel: scratch.kernel, table: scratch.table, tape: &mut *scratch.tape, next_id: &mut *scratch.next_id };
                let _ = (card_play.effect)(&mut host, &mut *scratch.resolver, self.who, self.card);
                let needed = tape.needed()?.clone();
                (needed.actor == self.who && !is_chance(&needed) && tape.exhausted()).then_some(needed)
            }
            _ => None,
        }
    }

    /// `announce_discard`: the card is on the pile (Data Skimmer aside), `last_action_discarded` names it, and the
    /// discard is announced.
    fn discard<R: Runner>(&mut self, rt: &mut R) -> Result<(), TimingError> {
        if rt.facts().plays.as_ref().is_some_and(|p| p.skimmer) {
            rt.unknown(Unknown::DataSkimmer);
        }
        let s = rt.state();
        s.cards_mut().discarded_action.edit().push(self.card);
        s.transient_mut().combat.last_action_discarded = Some((self.who, self.card));
        rt.emit(card_event(EventKind::ActionCardDiscarded, Some(self.who), self.card))?;
        Ok(())
    }

    /// Run the flow with every question going to the tape (inside an effect, or at the close of a window); whether
    /// the play stood.
    ///
    /// # Errors
    /// What the resolver refuses with.
    pub fn run_inline<R: Runner>(&mut self, rt: &mut R) -> Result<bool, TimingError> {
        while let Some(choice) = self.advance(rt)? {
            let pick = rt.ask(&choice);
            let Effect::Play(play) = &mut self.effect else { break };
            if rt.with_sx(|sx| play.choose(sx, pick)).is_err() {
                break;
            }
        }
        Ok(self.played)
    }
}

impl Window for Announce {
    type Stage = Stage;

    fn stage(&self) -> Stage {
        self.stage
    }

    fn step(&mut self, sx: &mut Sx<'_>) -> Next {
        // A refused announcement (the nesting limit) ends the flow, as the string run unwinds.
        match self.advance(sx) {
            Ok(Some(_)) => match &self.effect {
                Effect::Play(play) => Next::Continue(play.any_ask()),
                _ => Next::Done,
            },
            Ok(None) | Err(_) => Next::Done,
        }
    }

    fn ask_of(&self, s: &CoreState, k: &Kernel) -> Option<Choice> {
        match &self.effect {
            Effect::Play(play) if self.stage == Stage::Resolving => play.ask_of(s, k),
            _ => None,
        }
    }

    fn answer(&mut self, sx: &mut Sx<'_>, pick: Pick) -> Result<(), Illegal> {
        match &mut self.effect {
            Effect::Play(play) => play.choose(sx, pick),
            _ => Err(Illegal),
        }
    }
}

/// The unit form and the facts a seat's plays read, from the adapter's facts (`None`: the adapter computed none).
fn env_of(rt: &impl Runner, who: Seat) -> Option<Env> {
    let f = rt.facts().plays.as_ref()?;
    let seat = f.seats.iter().find(|s| s.who == who)?;
    let env = Env {
        mahact_held: seat.mahact_held,
        scope: crate::tables::Scope(f.scope),
        blanked: f.blanked,
        action_card: f.action_card,
        supply_base: f.supply_base,
        note_order: f.note_order,
        infantry: Placed { unit: seat.infantry.0, on_card: seat.infantry.1 },
        cruiser: Placed { unit: seat.cruiser.0, on_card: seat.cruiser.1 },
        fighter: Placed { unit: Some(crate::generated::Unit::FighterI), on_card: seat.fighter_on_card },
        facts: super::Facts {
            rules_version: f.rules_version,
            tech_order: f.tech_order,
            roster: f.roster,
            reveal: seat.reveal.unwrap_or_default(),
            neutral: f.shared.neutral,
            agent_offered: seat.more.agent_offered,
            destroyer: Placed { unit: seat.more.destroyer.0, on_card: seat.more.destroyer.1 },
            dreadnought: Placed { unit: seat.more.dreadnought.0, on_card: seat.more.dreadnought.1 },
            mech: Placed { unit: seat.more.mech.0, on_card: seat.more.mech.1 },
            pds: Placed { unit: seat.more.pds.0, on_card: seat.more.pds.1 },
            spacedock: Placed { unit: seat.more.spacedock.0, on_card: seat.more.spacedock.1 },
            holder_deepwrought: seat.more.holder_deepwrought,
            replenish_events: f.shared.replenish_events,
            fracture_in_play: f.shared.fracture_in_play,
            own_breakthrough: f.shared.own_breakthrough,
            unit_order: f.shared.unit_order,
            courageous_subtype: f.shared.courageous_subtype,
            courageous_cause: f.shared.courageous_cause,
            hits: f.shared.hits,
            // The position's own map (a window lent the Map slice): Exploration Probe reaches the systems next to its ships and Experimental
            // Battlestation the docks next to the active system; without it both do what the string does without a galaxy (integration 15, M2).
            // (Mutation, lane Q: `false` is killed by `native_play::an_exploration_probe_played_from_the_menu_...`; `true` is not killed by any test and is
            // equivalent where it can be told apart: without the slice `core.galaxy()` is `None` in a release build, as `false` is, and a debug assertion in a
            // test build; Exploration Probe is a component action and always has the map; whether every window that can play Experimental Battlestation is lent it was not checked.)
            map: rt.read().0.loaded.has(crate::state::Slice::Map),
            ..super::Facts::default()
        },
    };
    Some(env)
}

/// Announce and resolve a card inside an effect or at the close of a window. `false`: the play was cancelled
/// (or the core cannot play it, in which case the run is marked unknown and the adapter falls back).
///
/// # Errors
/// What the resolver refuses with.
pub fn play_inline<R: Runner>(rt: &mut R, who: Seat, card: ActionCard) -> Result<bool, TimingError> {
    let Some(env) = env_of(rt, who) else {
        rt.unknown(Unknown::PlayFacts);
        return Ok(false);
    };
    let has_effect = rt.facts().plays.as_ref().is_some_and(|f| f.has_effect.get(card as usize).copied().unwrap_or(false));
    let registered = rt.has_registered_play(card);
    let Some(mut announce) = Announce::of(rt.state(), card, who, env, has_effect, registered) else {
        rt.unknown(Unknown::PlayFacts);
        return Ok(false);
    };
    let played = announce.run_inline(rt)?;
    // Inside a window the string notes the dice of a card's effect as the roll of an ability (`nested.ability_dice`); the component action
    // (the play window of the action-card area) notes none. A window lent no ledger keeps none.
    if let Some((owner, faces, hits_on)) = announce.ability_roll()
        && rt.state().loaded.has(crate::state::Slice::Ledger)
    {
        let purpose = if hits_on.is_some() { super::effects::BATTLESTATION_ROLLS } else { super::effects::COURAGEOUS_ROLLS };
        rt.state().ledger_mut().dice.push(crate::state::RollRec {
            purpose: crate::state::RollPurpose::Ability(purpose),
            owner: Some(owner),
            unit: None,
            planet: None,
            scene: None,
            hits_on,
            faces: faces.into_iter().collect(),
            rerolled: 0,
        });
    }
    Ok(played)
}

/// The close of a window (rules version 3): the cards declared in it are announced now, once every declaration is
/// in, each in declaration order (`AbilityTable::on_close`).
///
/// # Errors
/// What the resolver refuses with.
pub fn announce_declared(rt: &mut Inline<'_, '_>) -> Result<(), TimingError> {
    if rt.state().transient().misc.declared_card_plays.is_empty() {
        return Ok(());
    }
    let declared = std::mem::take(&mut rt.state().transient_mut().misc.declared_card_plays);
    for (who, card) in declared.as_slice() {
        play_inline(rt, *who, *card)?;
    }
    Ok(())
}

/// Install the close hook in the table.
pub fn register(t: &mut AbilityTable) {
    t.on_close = Some(announce_declared);
}

/// Whether the core plays the effect of `card` (a stamp, or a card with a window).
#[must_use]
pub fn plays(card: ActionCard) -> bool {
    Simple::of(card).is_some() || Fx::of(card).is_some()
}

/// Whether the core plays `card` from a reaction window: [`plays`], or an effect a rules package registered in the table. Reflective
/// Shielding stages hits that the window of the use of SUSTAIN DAMAGE absorbs right after its event (`SustainOffer`, the combat
/// machine), as the string sustain step does.
#[must_use]
pub fn plays_in(t: &AbilityTable, card: ActionCard) -> bool {
    Simple::of(card).is_some() || Fx::of(card).is_some_and(Fx::nested) || t.card_play(card).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::driver::{Driver, Status};
    use crate::generated::{Faction, System, Unit};
    use crate::kernel::Resolver;
    use crate::state::{Code, PendingDestruction, Player, Players};

    fn env() -> Env {
        Env {
            mahact_held: 0,
            scope: crate::tables::Scope(u32::MAX),
            blanked: false,
            action_card: Code(0),
            supply_base: Code(0),
            note_order: |a, b| a.cmp(&b),
            infantry: Placed::NONE,
            cruiser: Placed::NONE,
            fighter: Placed::NONE,
            facts: crate::rules::action_cards::Facts::default(),
        }
    }

    fn two_seats() -> CoreState {
        let mut s = CoreState::all_loaded();
        s.players = Players::from_vec(vec![Player::new(Seat(0), Faction::TheArborec), Player::new(Seat(1), Faction::TheEmiratesOfHacan)]);
        s
    }

    fn run(a: Announce, s: &mut CoreState, table: AbilityTable) -> Driver<Announce> {
        let k = Kernel::plain();
        let mut d = Driver::new(a, Resolver::new(&[Seat(0), Seat(1)], Some(Seat(0))), table, 1);
        let mut status = d.run(s, &k).unwrap();
        while let Status::Asking(choice) = status {
            let pick = choice.pick(0).unwrap();
            status = d.resume(s, &k, pick).unwrap();
        }
        d
    }

    fn plays_table() -> AbilityTable {
        let mut t = AbilityTable::default();
        t.facts.plays = crate::kernel::ability::Plays::of(Some(crate::kernel::ability::PlayFacts {
            scope: u32::MAX,
            blanked: false,
            action_card: Code(0),
            supply_base: Code(0),
            note_order: |a, b| a.cmp(&b),
            seats: Vec::new(),
            name_group: Vec::new(),
            has_effect: Vec::new(),
            skimmer: false,
            roster: None,
            rules_version: u32::MAX,
            tech_order: |a, b| a.cmp(&b),
            shared: crate::kernel::ability::SharedPlay::default(),
        }));
        t
    }

    #[test]
    fn a_stamp_card_is_announced_resolved_and_discarded_in_order() {
        let mut s = two_seats();
        let a = Announce::of(&s, ActionCard::MoraleBoost1, Seat(0), env(), true, false).unwrap();
        let d = run(a, &mut s, plays_table());
        let kinds: Vec<EventKind> = d.emitted.iter().map(|e| e.kind).collect();
        assert_eq!(kinds, [EventKind::ActionCardPlayed, EventKind::ActionCardDiscarded]);
        assert!(d.window.played());
        assert_eq!(s.cards().discarded_action.as_slice(), &[ActionCard::MoraleBoost1]);
        assert_eq!(s.transient().combat.last_action_discarded, Some((Seat(0), ActionCard::MoraleBoost1)));
        assert_eq!(s.transient().misc.action_card_plays.as_slice(), &[(Seat(0), ActionCard::MoraleBoost1)]);
        assert!(s.players().by_seat(Seat(0)).unwrap().card_timers.combat_bonus_round.is_some(), "the stamp was applied");
    }

    #[test]
    fn a_card_the_string_side_has_no_effect_for_is_announced_unresolved() {
        let mut s = two_seats();
        let a = Announce::of(&s, ActionCard::Spy, Seat(0), env(), false, false).unwrap();
        let d = run(a, &mut s, plays_table());
        let kinds: Vec<EventKind> = d.emitted.iter().map(|e| e.kind).collect();
        assert_eq!(kinds, [EventKind::ActionCardPlayed, EventKind::ActionCardUnresolved, EventKind::ActionCardDiscarded]);
    }

    /// A rules package registers the effect of a card (`AbilityTable::add_card_play`); the component action's window plays it
    /// on the host built from its own services, as an inline play does.
    #[test]
    fn a_registered_effect_runs_in_the_component_actions_window() {
        use crate::kernel::ability::CardPlay;
        fn bump(host: &mut crate::kernel::ability::RulesHost<'_>, _: &mut Resolver, who: Seat, _: ActionCard) -> Result<(), TimingError> {
            host.state.players_mut().by_seat_mut(who).unwrap().econ.fleet_tokens += 7;
            Ok(())
        }
        let mut s = two_seats();
        let before = s.players().by_seat(Seat(0)).unwrap().econ.fleet_tokens;
        let a = Announce::of(&s, ActionCard::Parley, Seat(0), env(), true, true).unwrap();
        let mut table = plays_table();
        table.add_card_play(CardPlay { covers: |c| c == ActionCard::Parley, effect: bump });
        let d = run(a, &mut s, table);
        assert!(d.window.played());
        assert_eq!(s.players().by_seat(Seat(0)).unwrap().econ.fleet_tokens, before + 7, "the registered effect ran");
        let kinds: Vec<EventKind> = d.emitted.iter().map(|e| e.kind).collect();
        assert_eq!(kinds, [EventKind::ActionCardPlayed, EventKind::ActionCardDiscarded]);
    }

    /// A galvanized ground force that falls is staged with the string's trailing `|g` field (the `Word::Galvanized` of the typed
    /// row), where a plain one has none (package W10; before it the run was unknown and the adapter kept the string's).
    #[test]
    fn a_galvanized_ground_force_that_falls_is_staged_with_the_galvanized_field() {
        use crate::generated::{Planet, PlanetTrait};
        use crate::keys::{Atom, MarkKey, MarkVal, Word};
        let fields_staged = |s: &CoreState| -> Vec<Vec<MarkVal>> {
            s.marks()
                .tail
                .iter()
                .filter(|(k, _)| matches!(k, MarkKey::PrivateStagedGround(_)))
                .map(|(_, v)| match v {
                    MarkVal::Rec(f) => f.clone(),
                    other => panic!("a record: {other:?}"),
                })
                .collect()
        };
        let mut s = two_seats();
        let planet = *Planet::ALL.iter().find(|p| p.data().system.is_some() && p.data().traits.contains(&PlanetTrait::Hazardous)).unwrap();
        let system = planet.data().system.unwrap();
        fx::place_unit(&mut s, Seat(1), system, Some(planet), Unit::InfantryI);
        s.board_mut().planet_mut(planet).units.as_mut_slice()[0] = crate::state::Piece::new(Unit::InfantryI, Seat(1)).with_galvanized(true);
        let a = Announce::of(&s, ActionCard::UnstablePlanet, Seat(0), env(), true, false).unwrap();
        let d = run(a, &mut s, plays_table());
        assert_eq!(d.unknown(), None);
        let rows = fields_staged(&s);
        assert_eq!(rows.len(), 1, "{rows:?}");
        assert_eq!(rows[0].len(), 8);
        assert_eq!(rows[0][7], MarkVal::Atom(Atom::Word(Word::Galvanized)));
        // Without the galvanized token the same fall is staged as a ground-force row of seven fields.
        let mut s = two_seats();
        fx::place_unit(&mut s, Seat(1), system, Some(planet), Unit::InfantryI);
        let a = Announce::of(&s, ActionCard::UnstablePlanet, Seat(0), env(), true, false).unwrap();
        let d = run(a, &mut s, plays_table());
        assert_eq!(d.unknown(), None);
        let rows = fields_staged(&s);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].len(), 7);
    }

    /// The cards of package B6d read facts only the adapter's play window supplies (forms, roster, map, traders): from inside
    /// another window they are the string's, and the census says so (found by the first run of the slot test of Reveal
    /// Prototype, which played with default facts). Courageous To The End since package W15 is not among them, nor are the seven cards of lane H: they run
    /// hit flows of the combat area as child windows through the links the play window's table carries, and the texts of their
    /// questions and events are the play window's facts (their reaction windows are the combat area's, B12).
    #[test]
    fn the_b6d_cards_are_not_played_from_inside_another_window() {
        let t = AbilityTable::default();
        for card in [ActionCard::FireTeam, ActionCard::ScrambleFrequency, ActionCard::ExplorationProbe, ActionCard::Strategize2, ActionCard::Overrule] {
            assert!(plays(card), "{card:?} has a window of its own");
            assert!(!plays_in(&t, card), "{card:?}");
        }
        assert!(plays_in(&t, ActionCard::Rally) && plays_in(&t, ActionCard::Intercept));
        // Lane H: the hosts of the activation, the movement, the control gain, the vote and the transaction hand the play facts.
        for card in [ActionCard::Upgrade, ActionCard::DecoyOperation, ActionCard::LieInWait, ActionCard::Bribery, ActionCard::HarnessEnergy, ActionCard::Infiltrate, ActionCard::ExperimentalBattlestation] {
            assert!(plays_in(&t, card), "{card:?}");
        }
        // Lane H3: Crash Landing is played from the window of the loss of the last ship (the hit assignment is the host; the card places the
        // ground force it saves on a planet of the system).
        assert!(plays_in(&t, ActionCard::CrashLanding));
        // W4: Reveal Prototype is played from a reaction slot (the adapter carries its facts; a table without the links declines the run).
        assert!(plays_in(&t, ActionCard::RevealPrototype));
        // W11: Ghost Squad and Reflective Shielding are played from a window (the facts are handed in by the host; the hits of the
        // Reflective Shielding are absorbed by the window of the use).
        assert!(plays_in(&t, ActionCard::GhostSquad) && plays_in(&t, ActionCard::ReflectiveShielding));
        // W15: Courageous To The End is played from a window (its dice are the roll of an ability, its casualty question is described by the host).
        assert!(plays_in(&t, ActionCard::CourageousToTheEnd));
    }

    /// A card whose window is not played from inside another window (it reads facts only its own window supplies) but that a rules
    /// package registered is played by the registration there (`core-b12` registers Fire Team for the ground roll's tail); a card
    /// the window plays nested stays the window's, registered or not.
    #[test]
    fn a_registered_effect_wins_over_a_window_that_is_not_played_nested() {
        let s = two_seats();
        assert!(Announce::of(&s, ActionCard::FireTeam, Seat(0), env(), true, false).is_none(), "no facts and nothing registered");
        let fire_team = Announce::of(&s, ActionCard::FireTeam, Seat(0), env(), true, true).expect("a registered play");
        assert!(matches!(fire_team.effect, Effect::Registered));
        let spy = Announce::of(&s, ActionCard::Spy, Seat(0), env(), true, true).expect("a play");
        assert!(matches!(spy.effect, Effect::Play(_)), "a card the window plays nested is the window's");
    }

    /// Bail: a card with an effect the core does not play has no announcement (the string runs).
    #[test]
    fn bail_a_card_with_an_unported_effect_has_no_announcement() {
        let s = two_seats();
        assert!(Announce::of(&s, ActionCard::Parley, Seat(0), env(), true, false).is_none());
        assert!(Announce::of(&s, ActionCard::DirectHit1, Seat(0), env(), true, false).is_none());
    }

    /// Bail: destructions staged when the card is done (Direct Hit's removals are announced by the string).
    #[test]
    fn bail_a_play_that_leaves_staged_destructions_is_unknown() {
        let mut s = two_seats();
        s.transient_mut().combat.pending_destructions.push(PendingDestruction {
            system: System::ALL[0],
            owner: Seat(1),
            unit: Unit::ALL[0],
            reason: Code(0),
            during_space_combat: false,
        });
        let a = Announce::of(&s, ActionCard::MoraleBoost1, Seat(0), env(), true, false).unwrap();
        let d = run(a, &mut s, plays_table());
        assert_eq!(d.unknown(), Some(Unknown::PendingDestructions));
    }

    /// Bail: the Data Skimmer could take the discard (a breakthrough's pile, not the core's).
    #[test]
    fn bail_a_discard_the_data_skimmer_could_take_is_unknown() {
        let mut s = two_seats();
        let a = Announce::of(&s, ActionCard::MoraleBoost1, Seat(0), env(), true, false).unwrap();
        let mut table = plays_table();
        table.facts.plays.as_mut().unwrap().skimmer = true;
        let d = run(a, &mut s, table);
        assert_eq!(d.unknown(), Some(Unknown::DataSkimmer));
    }

    struct Emit;
    impl Window for Emit {
        type Stage = ();
        fn stage(&self) {}
        fn step(&mut self, sx: &mut Sx<'_>) -> Next {
            let _ = sx.emit(fx::event(EventKind::ActionCardDiscarded, Payload::new()));
            Next::Done
        }
        fn ask_of(&self, _: &CoreState, _: &Kernel) -> Option<Choice> {
            None
        }
        fn answer(&mut self, _: &mut Sx<'_>, _: Pick) -> Result<(), Illegal> {
            Err(Illegal)
        }
    }
    impl Clone for Emit {
        fn clone(&self) -> Self {
            Self
        }
    }

    /// Reflective Shielding played inside a window stages its hits against the producer of the hit that was cancelled; the window of
    /// the use of SUSTAIN DAMAGE absorbs them right after its event (`SustainOffer`, the combat machine). The play is not unknown.
    #[test]
    fn reflective_shielding_played_inside_a_window_stages_its_hits_and_is_not_unknown() {
        let mut s = two_seats();
        s.players_mut().by_seat_mut(Seat(0)).unwrap().cards.hand.push(ActionCard::ReflectiveShielding);
        s.transient_mut().combat.last_sustain = Some((System::ALL[0], Seat(0), Unit::DreadnoughtI, Seat(1), true));
        s.transient_mut().misc.declared_card_plays.push((Seat(0), ActionCard::ReflectiveShielding));
        let mut table = plays_table();
        table.facts.plays.as_mut().unwrap().seats.push(crate::kernel::ability::SeatPlay {
            who: Seat(0),
            mahact_held: 0,
            infantry: (None, 0),
            cruiser: (None, 0),
            fighter_on_card: 0,
            reveal: None,
            reveal_payable: false,
            more: crate::kernel::ability::SeatPlayMore::default(),
        });
        table.facts.plays.as_mut().unwrap().has_effect = vec![true; ActionCard::ALL.len()];
        register(&mut table);
        let k = Kernel::plain();
        let mut d = Driver::new(Emit, Resolver::new(&[Seat(0), Seat(1)], Some(Seat(0))), table, 1);
        assert_eq!(d.run(&mut s, &k).unwrap(), Status::Done);
        assert_eq!(d.unknown(), None);
        assert_eq!(s.transient().combat.pending_reflective_hits, Some((System::ALL[0], Seat(1), 2)));
    }

    /// Bail: a play from inside a window needs the adapter's facts; without them the run is unknown.
    #[test]
    fn bail_a_play_inside_a_window_without_the_adapter_facts_is_unknown() {
        let mut s = two_seats();
        s.transient_mut().misc.declared_card_plays.push((Seat(0), ActionCard::MoraleBoost1));
        // The close hook runs through the resolver: an emission of any event closes its windows.
        let mut table = AbilityTable::default();
        register(&mut table);
        let k = Kernel::plain();
        let mut d = Driver::new(Emit, Resolver::new(&[Seat(0), Seat(1)], Some(Seat(0))), table, 1);
        assert_eq!(d.run(&mut s, &k).unwrap(), Status::Done);
        assert_eq!(d.unknown(), Some(Unknown::PlayFacts));
    }

    // ---- Rules version 37: the declarations come before the windows of the play (docs/MCTS_SABOTAGE.md) -----------------------------

    /// A component-action style host: its step plays `card` for seat 0 inline (as `driver::turn::component::play_card` does).
    #[derive(Clone)]
    struct PlayAs(ActionCard);
    impl Window for PlayAs {
        type Stage = ();
        fn stage(&self) {}
        fn step(&mut self, sx: &mut Sx<'_>) -> Next {
            let _ = play_inline(sx, Seat(0), self.0);
            Next::Done
        }
        fn ask_of(&self, _: &CoreState, _: &Kernel) -> Option<Choice> {
            None
        }
        fn answer(&mut self, _: &mut Sx<'_>, _: Pick) -> Result<(), Illegal> {
            Err(Illegal)
        }
    }

    fn seat_play(who: Seat) -> crate::kernel::ability::SeatPlay {
        crate::kernel::ability::SeatPlay {
            who,
            mahact_held: 0,
            infantry: (None, 0),
            cruiser: (None, 0),
            fighter_on_card: 0,
            reveal: None,
            reveal_payable: false,
            more: crate::kernel::ability::SeatPlayMore::default(),
        }
    }

    /// Three seats; seat 0 holds `card`, seat 1 a Sabotage; seats 1 and 2 hold tactic tokens (Insubordination has two targets).
    fn sabotage_table(card: ActionCard, version: u32) -> (CoreState, AbilityTable) {
        let mut s = CoreState::all_loaded();
        s.players = Players::from_vec(vec![
            Player::new(Seat(0), Faction::TheArborec),
            Player::new(Seat(1), Faction::TheEmiratesOfHacan),
            Player::new(Seat(2), Faction::TheBaronyOfLetnev),
        ]);
        s.meta_mut().rules_version = version;
        for (seat, tokens) in [(0u8, 3u8), (1, 3), (2, 2)] {
            s.players_mut().by_seat_mut(Seat(seat)).unwrap().econ.tactic_tokens = tokens.into();
        }
        s.players_mut().by_seat_mut(Seat(1)).unwrap().cards.hand.push(ActionCard::Sabotage1);
        let mut table = plays_table();
        {
            let f = table.facts.plays.as_mut().unwrap();
            f.seats = vec![seat_play(Seat(0)), seat_play(Seat(1)), seat_play(Seat(2))];
            // Sabotage's effect is the cancel of the slot: announced unresolved here (no rules package registers it in this crate).
            f.has_effect = ActionCard::ALL.iter().map(|c| !matches!(c, ActionCard::Sabotage1)).collect();
            f.name_group = (0..ActionCard::COUNT).map(|i| u8::try_from(i % 250).unwrap()).collect();
            f.rules_version = version;
        }
        super::super::reaction_slot::register(&mut table);
        let _ = card;
        (s, table)
    }

    /// Run seat 0's play of `card` through the windows; `sabotage`: seat 1 plays its Sabotage when offered. The questions in the order asked.
    fn played_with_windows(card: ActionCard, version: u32, sabotage: bool, mut target: impl FnMut(&Choice) -> Pick) -> (CoreState, Vec<Choice>) {
        let (mut s, table) = sabotage_table(card, version);
        let k = Kernel::plain();
        let order = [Seat(0), Seat(1), Seat(2)];
        let mut resolver = Resolver::new(&order, Some(Seat(0)));
        resolver.register(table.registry(&s, &order, &mut |spec, who, _| crate::choice::reaction::AbilityId { kind: spec.kind, key: crate::state::Code(spec.slot.0 * 4 + u16::from(who.0)) }));
        let mut d = Driver::new(PlayAs(card), resolver, table, 1);
        let mut asked = Vec::new();
        let mut status = d.run(&mut s, &k).unwrap();
        while let Status::Asking(choice) = status {
            asked.push(choice.clone());
            let pick = match choice.ask {
                crate::choice::Ask::Cards(crate::choice::cards::Ask::Pick { .. }) => target(&choice),
                _ => {
                    let slot = choice.opts.iter().position(|o| matches!(o, crate::choice::Opt::Reaction(crate::choice::reaction::Opt::Ability(_))));
                    let decline = choice.decline_index();
                    match (sabotage, slot) {
                        (true, Some(at)) => choice.pick(at).unwrap(),
                        _ => decline.and_then(|i| choice.pick(i)).or_else(|| choice.pick(0)).unwrap(),
                    }
                }
            };
            status = d.resume(&mut s, &k, pick).unwrap();
        }
        (s, asked)
    }

    fn is_target(c: &Choice) -> bool {
        matches!(c.ask, crate::choice::Ask::Cards(crate::choice::cards::Ask::Pick { .. }))
    }

    fn pick_seat(seat: u8) -> impl FnMut(&Choice) -> Pick {
        move |c: &Choice| {
            let at = c.opts.iter().position(|o| *o == crate::choice::Opt::Cards(crate::choice::cards::Opt::Seat(Seat(seat)))).expect("the seat is a target");
            c.pick(at).unwrap()
        }
    }

    /// Version 37: the player names the target first, then seat 1 is offered its Sabotage, then the effect lands on the named seat.
    #[test]
    fn from_version_37_the_target_is_declared_before_the_sabotage_window() {
        let (s, asked) = played_with_windows(ActionCard::Insubordination, RULES_DECLARE_BEFORE_SABOTAGE, false, pick_seat(2));
        let first_target = asked.iter().position(is_target).expect("a target question");
        let first_window = asked.iter().position(|c| c.actor == Seat(1)).expect("seat 1's window of the play");
        assert!(first_target < first_window, "the target question comes first: {asked:#?}");
        assert_eq!(asked[first_target].actor, Seat(0));
        assert_eq!(asked.iter().filter(|c| is_target(c)).count(), 1, "the declared target is not asked again");
        assert_eq!(s.players().by_seat(Seat(2)).unwrap().econ.tactic_tokens, 1, "the effect hit the declared seat");
        assert_eq!(s.players().by_seat(Seat(1)).unwrap().econ.tactic_tokens, 3);
        assert_eq!(s.cards().discarded_action.as_slice(), &[ActionCard::Insubordination]);
    }

    /// The `ACTION_CARD_PLAYED` event of seat 0's play of Insubordination at `version` (seat 2 named), and the trigger seat 1's window saw.
    fn announced_event(version: u32) -> (EventRec, Option<crate::kernel::trigger::Trigger>) {
        let card = ActionCard::Insubordination;
        let (mut s, table) = sabotage_table(card, version);
        let k = Kernel::plain();
        let order = [Seat(0), Seat(1), Seat(2)];
        let mut resolver = Resolver::new(&order, Some(Seat(0)));
        resolver.register(table.registry(&s, &order, &mut |spec, who, _| crate::choice::reaction::AbilityId { kind: spec.kind, key: crate::state::Code(spec.slot.0 * 4 + u16::from(who.0)) }));
        let mut d = Driver::new(PlayAs(card), resolver, table, 1);
        let mut status = d.run(&mut s, &k).unwrap();
        let mut seen_trigger = None;
        while let Status::Asking(choice) = status {
            if choice.actor == Seat(1) {
                let facts = d.nested_facts().expect("the window's facts");
                seen_trigger = Some(crate::kernel::trigger::Trigger::from_event(&facts.event, facts.relation, &facts.chain));
            }
            let pick = if is_target(&choice) { pick_seat(2)(&choice) } else { choice.decline_index().and_then(|i| choice.pick(i)).or_else(|| choice.pick(0)).unwrap() };
            status = d.resume(&mut s, &k, pick).unwrap();
        }
        (d.emitted.iter().find(|e| e.kind == EventKind::ActionCardPlayed).cloned().expect("announced"), seen_trigger)
    }

    /// Version 37 (docs/MCTS_SABOTAGE2.md): the announcement carries the declared seat, the window's trigger names it as the subject, and
    /// the summary reads back; version 36 carries the old payload (player and card only) and a trigger without a subject.
    #[test]
    fn from_version_37_the_announcement_names_the_declared_target() {
        let (e, t) = announced_event(RULES_DECLARE_BEFORE_SABOTAGE);
        assert_eq!(e.payload.seat(Key::DeclaredTarget), Some(Seat(2)));
        assert_eq!(Declared::from_payload(&e.payload), Some(Declared { target: Some(Seat(2)), ..Declared::default() }));
        let t = t.expect("seat 1 was asked in the window");
        assert_eq!((t.actor, t.subject), (Some(Seat(0)), Some(Seat(2))));
        let (old, t) = announced_event(RULES_DECLARE_BEFORE_SABOTAGE - 1);
        assert_eq!(old.payload, card_event(EventKind::ActionCardPlayed, Some(Seat(0)), ActionCard::Insubordination).payload, "36: the old payload");
        assert_eq!(Declared::from_payload(&old.payload), None);
        assert_eq!(t.expect("asked").subject, None);
    }

    /// The summary of declared answers: seats, systems, planets and units; payments and other answers name nothing.
    #[test]
    fn the_declared_summary_names_the_board_answers_only() {
        use crate::choice::{cards, Opt};
        let s = two_seats();
        let c = |o: Opt| (Choice { actor: Seat(0), ask: crate::choice::Ask::Generic(crate::choice::generic::Ask::Confirm), ctx: crate::choice::Ctx {
            origin: crate::choice::Origin::ActionCard(ActionCard::LuckyShot),
            subtype: crate::choice::Subtype::Cards(crate::choice::cards::Subtype::Pick { card: ActionCard::LuckyShot, what: crate::choice::cards::What::Player }),
            optional: false,
            target: None,
            outstanding: crate::containers::SmallList::new(),
            space_battle: false,
            invasion_seq: None,
        }, opts: [o].into_iter().collect() }, Pick::Opt(o));
        let sys = System::ALL[3];
        let ship = |owner| Opt::Cards(cards::Opt::Ship { system: sys, index: 0, owner, kind: Unit::CruiserI });
        let d = Declared::of(&s, &[c(Opt::Cards(cards::Opt::Count(2))), c(ship(Seat(1))), c(ship(Seat(1))), c(Opt::Cards(cards::Opt::Seat(Seat(1))))]).unwrap();
        assert_eq!((d.target, d.system, d.planet), (Some(Seat(1)), Some(sys), None));
        assert_eq!(d.units.as_slice(), &[Tally { owner: Seat(1), unit: Unit::CruiserI, count: 2 }]);
        assert_eq!(Declared::of(&s, &[c(Opt::Cards(cards::Opt::Count(2)))]), None, "an amount names nothing of the board");
        let mut p = Payload::new();
        d.write(&mut p);
        assert_eq!(Declared::from_payload(&p), Some(d));
    }

    /// Version 36 (the old order, kept for its logs): the window first, the target while the effect resolves.
    #[test]
    fn below_version_37_the_sabotage_window_comes_before_the_target() {
        let (s, asked) = played_with_windows(ActionCard::Insubordination, RULES_DECLARE_BEFORE_SABOTAGE - 1, false, pick_seat(2));
        let first_target = asked.iter().position(is_target).expect("a target question");
        let first_window = asked.iter().position(|c| c.actor == Seat(1)).expect("seat 1's window of the play");
        assert!(first_window < first_target, "the window comes first: {asked:#?}");
        assert_eq!(s.players().by_seat(Seat(2)).unwrap().econ.tactic_tokens, 1);
    }

    /// Version 37, Sabotaged: the target was named (asked once), the card is cancelled and discarded, nothing of the effect applied.
    #[test]
    fn a_sabotaged_card_has_declared_its_target_and_applied_nothing() {
        let (s, asked) = played_with_windows(ActionCard::Insubordination, RULES_DECLARE_BEFORE_SABOTAGE, true, pick_seat(2));
        assert_eq!(asked.iter().filter(|c| is_target(c)).count(), 1, "{asked:#?}");
        assert!(is_target(&asked[0]), "the target is the first question: {asked:#?}");
        assert_eq!(s.players().by_seat(Seat(2)).unwrap().econ.tactic_tokens, 2, "cancelled: no token removed");
        assert_eq!(s.players().by_seat(Seat(1)).unwrap().econ.tactic_tokens, 3);
        assert!(s.players().by_seat(Seat(1)).unwrap().cards.hand.is_empty(), "the Sabotage was spent");
        assert!(s.cards().discarded_action.as_slice().contains(&ActionCard::Insubordination), "the cancelled card is discarded");
    }

    /// A card with no target (a stamp) is unchanged by the version: the window is its only question, the stamp is applied.
    #[test]
    fn a_card_with_no_target_plays_the_same_at_both_versions() {
        let mut runs = Vec::new();
        for version in [RULES_DECLARE_BEFORE_SABOTAGE - 1, RULES_DECLARE_BEFORE_SABOTAGE] {
            let (mut s, asked) = played_with_windows(ActionCard::MoraleBoost1, version, false, |_| panic!("no target"));
            assert!(asked.iter().all(|c| !is_target(c)));
            assert!(s.players().by_seat(Seat(0)).unwrap().card_timers.combat_bonus_round.is_some(), "the stamp was applied");
            s.meta_mut().rules_version = 0;
            runs.push((s, asked));
        }
        assert_eq!(runs[0].1, runs[1].1, "the same questions");
        assert!(runs[0].0 == runs[1].0, "the same position");
    }

    /// A registered effect (a rules package's, asked through the tape) declares its questions too: the answer given before the window is
    /// the one the effect takes, without asking again.
    #[test]
    fn a_registered_effect_takes_its_declared_answer_from_the_tape() {
        use crate::kernel::ability::CardPlay;
        fn choose_and_bump(host: &mut crate::kernel::ability::RulesHost<'_>, _: &mut Resolver, who: Seat, card: ActionCard) -> Result<(), TimingError> {
            let choice = Choice {
                actor: who,
                ask: crate::choice::Ask::Cards(crate::choice::cards::Ask::Pick { card, what: crate::choice::cards::What::Player }),
                ctx: crate::choice::Ctx {
                    origin: crate::choice::Origin::ActionCard(card),
                    subtype: crate::choice::Subtype::Cards(crate::choice::cards::Subtype::Pick { card, what: crate::choice::cards::What::Player }),
                    optional: false,
                    target: None,
                    outstanding: crate::containers::SmallList::new(),
                    space_battle: false,
                    invasion_seq: None,
                },
                opts: [Seat(1), Seat(2)].into_iter().map(|s| crate::choice::Opt::Cards(crate::choice::cards::Opt::Seat(s))).collect(),
            };
            if let Pick::Opt(crate::choice::Opt::Cards(crate::choice::cards::Opt::Seat(target))) = host.ask(&choice) {
                host.state.players_mut().by_seat_mut(target).unwrap().econ.fleet_tokens += 7;
            }
            Ok(())
        }
        for version in [RULES_DECLARE_BEFORE_SABOTAGE - 1, RULES_DECLARE_BEFORE_SABOTAGE] {
            let (mut s, mut table) = sabotage_table(ActionCard::Parley, version);
            table.add_card_play(CardPlay { covers: |c| c == ActionCard::Parley, effect: choose_and_bump });
            let k = Kernel::plain();
            let order = [Seat(0), Seat(1), Seat(2)];
            let mut resolver = Resolver::new(&order, Some(Seat(0)));
            resolver.register(table.registry(&s, &order, &mut |spec, who, _| crate::choice::reaction::AbilityId { kind: spec.kind, key: crate::state::Code(spec.slot.0 * 4 + u16::from(who.0)) }));
            let before = s.players().by_seat(Seat(2)).unwrap().econ.fleet_tokens;
            let mut d = Driver::new(PlayAs(ActionCard::Parley), resolver, table, 1);
            let mut asked = Vec::new();
            let mut status = d.run(&mut s, &k).unwrap();
            while let Status::Asking(choice) = status {
                asked.push(choice.clone());
                let pick = if is_target(&choice) { pick_seat(2)(&choice) } else { choice.decline_index().and_then(|i| choice.pick(i)).or_else(|| choice.pick(0)).unwrap() };
                status = d.resume(&mut s, &k, pick).unwrap();
            }
            assert_eq!(asked.iter().filter(|c| is_target(c)).count(), 1, "asked once at {version}: {asked:#?}");
            let target = asked.iter().position(is_target).unwrap();
            let window = asked.iter().position(|c| c.actor == Seat(1)).expect("seat 1's window");
            assert_eq!(target < window, version >= RULES_DECLARE_BEFORE_SABOTAGE, "{version}: {asked:#?}");
            assert_eq!(s.players().by_seat(Seat(2)).unwrap().econ.fleet_tokens, before + 7, "the declared seat got the effect");
        }
    }
}
