//! Heuristic answers for four asks the rule bot used to leave to the seeded random pick (`docs/MCTS_HEURISTICS.md`, bot version 9).
//!
//! Each of the four has its own staged knob in [`crate::tuning`] (off in every version up to 8, on in version 9, all four together with
//! `--heuristics on`):
//!
//! 1. `capacity_removal_rule`: the unit to lose when a system is over capacity ([`capacity_removal`]).
//! 2. `other_rerolls`: the rerolls other than Agnlan Oln's ([`reroll`]): Fire Team, War Funding, the Crown of Thalnos.
//! 3. `legendary_rule`: the legendary planets' offer and its follow-ups ([`legendary`]); also the rule seats' end-of-turn ask.
//! 4. `window_cards`: whether a reaction window's action card is worth playing, per card ([`window_cards`]).
//!
//! Every answer is one of the offered options; `None` leaves the question to the other rules (and the random pick).

use ti4_engine::choice::{Choice, ChoiceOption};
use ti4_engine::decision_context::DecisionTrigger;
use ti4_engine::fleet_strength::matchup;
use ti4_model::id::{PlayerId, SystemId};

use crate::view::{SeatView, View};
use crate::{
    RETREAT_MARGIN, WIN_MARGIN, fleet, hostile_space, is_ground, is_ship, planet_worth, tuning,
    unit_type,
};

/// The heuristic answer to `choice`, or `None` (no knob on, or no opinion).
#[must_use]
pub fn pick(choice: &Choice, seen: &dyn SeatView, me: &PlayerId) -> Option<usize> {
    let observed = seen.observed();
    let subtype = choice.context.as_ref().map(|c| c.subtype.as_str());
    if tuning::capacity_removal_rule()
        && choice.prompt.starts_with("remove a unit: over capacity")
        && choice.options.iter().all(|o| o.kind == "remove")
    {
        return capacity_removal(choice, observed, me);
    }
    let subtype = subtype?;
    if tuning::other_rerolls()
        && let Some(index) = reroll(choice, observed, subtype)
    {
        return Some(index);
    }
    if tuning::legendary_rule() && subtype.starts_with("legendary_") {
        return legendary(choice, observed, me, subtype);
    }
    if tuning::window_cards() && tuning::sabotage_sees_targets()
        && let Some(index) = cancel_window(choice, observed, me, subtype)
    {
        return Some(index);
    }
    if tuning::window_cards() {
        return window_cards(choice, seen, me, subtype);
    }
    None
}

fn decline(choice: &Choice) -> Option<usize> {
    choice.options.iter().position(ChoiceOption::is_decline)
}

fn by_id(choice: &Choice, id: &str) -> Option<usize> {
    choice.options.iter().position(|o| o.id == id)
}

// -- 1. over capacity -------------------------------------------------------------------------------------

/// A unit's weight when a system is over capacity: its value ([`ti4_engine::valuation::unit_value`]: a fighter 0.5, an infantry 1, a mech 3.5),
/// fighters weighing 2.5 times while hostile ships share the system (the fight is still to come) and ground forces twice while a planet
/// of the system holds hostile ground forces or no controller (the landing is still to come).
fn capacity_weight(seen: &dyn View, me: &PlayerId, system: &SystemId, unit: &str) -> f64 {
    let base = ti4_engine::valuation::unit_value(seen.content(), seen.sources(), unit);
    let Some(kind) = unit_type(seen, unit) else {
        return base;
    };
    let board = seen.system(system);
    if kind.is_ship() {
        let hostile_ships = board.units.iter().any(|u| &u.owner != me && is_ship(seen, u));
        return if hostile_ships { base * 2.5 } else { base };
    }
    if kind.is_ground_force() {
        let contested = board.planet_units.values().any(|units| units.iter().any(|u| &u.owner != me && is_ground(seen, u)))
            || board.planet_control.is_empty() && !board.planet_units.is_empty();
        return if contested { base * 2.0 } else { base };
    }
    base
}

/// Over capacity: the cheapest unit to lose, by [`capacity_weight`] (resource cost, then combat value through the table), the first
/// offered on a tie. Fighters and infantry go before mechs and capital ships.
fn capacity_removal(choice: &Choice, seen: &dyn View, me: &PlayerId) -> Option<usize> {
    let system = choice
        .details
        .get("system")
        .and_then(serde_json::Value::as_str)
        .map(SystemId::new)
        .or_else(|| choice.prompt.rsplit(" in ").next().map(SystemId::new))?;
    choice
        .options
        .iter()
        .enumerate()
        .filter_map(|(i, o)| {
            let unit = o.label.strip_prefix("remove ")?;
            Some((i, capacity_weight(seen, me, &system, unit)))
        })
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(i, _)| i)
}

// -- 2. the other rerolls ---------------------------------------------------------------------------------

/// The expected value of a unit a hit of ours kills, for the Crown of Thalnos trade.
const THALNOS_TARGET: f64 = 2.0;

/// Fire Team (a card), the Crown of Thalnos (relic and law) and War Funding (Letnev's note). Agnlan Oln and the Munitions have their own
/// rules in [`crate::answers`].
fn reroll(choice: &Choice, seen: &dyn View, subtype: &str) -> Option<usize> {
    match subtype {
        // A reroll of a miss cannot lose anything: a fresh die can only gain.
        "fire_team_reroll" => crate::answers::reroll_a_miss(choice),
        "crown_of_thalnos_relic_reroll" | "crown_of_thalnos_law_reroll" => thalnos(choice, seen),
        // The question exists only when the opponent rolled a hit or we missed: rerolling our misses always gains, the opponent's
        // dice regress to their mean.
        "war_funding" => by_id(choice, "use").or_else(|| decline(choice)),
        _ => None,
    }
}

/// The Crown of Thalnos: a die that hit stays; a miss is rerolled (+1) only when the hit chance times a target's value beats 1.25 times
/// the loss risk (the unit is destroyed when its reroll does not hit) times the unit's own value. Fighters and infantry reroll, capital
/// ships do not.
fn thalnos(choice: &Choice, seen: &dyn View) -> Option<usize> {
    let option = choice.options.iter().find(|o| o.kind == "reroll_die")?;
    let (Some(face), Some(on)) = (
        option.payload.get("face").and_then(serde_json::Value::as_i64),
        option.payload.get("hits_on").and_then(serde_json::Value::as_i64),
    ) else {
        return decline(choice);
    };
    if face >= on {
        return decline(choice);
    }
    let unit = option.payload.get("unit").and_then(serde_json::Value::as_str).unwrap_or_default();
    #[expect(clippy::cast_precision_loss, reason = "a die threshold")]
    let p_hit = ((12 - on).clamp(0, 10)) as f64 / 10.0;
    let own = ti4_engine::valuation::unit_value(seen.content(), seen.sources(), unit);
    if p_hit * THALNOS_TARGET > 1.25 * (1.0 - p_hit) * own {
        choice.options.iter().position(|o| o.kind == "reroll_die")
    } else {
        decline(choice)
    }
}

// -- 3. the legendary planets -----------------------------------------------------------------------------

/// The order the offer is answered in: every ability is free (the card readies again each round), so every one is used, the Acropolis
/// after the others (it can ready a card spent this turn) and Jupiter Brain last. The Galactic Council (discard a secret to draw one,
/// with no way back) is never used: a secret's worth is not known here.
const OFFER_ORDER: &[&str] = &[
    "mallice",
    "lockedmallice",
    "hopesend",
    "primor",
    "mirage",
    "faunus",
    "industrex",
    "garbozia",
    "emelpar",
    "thundersedge",
];

/// The legendary planets, per planet:
///
/// * Exterrix Headquarters (Mallice): convert all commodities when there are two or more, else two trade goods.
/// * Imperial Arms Vault (Hope's End): the mech, else the card; the mech goes where [`best_planet_option`] says.
/// * The Atrament (Primor): two infantry, same planet rule.
/// * Mirage Flight Academy: two fighters into the system with hostile ships, else the one with the most free capacity.
/// * The Acropolis (Emelpar): ready a spent legendary card, else the richest planet, then a technology, a relic, a leader.
/// * Maxis Central Control (Faunus): the planet that is worth most. Aurex Mechanica (Industrex): the dearest ship the seat's upgrades unlock, in
///   the system with most of its ships. Dok 'N Pic's Salvage Yard (Garbozia): the first card.
/// * Jupiter Brain: used (an extra action). The Galactic Council: declined.
fn legendary(choice: &Choice, seen: &dyn View, me: &PlayerId, subtype: &str) -> Option<usize> {
    match subtype {
        "legendary_end_of_turn" | "legendary_pass" => {
            for planet in OFFER_ORDER {
                if let Some(index) = by_id(choice, planet) {
                    return Some(index);
                }
            }
            decline(choice)
        }
        "legendary_exterrix" => {
            let commodities = seen.seat(me).map_or(0, |s| s.commodities);
            if commodities >= 2 {
                by_id(choice, "convert").or_else(|| by_id(choice, "goods"))
            } else {
                by_id(choice, "goods").or_else(|| by_id(choice, "convert"))
            }
        }
        "legendary_arms_vault" => by_id(choice, "mech").or_else(|| by_id(choice, "card")),
        "legendary_place" => {
            if choice.prompt.starts_with("Mirage") {
                fighter_system(choice, seen, me)
            } else {
                best_planet_option(choice, seen, me)
            }
        }
        "legendary_acropolis" => acropolis(choice, seen),
        "legendary_maxis" => best_planet_option(choice, seen, me).or_else(|| decline(choice)),
        "legendary_salvage" => choice.options.iter().position(|o| !o.is_decline()).or_else(|| decline(choice)),
        "legendary_aurex" => aurex(choice, seen, me).or_else(|| decline(choice)),
        // The Council: the follow-up has no decline; the first secret (never reached, the offer is declined).
        _ => choice.options.iter().position(|o| !o.is_decline()),
    }
}

/// The option `<system>|<planet>` whose planet is worth most; with hostile ships in the system or an own ground-force shortage it counts
/// double.
fn best_planet_option(choice: &Choice, seen: &dyn View, me: &PlayerId) -> Option<usize> {
    choice
        .options
        .iter()
        .enumerate()
        .filter(|(_, o)| !o.is_decline())
        .filter_map(|(i, o)| {
            let (system, planet) = o.id.split_once('|')?;
            let mut worth = planet_worth(seen, planet);
            let board = seen.system(&SystemId::new(system));
            if board.units.iter().any(|u| &u.owner != me && is_ship(seen, u)) {
                worth *= 2.0;
            }
            Some((i, worth))
        })
        .max_by(|a, b| a.1.total_cmp(&b.1).then(b.0.cmp(&a.0)))
        .map(|(i, _)| i)
}

/// Mirage: the system option (its id is the system) with hostile ships, else with most capacity left (capacity less fighters and ground
/// forces already in the space area).
fn fighter_system(choice: &Choice, seen: &dyn View, me: &PlayerId) -> Option<usize> {
    choice
        .options
        .iter()
        .enumerate()
        .filter(|(_, o)| !o.is_decline())
        .map(|(i, o)| {
            let board = seen.system(&SystemId::new(&o.id));
            let hostile = board.units.iter().any(|u| &u.owner != me && is_ship(seen, u));
            let own = fleet(seen, me, board.units.iter().filter(|u| &u.owner == me && is_ship(seen, u)));
            let carried = board
                .units
                .iter()
                .filter(|u| &u.owner == me && !is_ship(seen, u) || &u.owner == me && u.type_id.as_str().starts_with("fighter"))
                .count();
            #[expect(clippy::cast_precision_loss, reason = "small counts")]
            let room = own.capacity as f64 - carried as f64;
            (i, if hostile { 100.0 + room } else { room })
        })
        .max_by(|a, b| a.1.total_cmp(&b.1).then(b.0.cmp(&a.0)))
        .map(|(i, _)| i)
}

/// The Acropolis: what is worth readying, by the option id's kind prefix.
fn acropolis(choice: &Choice, seen: &dyn View) -> Option<usize> {
    choice
        .options
        .iter()
        .enumerate()
        .filter(|(_, o)| !o.is_decline())
        .map(|(i, o)| {
            let (kind, rest) = o.id.split_once('|').unwrap_or(("", &o.id));
            let score = match kind {
                "legendary" => 100.0,
                "planet" => 10.0 + planet_worth(seen, rest),
                "technology" => 8.0,
                "relic" => 6.0,
                _ => 4.0,
            };
            (i, score)
        })
        .max_by(|a, b| a.1.total_cmp(&b.1).then(b.0.cmp(&a.0)))
        .map(|(i, _)| i)
}

/// Aurex Mechanica: the option `<ship>|<system>` of the dearest ship, in the system holding most of the seat's ships.
fn aurex(choice: &Choice, seen: &dyn View, me: &PlayerId) -> Option<usize> {
    choice
        .options
        .iter()
        .enumerate()
        .filter(|(_, o)| !o.is_decline())
        .filter_map(|(i, o)| {
            let (ship, system) = o.id.split_once('|')?;
            let value = ti4_engine::valuation::unit_value(seen.content(), seen.sources(), ship);
            let ships = seen.system(&SystemId::new(system)).units.iter().filter(|u| &u.owner == me && is_ship(seen, u)).count();
            #[expect(clippy::cast_precision_loss, reason = "small counts")]
            Some((i, value * 100.0 + ships as f64))
        })
        .max_by(|a, b| a.1.total_cmp(&b.1).then(b.0.cmp(&a.0)))
        .map(|(i, _)| i)
}

// -- 4. action cards in reaction windows ----------------------------------------------------------------

/// What a window asks about: the event and relation, and the trigger's facts.
#[allow(dead_code)]
struct Window<'t> {
    event: &'t str,
    relation: &'t str,
    trigger: Option<&'t DecisionTrigger>,
}

/// `reaction_<when|after>_<EVENT>` and `play_reaction_<when|after>_<EVENT>` split into relation and event.
fn split_window(subtype: &str) -> Option<(bool, &str, &str)> {
    let (card, rest) = match subtype.strip_prefix("play_reaction_") {
        Some(rest) => (true, rest),
        None => (false, subtype.strip_prefix("reaction_")?),
    };
    let (relation, event) = rest.split_once('_')?;
    matches!(relation, "when" | "after").then_some((card, relation, event))
}

/// The two questions of a card play: the window's `reaction:<faction>:...` slot (play a card now?) and, once it is taken, the card
/// choice (`play_reaction_...`, one option per playable card). The slot is taken when a held card of the window is worth playing, else
/// declined (when the slot is the only thing on offer); the card choice takes the first card worth playing, else declines.
///
/// The agenda reveal window stays with the rider layer ([`crate::agenda_vote::rider_pick`]).
fn window_cards(choice: &Choice, seen: &dyn SeatView, me: &PlayerId, subtype: &str) -> Option<usize> {
    let (is_card_choice, relation, event) = split_window(subtype)?;
    if event == "AGENDA_REVEALED" {
        return None;
    }
    let trigger = choice.context.as_ref().and_then(|c| c.trigger.as_ref());
    let window = Window { event, relation, trigger };
    if is_card_choice {
        return choice
            .options
            .iter()
            .position(|o| o.kind == ti4_engine::reactions::ACTION_CARD_KIND && play_it(&o.id, &window, seen, me))
            .or_else(|| decline(choice));
    }
    let slot = choice.options.iter().position(|o| o.id.starts_with("reaction:"))?;
    // A window can offer its slot again after the card choice was declined: take it once per event, or a deterministic bot loops.
    if let Some(t) = trigger
        && slot_taken(me, t, seen.observed().round())
    {
        let others = choice.options.iter().enumerate().any(|(i, o)| i != slot && !o.is_decline());
        return if others { None } else { decline(choice) };
    }
    let worth = seen
        .held_action_cards()
        .iter()
        .any(|card| events_of(base_of(card.as_str())).contains(&event) && play_it(card.as_str(), &window, seen, me));
    if worth {
        if let Some(t) = trigger {
            remember_slot(me, t, seen.observed().round());
        }
        return Some(slot);
    }
    // Only the slot and the decline: decline. With other abilities on offer the other rules answer.
    let others = choice.options.iter().enumerate().any(|(i, o)| i != slot && !o.is_decline());
    if others { None } else { decline(choice) }
}

thread_local! {
    /// The last few `(seat, event id, round, event type)` whose card slot was taken (see [`window_cards`]).
    static TAKEN: std::cell::RefCell<Vec<(String, u64, u32, String)>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// The thread's taken-slot memory (see [`crate::backward::Memory`]).
pub(crate) fn taken_memory() -> Vec<(String, u64, u32, String)> {
    TAKEN.with(|v| v.borrow().clone())
}

/// Replace the thread's taken-slot memory.
pub(crate) fn set_taken_memory(m: Vec<(String, u64, u32, String)>) {
    TAKEN.with(|v| *v.borrow_mut() = m);
}

fn slot_taken(me: &PlayerId, t: &DecisionTrigger, round: u32) -> bool {
    TAKEN.with(|v| v.borrow().iter().any(|(m, id, r, e)| m == me.as_str() && *id == t.event_id && *r == round && *e == t.event_type))
}

fn remember_slot(me: &PlayerId, t: &DecisionTrigger, round: u32) {
    TAKEN.with(|v| {
        let mut v = v.borrow_mut();
        if v.len() >= 16 {
            v.remove(0);
        }
        v.push((me.to_string(), t.event_id, round, t.event_type.clone()));
    });
}

/// The events whose window a card (by base alias) is played in, for the cards [`play_it`] has an opinion on.
fn events_of(base: &str) -> &'static [&'static str] {
    match base {
        "mb" | "emergency" | "s_retreat" => &["COMBAT_ROUND_STARTED"],
        "f_prototype" => &["SPACE_COMBAT_STARTED"],
        "intercept" => &["RETREAT_DECLARED"],
        "rout" => &["RETREAT_STEP_STARTED"],
        "sh" | "mjets" => &["HITS_TO_ASSIGN", "SPACE_CANNON_HITS"],
        "reflective" | "dh" => &["SUSTAIN_DAMAGE_USED"],
        "courageous" => &["SHIP_DESTROYED"],
        "fire_team" => &["GROUND_ROLLS_MADE"],
        "scramble" => &["UNIT_ABILITY_ROLLED"],
        "waylay" => &["ANTI_FIGHTER_BARRAGE_STARTED"],
        "bunker" | "blitz" | "disable" => &["INVASION_BEGAN"],
        "salvage" => &["SPACE_COMBAT_WON"],
        "reveal_prototype" => &["COMBAT_STARTED", "SPACE_COMBAT_STARTED", "COMBAT_ROUND_STARTED"],
        "upgrade" | "rally" | "counterstroke" | "fsb" | "harness" => &["SYSTEM_ACTIVATED"],
        "experimental" => &["SHIP_MOVED"],
        "parley" => &["UNITS_COMMITTED"],
        "reparations" | "infiltrate" => &["PLANET_CONTROL_GAINED"],
        "reverse_engineer" => &["ACTION_CARD_DISCARDED"],
        "crashlanding" => &["SHIP_DESTROYED"],
        "master_plan" => &["ACTION_COMPLETED"],
        "sabo" => &["ACTION_CARD_PLAYED"],
        "coup" => &["STRATEGIC_ACTION_BEGAN"],
        "distinguished" => &["VOTES_CAST"],
        "deadly_plot" => &["AGENDA_RESOLVED"],
        "summit" => &["STRATEGY_PHASE_BEGAN"],
        _ => &[],
    }
}

/// The agenda of the window: the trigger's, else the one in play.
fn agenda_of(window: &Window<'_>, seen: &dyn View) -> Option<String> {
    window.trigger.and_then(|t| t.agenda.clone()).or_else(|| seen.agenda_in_play().map(str::to_owned))
}

/// Whether the bot is a side of the space battle or the invasion in progress.
fn in_combat(seen: &dyn View, me: &PlayerId) -> bool {
    seen.space_battle().is_some_and(|(_, a, b)| &a == me || &b == me)
        || seen.invasion().is_some_and(|i| &i.invader == me || i.defender.as_ref() == Some(me))
}

/// The strength matchup of the bot in the space battle in progress (`None` outside one).
fn space_matchup(seen: &dyn View, me: &PlayerId) -> Option<(SystemId, f64)> {
    let (system, _, _) = seen.space_battle()?;
    let board = seen.system(&system);
    let own = fleet(seen, me, board.units.iter().filter(|u| &u.owner == me && is_ship(seen, u)));
    let enemy = hostile_space(seen, me, &system);
    let value = matchup(&own, &enemy);
    Some((system, value))
}

/// The base name of a card alias: the printed copies carry a number (`mb1` to `mb4`, `sh1`, `sabo1`).
fn base_of(alias: &str) -> &str {
    alias.trim_end_matches(|c: char| c.is_ascii_digit())
}

/// Cards another seat plays that the seat cancels with Sabotage: they take or destroy something (or score) and the seat cannot tell
/// whether it is the target, so every card that hurts a victim goes; harmless or helpful-to-all cards (a fighter placed, tokens) stay.
const CANCEL: &[&str] = &[
    "lucky", "meltdown", "plague", "unstable", "uprising", "cripple", "spy", "seize", "insub", "tactical", "jamming", "reparations", "assassin",
    "imp_rider", "lead_rider", "politic_rider", "tech_rider", "trade_rider", "const_rider", "war_rider", "diplo_rider", "sanction",
    "coup", "extremeduress", "lieinwait", "dp", "veto", "deadly_plot",
];

// -- 4b. the declared target of a played card (rules version 37, knob sabotage_sees_targets, docs/MCTS_SABOTAGE2.md) --------------

/// Cards whose declared seat, planet or units LOSE something (the victim is the declared seat, the planet's controller or the units' owner).
const HARMS: &[&str] = &[
    "insub", "spy", "assassin", "dp", "confusing", "abs", "jamming", "seize", "extremeduress", "disgrace", "uprising", "cripple", "meltdown",
    "plague", "unstable", "reparations", "tactical", "lucky",
];
/// Of [`HARMS`], the cheap ones: a cancel is kept for something better unless the declared planet is worth a lot.
const CHEAP_HARMS: &[&str] = &["insub", "cripple", "uprising", "reparations", "disgrace"];
/// Cards whose declarations name the player's own gain (a planet, ships, a system to move into or build in).
const BOONS: &[&str] = &[
    "mining_initiative", "f_deployment", "upgrade", "ghost_ship", "war_effort", "rescue", "refit", "arch_expedition", "probe", "experimental",
    "silence_space", "unexpected", "fsb", "piratecontract", "piratefleet", "mercenarycontract", "crashlanding", "ghost_squad", "decoy",
    "exchangeprogram", "s_retreat", "frontline",
];
/// A planet worth at least this much makes a cheap harm (or a boon) important.
const IMPORTANT_PLANET: f64 = 4.0;
/// A rival this close to the win (or leading the table) is worth a cancel of a big boon.
const NEAR_WIN: i32 = 7;

fn controller(seen: &dyn View, planet: &ti4_model::id::PlanetId) -> Option<PlayerId> {
    seen.board().values().find_map(|system| system.planet_control.get(planet).cloned())
}

fn points(seen: &dyn View, p: &PlayerId) -> i32 {
    seen.seat(p).map_or(0, |s| s.victory_points)
}

/// Whether to cancel the card the trigger (an `ACTION_CARD_PLAYED` window) announces, by what its declarations name (rules version 37):
/// never an own card; a harm whose victim is the seat is cancelled unless it is cheap (a cheap one only on a planet worth
/// [`IMPORTANT_PLANET`]); a harm on a rival is let through; a big boon (a planet worth [`IMPORTANT_PLANET`], two or more units) is cancelled
/// for a rival that leads the table or is within [`NEAR_WIN`]; a small boon is let through. `None`: nothing declared (version 36, a card
/// without a board target) or a card outside both lists: the name list decides.
fn cancel_declared(t: &DecisionTrigger, seen: &dyn View, me: &PlayerId) -> Option<bool> {
    if t.event_type != "ACTION_CARD_PLAYED" {
        return None;
    }
    let actor = t.actor.as_ref()?;
    if actor == me {
        return Some(false);
    }
    if t.subject.is_none() && t.planet.is_none() && t.system.is_none() && t.units.is_empty() {
        return None;
    }
    let base = base_of(t.card.as_deref()?);
    let planet_worth = t.planet.as_ref().map_or(0.0, |p| planet_worth(seen, p.as_str()));
    if HARMS.contains(&base) {
        let victim_is_me = t.subject.as_ref() == Some(me)
            || t.planet.as_ref().and_then(|p| controller(seen, p)).as_ref() == Some(me)
            || t.units.iter().any(|u| &u.owner == me);
        if !victim_is_me {
            return Some(false);
        }
        if CHEAP_HARMS.contains(&base) {
            return Some(planet_worth >= IMPORTANT_PLANET);
        }
        if base == "lucky" {
            // A destroyer or a fighter is not worth the Sabotage; a cruiser and up is.
            let value = t.units.iter().filter(|u| &u.owner == me).map(|u| ti4_engine::valuation::unit_value(seen.content(), seen.sources(), &u.unit_type)).fold(0.0, f64::max);
            return Some(value >= 2.0);
        }
        return Some(true);
    }
    if BOONS.contains(&base) {
        let units: u32 = t.units.iter().filter(|u| &u.owner == actor).map(|u| u.count).sum();
        let big = planet_worth >= IMPORTANT_PLANET || units >= 2;
        let theirs = points(seen, actor);
        let leads = seen.players().into_iter().filter(|p| *p != actor).all(|p| points(seen, p) < theirs);
        return Some(big && (theirs >= NEAR_WIN || (leads && theirs >= points(seen, me) + 2)));
    }
    None
}

/// The windows of a played card with declarations (knob `sabotage_sees_targets`): Instinct Training's own question, and the window that offers
/// the seat's cancels (the Sabotage slot, Instinct Training, the Watcher). With a cancel decided: the slot (a Sabotage), else Instinct
/// Training, else the Watcher; with none: the decline, when every other option is a cancel. `None`: the other rules answer.
fn cancel_window(choice: &Choice, seen: &dyn View, me: &PlayerId, subtype: &str) -> Option<usize> {
    let trigger = choice.context.as_ref().and_then(|c| c.trigger.as_ref())?;
    let cancel = cancel_declared(trigger, seen, me)?;
    if subtype == "instinct_training_cancel" {
        return if cancel { by_id(choice, "use") } else { decline(choice) };
    }
    if subtype != "reaction_when_ACTION_CARD_PLAYED" {
        return None;
    }
    let is_slot = |o: &ChoiceOption| o.id.starts_with("reaction:");
    let is_it = |o: &ChoiceOption| o.id.contains(":it:ACTION_CARD_PLAYED");
    let is_watcher = |o: &ChoiceOption| o.id.contains("empyrean_mech:ACTION_CARD_PLAYED");
    if choice.options.iter().any(|o| !o.is_decline() && !is_slot(o) && !is_it(o) && !is_watcher(o)) {
        return None;
    }
    if !cancel {
        return decline(choice);
    }
    // The slot is offered only with a playable card: at this event that is a Sabotage (the card question that follows takes it). Taken once
    // per event (a re-offer after a declined card question would loop).
    let slot = choice.options.iter().position(is_slot).filter(|_| !slot_taken(me, trigger, seen.round()));
    if slot.is_some() {
        remember_slot(me, trigger, seen.round());
    }
    slot.or_else(|| choice.options.iter().position(is_it)).or_else(|| choice.options.iter().position(is_watcher)).or_else(|| decline(choice))
}

/// Whether playing `alias` in `window` is worth the card. Unknown cards: `false`.
#[expect(clippy::too_many_lines, reason = "one arm per card class: the table is the point")]
fn play_it(alias: &str, window: &Window<'_>, seen: &dyn SeatView, me: &PlayerId) -> bool {
    let base = base_of(alias);
    let view = seen.observed();
    let actor = window.trigger.and_then(|t| t.actor.as_ref());
    let mine = actor.is_some_and(|a| a == me);
    let own_seat = view.seat(me);
    match base {
        // -- combat: effects that apply to the seat's own units in the fight (the window's guard makes it a combatant) --
        "mb" => in_combat(view, me),
        "f_prototype" => {
            let Some((system, _, _)) = view.space_battle() else { return false };
            view.system(&system).units.iter().filter(|u| &u.owner == me && u.type_id.as_str().starts_with("fighter")).count() >= 2
        }
        "emergency" => view
            .space_battle()
            .map(|(system, _, _)| system)
            .or_else(|| window.trigger.and_then(|t| t.system.clone()))
            .is_some_and(|system| view.system(&system).units.iter().any(|u| &u.owner == me && u.sustained_damage)),
        // Retreat out of a fight that is being lost; keep the card otherwise.
        "s_retreat" => space_matchup(view, me).is_some_and(|(_, m)| m < RETREAT_MARGIN),
        // Stop a retreat of a fight that is being won; force a retreat on the defender's side when not winning clearly.
        "intercept" => space_matchup(view, me).is_some_and(|(_, m)| m >= 0.0),
        "rout" => space_matchup(view, me).is_some_and(|(_, m)| m < WIN_MARGIN),
        // Cancelled hits, a free pair of hits, a destroyed ship, a rerolled ground round: always positive in their window.
        "sh" | "mjets" | "reflective" | "dh" | "courageous" | "fire_team" => true,
        "scramble" => !mine && window.trigger.and_then(|t| t.hits).unwrap_or(0) >= 2,
        "waylay" => mine,
        "bunker" => view.invasion().is_some_and(|i| i.defender.as_ref() == Some(me)),
        "blitz" | "disable" => view.invasion().is_some_and(|i| &i.invader == me),
        "salvage" => {
            let rival = window.trigger.and_then(|t| t.subject.clone()).filter(|s| s != me);
            rival.is_some_and(|r| view.seat(&r).is_some_and(|s| s.commodities >= 2))
        }
        // Four resources for a unit upgrade: only with plenty to spend.
        "reveal_prototype" => view.available_spend(me, ti4_engine::production::Spend::Resources) >= 6,
        // -- the active player's tactical action --
        "upgrade" | "rally" | "counterstroke" | "fsb" => true,
        "harness" => own_seat.is_some_and(|s| s.commodities == 0),
        "experimental" => !mine,
        "parley" | "reparations" | "reverse_engineer" | "infiltrate" | "crashlanding" => true,
        "master_plan" => mine && own_seat.is_some_and(|s| s.tactic_tokens >= 1),
        // -- sabotage and the coup --
        "sabo" => {
            !mine
                && window.trigger.and_then(|t| cancel_declared(t, view, me)).unwrap_or_else(|| {
                    window.trigger.and_then(|t| t.card.as_deref()).is_some_and(|card| CANCEL.contains(&base_of(card)))
                })
        }
        "coup" => {
            !mine && window.trigger.and_then(|t| t.card.as_deref()).is_some_and(|card| card.ends_with("imperial"))
        }
        // -- agenda --
        "distinguished" => {
            mine && agenda_of(window, view).and_then(|a| crate::agenda_vote::forecast_value(view, me, &a)).is_some_and(|v| v.abs() >= 5.0)
        }
        "deadly_plot" => agenda_of(window, view).and_then(|a| crate::agenda_vote::forecast_value(view, me, &a)).is_some_and(|v| v <= -5.0),
        // -- the strategy phase --
        "summit" => true,
        // Everything else: a card whose worth depends on a target or a plan the bot does not read here (route cards, Bribery, Decoy
        // Operation, Ancient Burial Sites, Public Disgrace, Confounding Legal Text, Political Stability, Manipulate Investments,
        // War Machine, riders, Thunder's Edge cards): kept.
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ti4_engine::choice::ChoiceOption;

    fn labelled(id: &str, label: &str, kind: &str) -> ChoiceOption {
        ChoiceOption::labelled(id, kind, label)
    }

    /// Regression: a window re-offers its card slot after the card choice was declined; a deterministic bot that takes the slot every time
    /// loops forever (60-game paired run, table 6). The slot is taken once per event.
    #[test]
    fn a_card_slot_is_taken_once_per_event() {
        let trigger: DecisionTrigger = serde_json::from_value(serde_json::json!({
            "kind": "SystemActivated", "event_type": "SYSTEM_ACTIVATED", "event_id": 41, "relation": "after"
        }))
        .expect("a trigger");
        let me = PlayerId::new("a");
        assert!(!slot_taken(&me, &trigger, 3));
        remember_slot(&me, &trigger, 3);
        assert!(slot_taken(&me, &trigger, 3), "the second offer of the same event is declined");
        assert!(!slot_taken(&PlayerId::new("b"), &trigger, 3));
        assert!(!slot_taken(&me, &trigger, 4), "another round is another event");
    }

    #[test]
    fn card_aliases_lose_their_copy_number() {
        assert_eq!(base_of("mb1"), "mb");
        assert_eq!(base_of("sabo1"), "sabo");
        assert_eq!(base_of("fsb"), "fsb");
        assert_eq!(base_of("war_machine1"), "war_machine");
    }

    #[test]
    fn window_subtypes_split() {
        assert_eq!(split_window("reaction_after_SYSTEM_ACTIVATED"), Some((false, "after", "SYSTEM_ACTIVATED")));
        assert_eq!(split_window("play_reaction_when_ACTION_CARD_PLAYED"), Some((true, "when", "ACTION_CARD_PLAYED")));
        assert_eq!(split_window("end_turn"), None);
    }

    #[test]
    fn thalnos_declines_a_hit_and_a_costly_unit_and_rerolls_a_cheap_miss() {
        let content = ti4_content::ContentStore::embedded();
        let state = ti4_engine::fixtures::loadable_game(&["a", "b"]);
        let obs = ti4_engine::choice::Observed::new(&state, content, ti4_model::POK, None);
        let die = |unit: &str, face: i64, on: i64| {
            Choice::new(
                PlayerId::new("a"),
                "reroll die 1".to_owned(),
                vec![
                    labelled("reroll|0:0", "reroll", "reroll_die").with("unit", unit.to_owned()).with("face", face).with("hits_on", on),
                    ChoiceOption::decline(),
                ],
            )
        };
        assert_eq!(thalnos(&die("fighter", 9, 9), &obs), Some(1), "a hit stays");
        assert_eq!(thalnos(&die("fighter", 3, 9), &obs), Some(0), "a fighter's miss is rerolled");
        assert_eq!(thalnos(&die("flagship", 3, 5), &obs), Some(1), "a flagship is not risked");
    }

    #[test]
    fn over_capacity_the_cheapest_unit_goes_and_the_other_rerolls_follow_their_rules() {
        let content = ti4_content::ContentStore::embedded();
        let state = ti4_engine::fixtures::loadable_game(&["a", "b"]);
        let obs = ti4_engine::choice::Observed::new(&state, content, ti4_model::POK, None);
        let me = PlayerId::new("a");
        let remove = Choice::new(
            me.clone(),
            "remove a unit: over capacity in 01".to_owned(),
            vec![labelled("remove|0", "remove mech", "remove"), labelled("remove|1", "remove infantry", "remove"), labelled("remove|2", "remove fighter", "remove")],
        );
        assert_eq!(capacity_removal(&remove, &obs, &me), Some(2), "a fighter before an infantry before a mech");
        let war = Choice::new(me.clone(), "War Funding".to_owned(), vec![labelled("use", "use", "promissory_note"), ChoiceOption::decline()]);
        assert_eq!(reroll(&war, &obs, "war_funding"), Some(0));
        let die = |face: i64| {
            Choice::new(
                me.clone(),
                "reroll die 1".to_owned(),
                vec![labelled("reroll|0:0", "reroll", "reroll_die").with("face", face).with("hits_on", 6_i64), ChoiceOption::decline()],
            )
        };
        assert_eq!(reroll(&die(2), &obs, "fire_team_reroll"), Some(0), "a miss is rerolled");
        assert_eq!(reroll(&die(8), &obs, "fire_team_reroll"), Some(1), "a hit stays");
        assert_eq!(reroll(&die(2), &obs, "munitions_reroll_die"), None, "not this rule's");
    }

    #[test]
    fn the_legendary_offer_is_answered_in_order_and_the_council_is_declined() {
        let content = ti4_content::ContentStore::embedded();
        let state = ti4_engine::fixtures::loadable_game(&["a", "b"]);
        let obs = ti4_engine::choice::Observed::new(&state, content, ti4_model::POK, None);
        let me = PlayerId::new("a");
        let offer = |ids: &[&str]| {
            let mut options: Vec<ChoiceOption> = ids.iter().map(|id| labelled(id, id, "legendary")).collect();
            options.push(ChoiceOption::decline());
            Choice::new(me.clone(), "use a legendary planet ability".to_owned(), options)
        };
        let c = offer(&["thundersedge", "emelpar", "primor"]);
        assert_eq!(legendary(&c, &obs, &me, "legendary_end_of_turn"), Some(2), "Primor before the Acropolis and Jupiter Brain");
        let c = offer(&["mrte"]);
        assert_eq!(legendary(&c, &obs, &me, "legendary_end_of_turn"), Some(1), "the Galactic Council is declined");
        let c = offer(&["mrte", "hopesend"]);
        assert_eq!(legendary(&c, &obs, &me, "legendary_end_of_turn"), Some(1));
    }

    fn played(card: &str, actor: &str, subject: Option<&str>) -> DecisionTrigger {
        let mut t: DecisionTrigger = serde_json::from_value(serde_json::json!({
            "kind": "ActionCardPlayed", "event_type": "ACTION_CARD_PLAYED", "event_id": 9, "relation": "when", "actor": actor, "card": card
        }))
        .expect("a trigger");
        t.subject = subject.map(PlayerId::new);
        t
    }

    /// docs/MCTS_SABOTAGE2.md: the declared target decides; never an own card; nothing declared leaves the name list.
    #[test]
    fn the_declared_target_decides_the_cancel() {
        let content = ti4_content::ContentStore::embedded();
        let state = ti4_engine::fixtures::loadable_game(&["a", "b", "c"]);
        let obs = ti4_engine::choice::Observed::new(&state, content, ti4_model::POK, None);
        let me = PlayerId::new("a");
        let on = crate::tuning::Tuning { sabotage_sees_targets: true, ..crate::tuning::for_version(9) };
        crate::tuning::with(on, || {
            assert_eq!(cancel_declared(&played("spy", "b", Some("a")), &obs, &me), Some(true), "a harm to the seat");
            assert_eq!(cancel_declared(&played("spy", "b", Some("c")), &obs, &me), Some(false), "a harm to a rival");
            assert_eq!(cancel_declared(&played("insub", "b", Some("a")), &obs, &me), Some(false), "a cheap harm is kept for better");
            assert_eq!(cancel_declared(&played("spy", "a", Some("b")), &obs, &me), Some(false), "never the own card");
            assert_eq!(cancel_declared(&played("spy", "b", None), &obs, &me), None, "nothing declared (rules 36): the name list");
        });
        let off = crate::tuning::for_version(8);
        crate::tuning::with(off, || assert!(!crate::tuning::sabotage_sees_targets(), "off in v8"));
        assert!(crate::tuning::for_version(9).sabotage_sees_targets);
    }

    #[test]
    fn instinct_training_follows_the_declared_target() {
        let content = ti4_content::ContentStore::embedded();
        let state = ti4_engine::fixtures::loadable_game(&["a", "b", "c"]);
        let obs = ti4_engine::choice::Observed::new(&state, content, ti4_model::POK, None);
        let me = PlayerId::new("a");
        let ask = |t: DecisionTrigger| {
            let mut c = Choice::new(me.clone(), "Instinct Training".to_owned(), vec![labelled("use", "cancel it", "technology"), ChoiceOption::decline()]);
            c.context = Some(ti4_engine::decision_context::DecisionContext::new(me.clone(), ti4_engine::decision_context::DecisionSource::Reaction("ACTION_CARD_PLAYED".to_owned()), "instinct_training_cancel", ti4_model::state::Phase::Action, 2).with_trigger(t));
            c
        };
        assert_eq!(cancel_window(&ask(played("spy", "b", Some("a"))), &obs, &me, "instinct_training_cancel"), Some(0));
        assert_eq!(cancel_window(&ask(played("spy", "b", Some("c"))), &obs, &me, "instinct_training_cancel"), Some(1));
        assert_eq!(cancel_window(&ask(played("spy", "b", None)), &obs, &me, "instinct_training_cancel"), None);
    }
}
