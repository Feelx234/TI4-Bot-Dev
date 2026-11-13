//! Waste: command tokens (and strategy actions) spent for nothing (`docs/MCTS_WASTE.md`, lane core-mcts-waste-1).
//!
//! Three parts, all default off:
//!
//! * **Detectors** (pure, from the position): [`live_reasons`] says why activating a system can do something for the actor (move in,
//!   produce with money to pay, shoot at an enemy ship, act with the units already there); [`follow_dead`] says a strategy card's
//!   secondary cannot yield anything (Construction without a legal structure, Warfare's home production without resources, Diplomacy
//!   with only worthless exhausted planets). The engine's own eligibility (`strategy::can_do_something`) already removes the other
//!   provable cases (Technology unaffordable, Diplomacy without an exhausted planet, Trade at the commodity limit, Warfare without
//!   production capacity at home, Imperial with every secret scored).
//! * **Pruning** ([`candidates`], seat key `waste=prune|both`): the tree's candidates of the OWN seat's `Activate` and `Secondary`
//!   questions without the provably dead options (at least one option always stays; nothing is pruned at another seat's node, so the
//!   opponents keep their real policy).
//! * **Penalty** ([`NodeWaste`], `waste=pen|both`, `wpen=`): an own activation (or a token-paid follow) after which the board, the
//!   control, the seat's points, goods, commodities, cards and technologies are exactly as before (and no combat die was rolled) marks
//!   the node where the action ends; every value backed up through that node loses `wpen` of the actor's win share (handed to the
//!   others equally, so a value vector still sums to one).
//! * **Meter** ([`MeterAgent`], `mcts_tables --waste-trace`): a read-only trace of every token spend of every seat in a real game and
//!   what it yielded (one JSON event each).

use std::cell::RefCell;
use std::collections::BTreeMap;

use serde_json::{Value, json};
use ti4_engine_core::choice::{Ask, Choice, Opt, strategy, tactical, turn};
use ti4_engine_core::generated::{ActionCard, Planet, StrategyCard, StrategyCardKind, System, Technology, Unit, UnitBaseType};
use ti4_engine_core::query::economy::Spend;
use ti4_engine_core::seen::Seen;
use ti4_engine_core::state::Phase;
use ti4_engine_core::Seat;
use ti4_engine_search::agent::{Applied, Decision, SeatAgent};
use ti4_engine_search::Position;
use ti4_mcts_features::filter::{self, Board, MOVE, PRODUCE, SHOOT};

use crate::value::{SEATS, Value as V};

/// A live reason beyond the hard filter's three: the units already in the system can act there (land, bombard, fight, explore).
pub const INVADE: u8 = 8;
/// A live reason: an action card of my hand that the activation itself enables ("After you activate a system ..."): Harness Energy (an
/// anomaly: replenish commodities), Upgrade (a system with my cruiser), Rally (a system with another player's ships: 2 fleet tokens).
pub const CARD: u8 = 16;

/// The seat keys `waste=prune|pen|both` and `wpen=`.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct WasteCfg {
    pub prune: bool,
    /// The penalty in win-share units (0: off).
    pub pen: f32,
    /// Leaf shaping (seat key `tokv=C`, 0: off): the own seat's leaf value gains `C` per tactical + strategy token it holds there
    /// (taken from the other seats equally): the tree compares the states' token stocks instead of per-scenario detectors.
    pub tokv: f32,
    /// `wmove=1`: at the own seat's movement step, "done moving" is dropped while nothing of mine stands in the active system and the
    /// system has no live reason but movement ([`done_moving_dead`]): ending the movement then wastes the activation.
    pub wmove: bool,
    /// `wdip=1`: the own seat's paid Diplomacy follow is dropped when the readied planets could not be spent this round
    /// ([`diplomacy_no_outlet`]).
    pub wdip: bool,
}

impl WasteCfg {
    /// Parse `waste=MODE` (the penalty defaults to 0.02 when the mode asks for one and `wpen=` is not given).
    ///
    /// # Errors
    /// An unknown mode.
    pub fn set_mode(&mut self, v: &str) -> Result<(), String> {
        let (prune, pen) = match v {
            "off" => (false, false),
            "prune" => (true, false),
            "pen" => (false, true),
            "both" => (true, true),
            _ => return Err(format!("waste={v}: want off, prune, pen or both")),
        };
        self.prune = prune;
        if pen && self.pen <= 0.0 {
            self.pen = DEFAULT_PEN;
        }
        if !pen {
            self.pen = 0.0;
        }
        Ok(())
    }
}

/// The default penalty (win-share points; a token is worth about 0.011-0.013, docs/MCTS_TOKEN_BOOST.md).
pub const DEFAULT_PEN: f32 = 0.02;

// ---------------------------------------------------------------------------------------------------------------------------------
// Detectors
// ---------------------------------------------------------------------------------------------------------------------------------

/// What the activation detector reads once per question.
pub struct ActCx {
    pub board: Board,
    /// Resources the seat can spend now (planets, trade goods, faction terms).
    pub resources: i64,
    /// Sarween Tools: a cost-1 purchase is free, so a dock can produce with no money.
    pub sarween: bool,
    /// Dark Energy Tap: ships already in a system with a frontier token explore it after the tactical action.
    pub dark_tap: bool,
    /// Held action cards the activation triggers: Harness Energy, Upgrade, Rally.
    pub harness: bool,
    pub upgrade: bool,
    pub rally: bool,
}

impl ActCx {
    #[must_use]
    pub fn of(seen: &Seen<'_>, me: Seat) -> Self {
        let techs = seen.seat(me).map(|v| v.technologies);
        Self {
            board: Board::of(seen, me),
            resources: seen.available_spend(me, Spend::Resources),
            sarween: techs.is_some_and(|t| t.contains(Technology::SarweenTools)),
            dark_tap: techs.is_some_and(|t| t.contains(Technology::DarkEnergyTap)),
            harness: held(seen, me, ActionCard::HarnessEnergy),
            upgrade: held(seen, me, ActionCard::Upgrade),
            rally: held(seen, me, ActionCard::Rally),
        }
    }
}

/// `me` holds `card` (only when the view is `me`'s: another seat's hand is hidden and counts as not held).
fn held(seen: &Seen<'_>, me: Seat, card: ActionCard) -> bool {
    seen.me() == me && seen.my_action_cards().contains(&card)
}

/// A ship of `me` within three steps of `system` (board adjacency and printed wormholes).
fn near_ships(seen: &Seen<'_>, me: Seat, system: System, cx: &ActCx) -> bool {
    // The board's adjacency plus the printed wormholes (two systems with the same wormhole are adjacent).
    let adj = |x: System| {
        let mut a = cx.board.adjacent_to(x);
        for t in &cx.board.systems {
            if *t != x && x.data().wormholes.iter().any(|w| t.data().wormholes.contains(w)) {
                a.insert(t.index());
            }
        }
        a
    };
    let mut near = adj(system);
    for _ in 0..2 {
        let ring = near;
        for s in &cx.board.systems {
            if ring.contains(s.index()) {
                near.union_with(&adj(*s));
            }
        }
    }
    cx.board.systems.iter().any(|s| near.contains(s.index()) && ships_of(seen, me, Some(*s)))
}

fn ships_of(seen: &Seen<'_>, me: Seat, system: Option<System>) -> bool {
    system.is_some_and(|s| seen.system(s).units().iter().any(|u| u.owner() == me && u.kind().data().ship))
}

/// What stands in a system, for one seat.
#[derive(Debug, Clone, Copy, Default)]
pub struct Present {
    pub mine: u32,
    pub my_ships: u32,
    /// My ground forces in the space area.
    pub my_ground_space: u32,
    pub enemy: u32,
    pub enemy_ships: u32,
    /// Planets of the system I do not control.
    pub foreign_planets: u32,
    pub planets: u32,
    pub my_cruisers: u32,
}

#[must_use]
pub fn present(seen: &Seen<'_>, me: Seat, system: System) -> Present {
    let view = seen.system(system);
    let mut p = Present::default();
    for u in view.units() {
        let d = u.kind().data();
        if u.owner() == me {
            p.mine += 1;
            p.my_ships += u32::from(d.ship);
            p.my_ground_space += u32::from(matches!(d.base_type, UnitBaseType::Infantry | UnitBaseType::Mech));
            p.my_cruisers += u32::from(d.base_type == UnitBaseType::Cruiser);
        } else {
            p.enemy += 1;
            p.enemy_ships += u32::from(d.ship);
        }
    }
    for planet in view.planets().as_slice() {
        let pv = view.planet(*planet);
        p.planets += 1;
        if pv.control != Some(me) {
            p.foreign_planets += 1;
        }
        for u in pv.units {
            if u.owner() == me {
                p.mine += 1;
            } else {
                p.enemy += 1;
            }
        }
    }
    p
}

/// Why activating `system` can do something for `me` (0: provably nothing). Bits: [`MOVE`] a unit of mine can move in; [`PRODUCE`] a
/// unit of mine with PRODUCTION stands there AND I can pay at least 1 resource (or own Sarween Tools); [`SHOOT`] my SPACE CANNON there
/// or DEEP SPACE CANNON next door AND an enemy ship to shoot at; [`INVADE`] my units already there can act without moving: an enemy unit
/// in the system (combat, bombardment, invasion), my ground forces in the space area with a planet I do not control (landing), my
/// ships with Dark Energy Tap (frontier exploration); [`CARD`] an action card of my hand the activation enables.
#[must_use]
pub fn live_reasons(seen: &Seen<'_>, me: Seat, system: System, cx: &ActCx) -> u8 {
    let old = cx.board.reasons(seen, me, system);
    let p = present(seen, me, system);
    let mut why = old & MOVE;
    let a = system.data().anomalies;
    let anomaly = a.asteroid_field || a.gravity_rift || a.nebula || a.supernova || a.scar;
    // The reach (`Seen::movable_into`, the hard filter's MOVE) misses moves into a nebula the movement step allows (found by the test
    // `a_dead_activation_changes_nothing...`: a carrier moved in that the reach did not list): an anomaly with a ship of mine within three steps stays live.
    if anomaly && near_ships(seen, me, system, cx) {
        why |= MOVE;
    }
    if old & PRODUCE != 0 && (cx.resources >= 1 || cx.sarween) {
        why |= PRODUCE;
    }
    if old & SHOOT != 0 && p.enemy_ships > 0 {
        why |= SHOOT;
    }
    if p.mine > 0 && (p.enemy > 0 || (p.my_ground_space > 0 && p.foreign_planets > 0) || (cx.dark_tap && p.my_ships > 0)) {
        why |= INVADE;
    }
    if (cx.harness && anomaly) || (cx.upgrade && p.my_cruisers > 0) || (cx.rally && p.enemy_ships > 0) {
        why |= CARD;
    }
    why
}

/// At a movement step of `me`: ending the movement now leaves the activation dead. Nothing of `me` stands in the active system (so
/// nothing moved in and nothing there can land, bombard, fight or produce) and the system has no other live reason: no dock of mine
/// (PRODUCE needs a unit there), no target for my SPACE CANNON (my PDS there or a DEEP SPACE CANNON next door, and an enemy ship), no
/// action card of my hand the activation enables. Command tokens deny nothing to the other players (a token blocks only its owner's
/// later moves out of the system), so no blocking use is lost.
#[must_use]
pub fn done_moving_dead(pos: &Position, me: Seat) -> bool {
    let seen = pos.seen_for(me);
    let Some(system) = seen.active_system() else { return false };
    let p = present(&seen, me, system);
    if p.mine > 0 {
        return false;
    }
    let cx = ActCx::of(&seen, me);
    live_reasons(&seen, me, system, &cx) & (PRODUCE | SHOOT | INVADE | CARD) == 0
}

/// Diplomacy's secondary (ready 2 exhausted planets) cannot pay off for `me` this round: `me` has passed (no more actions: no
/// production, research or purchase of its own until the status phase readies every planet anyway), and no other seat still holds an
/// unplayed card whose secondary spends money: Leadership (influence, no token), or Technology / Warfare (resources, a strategy token:
/// only when `me` keeps one after paying for this follow). Public information only; an action card that spends money is ignored.
#[must_use]
pub fn diplomacy_no_outlet(pos: &Position, me: Seat) -> bool {
    let seen = pos.seen_for(me);
    let Some(mine) = seen.seat(me) else { return false };
    if !mine.passed {
        return false;
    }
    let tokens_after = mine.strategic_tokens - 1;
    !seen.players().iter().filter(|s| **s != me).any(|s| {
        seen.seat(*s).is_some_and(|v| {
            v.strategy_cards.iter().any(|c| {
                !v.exhausted_strategy_cards.contains(*c)
                    && match c.data().kind {
                        StrategyCardKind::Leadership => true,
                        StrategyCardKind::Technology | StrategyCardKind::Warfare => tokens_after >= 1,
                        _ => false,
                    }
            })
        })
    })
}

/// Some system `me` could activate (no command token of `me` in it) has a live reason ([`live_reasons`]): a tactical action can do
/// something. `false` means every activation would be dead (taking the tactical action only stalls, at the price of a token).
#[must_use]
pub fn any_live_activation(pos: &Position, me: Seat) -> bool {
    let seen = pos.seen_for(me);
    let cx = ActCx::of(&seen, me);
    let tokens = seen.systems_with_token(me);
    seen.map_systems().into_iter().any(|s| !tokens.contains(s.index()) && live_reasons(&seen, me, s, &cx) != 0)
}

/// The secondary of `card` cannot give `me` anything (a reason), beyond the engine's eligibility; `None`: it may.
#[must_use]
pub fn follow_dead(pos: &Position, me: Seat, card: StrategyCard) -> Option<&'static str> {
    let core = pos.core();
    let kernel = pos.table().kernel;
    let seen = pos.seen_for(me);
    match card.data().kind {
        StrategyCardKind::Construction => {
            let scope = ti4_engine_core::query::reach::scope_of(kernel);
            let blanked = ti4_engine_core::query::reach::blanked(core);
            let pds = ti4_engine_core::query::fleet::remaining_all(core, scope, me, Unit::PDSI) >= 1;
            let dock = ti4_engine_core::query::fleet::remaining_all(core, scope, me, Unit::SpaceDockI) >= 1;
            let any = seen.controlled_planets(me).as_slice().iter().any(|(_, planet)| {
                !ti4_engine_core::query::objectives::is_space_station(*planet)
                    && ((pds && ti4_engine_core::query::laws::structure_allowed(core, blanked, me, *planet, UnitBaseType::Pds))
                        || (dock && ti4_engine_core::query::laws::structure_allowed(core, blanked, me, *planet, UnitBaseType::Spacedock)))
            });
            (!any).then_some("construction_no_spot")
        }
        StrategyCardKind::Warfare => {
            let sarween = seen.seat(me).is_some_and(|v| v.technologies.contains(Technology::SarweenTools));
            (seen.available_spend(me, Spend::Resources) < 1 && !sarween).then_some("warfare_no_money")
        }
        StrategyCardKind::Diplomacy => {
            let worth = |planet: Planet| seen.planet_value(planet, Spend::Resources) + seen.planet_value(planet, Spend::Influence);
            let exhausted: Vec<Planet> = seen.controlled_planets(me).as_slice().iter().map(|(_, p)| *p).filter(|p| !seen.planet_is_ready(*p)).collect();
            (!exhausted.is_empty() && exhausted.iter().all(|p| worth(*p) <= 0)).then_some("diplomacy_worthless")
        }
        _ => None,
    }
}

/// The card of a follow question that costs a strategy token.
#[must_use]
pub const fn token_follow(ask: &Ask) -> Option<StrategyCard> {
    match ask {
        Ask::Strategy(strategy::Ask::Follow { card, costs_token: true, .. }) => Some(*card),
        _ => None,
    }
}

// ---------------------------------------------------------------------------------------------------------------------------------
// Pruning
// ---------------------------------------------------------------------------------------------------------------------------------

/// Per-seat counters of the pruning and the penalty (a game's; the result line's `waste_ctr`).
#[derive(Debug, Clone, Copy, Default)]
pub struct Ctr {
    /// Own `Activate` questions looked at, options dropped, options added (live but dropped by the hard filter), questions left with
    /// one candidate.
    pub act_q: u64,
    pub act_pruned: u64,
    pub act_added: u64,
    pub act_forced: u64,
    /// Own action menus looked at, and tactical actions dropped (no system to activate has a live reason).
    pub menu_q: u64,
    pub menu_pruned: u64,
    /// Own movement questions looked at, and "done moving" dropped.
    pub move_q: u64,
    pub move_pruned: u64,
    /// Own `Secondary` questions looked at and follows dropped.
    pub fol_q: u64,
    pub fol_pruned: u64,
    /// Root questions (the real game) where something was dropped.
    pub root_pruned: u64,
    /// Nodes marked with the penalty: dead activations, dead follows.
    pub pen_act: u64,
    pub pen_fol: u64,
}

thread_local! {
    static CTR: RefCell<[Ctr; SEATS]> = const { RefCell::new([Ctr { act_q: 0, act_pruned: 0, act_added: 0, act_forced: 0, menu_q: 0, menu_pruned: 0, move_q: 0, move_pruned: 0, fol_q: 0, fol_pruned: 0, root_pruned: 0, pen_act: 0, pen_fol: 0 }; SEATS]) };
}

fn ctr(seat: u8, f: impl FnOnce(&mut Ctr)) {
    CTR.with(|c| {
        if let Some(x) = c.borrow_mut().get_mut(usize::from(seat)) {
            f(x);
        }
    });
}

/// The counters of this thread's game so far (cleared): `None` when nothing was counted.
#[must_use]
pub fn take_counters() -> Option<Value> {
    let c = CTR.with(|c| std::mem::take(&mut *c.borrow_mut()));
    if c.iter().all(|x| x.act_q == 0 && x.fol_q == 0 && x.pen_act == 0 && x.pen_fol == 0) {
        return None;
    }
    Some(json!(c
        .iter()
        .map(|x| json!({"act_q": x.act_q, "act_pruned": x.act_pruned, "act_added": x.act_added, "act_forced": x.act_forced, "menu_q": x.menu_q, "menu_pruned": x.menu_pruned, "move_q": x.move_q, "move_pruned": x.move_pruned, "fol_q": x.fol_q, "fol_pruned": x.fol_pruned, "root_pruned": x.root_pruned, "pen_act": x.pen_act, "pen_fol": x.pen_fol}))
        .collect::<Vec<_>>()))
}

/// Clear this thread's counters (the start of a game).
pub fn clear_counters() {
    CTR.with(|c| *c.borrow_mut() = [Ctr::default(); SEATS]);
}

/// The candidates of a tree decision with the waste pruning (`cfg.prune`) at the own seat `own`: an `Activate` question keeps the
/// candidates with a live reason ([`live_reasons`]; when none has one, the hard filter's candidates `base` stay); a token-paid `Secondary`
/// follow is dropped when [`follow_dead`] (the decline stays); the action menu loses its tactical action when no system has a live
/// reason ([`any_live_activation`]; only when another option stays). Every other question, and every question of another seat: `base`.
#[must_use]
pub fn candidates(pos: &Position, choice: &Choice, base: Vec<usize>, cfg: &WasteCfg, own: u8, root: bool) -> Vec<usize> {
    if !(cfg.prune || cfg.wmove || cfg.wdip) || choice.actor.0 != own {
        return base;
    }
    if cfg.wmove && matches!(choice.ask, Ask::Tactical(tactical::Ask::Move { .. })) {
        let done = |i: &usize| matches!(choice.opts.as_slice().get(*i), Some(Opt::Tactical(tactical::Opt::DoneMoving)));
        if base.iter().any(done) && base.len() > 1 {
            ctr(own, |c| c.move_q += 1);
            if done_moving_dead(pos, choice.actor) {
                ctr(own, |c| {
                    c.move_pruned += 1;
                    c.root_pruned += u64::from(root);
                });
                return base.iter().copied().filter(|i| !done(i)).collect();
            }
        }
        return base;
    }
    if cfg.wdip
        && let Some(card) = token_follow(&choice.ask)
        && card.data().kind == StrategyCardKind::Diplomacy
    {
        ctr(own, |c| c.fol_q += 1);
        if diplomacy_no_outlet(pos, choice.actor) {
            let out: Vec<usize> = base.iter().copied().filter(|i| !matches!(choice.opts.as_slice().get(*i), Some(Opt::Strategy(strategy::Opt::Follow)))).collect();
            if !out.is_empty() && out.len() < base.len() {
                ctr(own, |c| {
                    c.fol_pruned += (base.len() - out.len()) as u64;
                    c.root_pruned += u64::from(root);
                });
                return out;
            }
        }
        if !cfg.prune {
            return base;
        }
    }
    if !cfg.prune {
        return base;
    }
    if filter::is_activation(&choice.ask) {
        let Some(seen) = pos.seen() else { return base };
        let cx = ActCx::of(&seen, choice.actor);
        // Only drops: an option the hard filter dropped is not put back (its extra live reasons are rare and mostly speculative; adding
        // them grew the in-tree candidate lists by more than the pruning removed in a pilot).
        let live: Vec<usize> = base
            .iter()
            .copied()
            .filter(|i| choice.opts.as_slice().get(*i).and_then(filter::system_of).is_none_or(|s| live_reasons(&seen, choice.actor, s, &cx) != 0))
            .collect();
        let out = if live.is_empty() { base.clone() } else { live };
        let dropped = base.iter().filter(|i| !out.contains(i)).count() as u64;
        let added = out.iter().filter(|i| !base.contains(i)).count() as u64;
        ctr(own, |c| {
            c.act_q += 1;
            c.act_pruned += dropped;
            c.act_added += added;
            c.act_forced += u64::from(out.len() == 1 && base.len() > 1);
            c.root_pruned += u64::from(root && dropped > 0);
        });
        return out;
    }
    if matches!(choice.ask, Ask::Turn(turn::Ask::ActionMenu)) {
        let tactical = |i: &usize| matches!(choice.opts.as_slice().get(*i), Some(Opt::Turn(turn::Opt::Tactical)));
        if base.iter().any(tactical) && base.len() > 1 {
            ctr(own, |c| c.menu_q += 1);
            if !any_live_activation(pos, choice.actor) {
                let out: Vec<usize> = base.iter().copied().filter(|i| !tactical(i)).collect();
                ctr(own, |c| {
                    c.menu_pruned += 1;
                    c.root_pruned += u64::from(root);
                });
                return out;
            }
        }
        return base;
    }
    if let Some(card) = token_follow(&choice.ask) {
        ctr(own, |c| c.fol_q += 1);
        if follow_dead(pos, choice.actor, card).is_some() {
            let out: Vec<usize> = base.iter().copied().filter(|i| !matches!(choice.opts.as_slice().get(*i), Some(Opt::Strategy(strategy::Opt::Follow)))).collect();
            if !out.is_empty() && out.len() < base.len() {
                ctr(own, |c| {
                    c.fol_pruned += (base.len() - out.len()) as u64;
                    c.root_pruned += u64::from(root);
                });
                return out;
            }
        }
    }
    base
}

// ---------------------------------------------------------------------------------------------------------------------------------
// Snapshots (what "nothing happened" compares)
// ---------------------------------------------------------------------------------------------------------------------------------

/// The public standing of every seat and a hash of the board (units everywhere, planet control; not the command tokens, not the
/// exhaustion of planet cards).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Snap {
    pub board: u64,
    pub units: [i32; SEATS],
    pub structures: [i32; SEATS],
    pub planets: [i32; SEATS],
    pub exhausted: [i32; SEATS],
    pub vp: [i32; SEATS],
    pub tg: [i32; SEATS],
    pub comm: [i32; SEATS],
    pub hand: [i32; SEATS],
    pub secrets: [i32; SEATS],
    pub techs: [i32; SEATS],
    pub tokens: [i32; SEATS],
    pub frags: [i32; SEATS],
}

fn mix(h: u64, x: u64) -> u64 {
    let mut z = (h ^ x).wrapping_add(0x9e37_79b9_7f4a_7c15);
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

impl Snap {
    #[must_use]
    pub fn of(pos: &Position) -> Self {
        let seen = pos.seen_for(Seat(0));
        let mut s = Self::default();
        let mut h = 0u64;
        let count = |s: &mut Self, u: ti4_engine_core::state::Piece| {
            let o = usize::from(u.owner().0);
            if o < SEATS {
                s.units[o] += 1;
                s.structures[o] += i32::from(u.kind().data().structure);
            }
        };
        for system in seen.map_systems() {
            let view = seen.system(system);
            for u in view.units() {
                h = h.wrapping_add(mix(0, (system.index() as u64) << 32 | u64::from(u.bits())));
                count(&mut s, *u);
            }
            for planet in view.planets().as_slice() {
                let pv = view.planet(*planet);
                h = h.wrapping_add(mix(0, (planet.index() as u64) << 40 | 0xff << 32 | u64::from(pv.control.map_or(99, |c| c.0))));
                for u in pv.units {
                    h = h.wrapping_add(mix(0, (planet.index() as u64) << 40 | u64::from(u.bits())));
                    count(&mut s, *u);
                }
                if let Some(c) = pv.control
                    && usize::from(c.0) < SEATS
                {
                    s.planets[usize::from(c.0)] += 1;
                    s.exhausted[usize::from(c.0)] += i32::from(pv.exhausted);
                }
            }
        }
        s.board = h;
        for i in 0..SEATS {
            if let Some(v) = seen.seat(Seat(u8::try_from(i).unwrap_or(0))) {
                s.vp[i] = v.victory_points;
                s.tg[i] = v.trade_goods;
                s.comm[i] = v.commodities;
                s.hand[i] = i32::try_from(v.action_cards_held).unwrap_or(0);
                s.secrets[i] = i32::try_from(v.secret_objectives_held).unwrap_or(0);
                s.techs[i] = i32::try_from(v.technologies.len()).unwrap_or(0);
                s.tokens[i] = v.tactic_tokens + v.fleet_tokens + v.strategic_tokens;
                s.frags[i] = v.relic_fragments.counts.iter().map(|c| i32::from(*c)).sum::<i32>() + i32::try_from(v.exploration_cards.len()).unwrap_or(0);
            }
        }
        s
    }

    /// The seat's own standing is unchanged (units, structures, planets, readied planets, points, goods, commodities, cards,
    /// technologies, fragments): what a follow is judged by (the board may change by the primary player's action meanwhile).
    #[must_use]
    pub fn same_seat(&self, after: &Self, seat: usize) -> bool {
        self.units[seat] == after.units[seat]
            && self.structures[seat] == after.structures[seat]
            && self.planets[seat] == after.planets[seat]
            && self.exhausted[seat] <= after.exhausted[seat]
            && self.vp[seat] == after.vp[seat]
            && self.tg[seat] == after.tg[seat]
            && self.comm[seat] == after.comm[seat]
            && self.hand[seat] == after.hand[seat]
            && self.secrets[seat] == after.secrets[seat]
            && self.techs[seat] == after.techs[seat]
            && self.frags[seat] == after.frags[seat]
    }

    /// Nothing changed for `seat` between `self` and `after` but the exhaustion of planet cards and command tokens spent: the board,
    /// control, points, goods, commodities, cards, technologies, fragments, no token gained (Rally).
    #[must_use]
    pub fn same_for(&self, after: &Self, seat: usize) -> bool {
        self.board == after.board
            && self.vp[seat] == after.vp[seat]
            && self.tg[seat] == after.tg[seat]
            && self.comm[seat] == after.comm[seat]
            && self.hand[seat] == after.hand[seat]
            && self.secrets[seat] == after.secrets[seat]
            && self.techs[seat] == after.techs[seat]
            && self.frags[seat] == after.frags[seat]
            && after.tokens[seat] <= self.tokens[seat]
    }
}

// ---------------------------------------------------------------------------------------------------------------------------------
// The penalty in the tree
// ---------------------------------------------------------------------------------------------------------------------------------

/// An own action in progress inside the tree: what it is and the snapshot before it.
#[derive(Debug, Clone)]
pub struct Track {
    pub follow: Option<StrategyCard>,
    pub round: u32,
    pub pre: Snap,
}

/// A node's waste data: the penalty of the edge into it (win share of the own seat) and the own action still in progress.
#[derive(Debug, Clone, Default)]
pub struct NodeWaste {
    pub pen: f32,
    pub track: Option<Box<Track>>,
}

/// Questions after the end of a tactical action that are not turn questions: Thunder's Edge Warfare's redistribution after its free
/// tactical action, and the followers of the card (their production is not the activation's).
#[must_use]
pub const fn ends_activation(ask: &Ask) -> bool {
    matches!(ask, Ask::Strategy(strategy::Ask::TeWarfareRedistributeAfter { .. } | strategy::Ask::Follow { .. }))
}

/// Whether the action a track follows is over at `pos` (a turn question, another round, another phase, the end).
fn over(pos: &Position, t: &Track) -> bool {
    if pos.round() != t.round {
        return true;
    }
    match pos.choice() {
        None => true,
        Some(c) => matches!(c.ask, Ask::Turn(_) | Ask::Strategy(strategy::Ask::Draft)) || (t.follow.is_none() && ends_activation(&c.ask)) || pos.seen().is_some_and(|s| s.phase() != Phase::Action),
    }
}

/// The waste data of a child: `parent` is the parent's position and question (with the picked option) when the edge was a pick,
/// `inherited` the parent's track, `child` the child's position (`None`: a terminal), `chance`: the child is a chance node (dice: never
/// dead). Returns the node's data and whether it is penalised as an activation (`Some(true)`) or a follow (`Some(false)`).
#[must_use]
pub fn child_waste(cfg: &WasteCfg, own: u8, parent: Option<(&Position, &Choice, usize)>, inherited: Option<&Track>, child: Option<&Position>, chance: bool) -> (NodeWaste, Option<bool>) {
    if cfg.pen <= 0.0 {
        return (NodeWaste::default(), None);
    }
    let started = parent.and_then(|(pp, c, opt)| {
        if c.actor.0 != own {
            return None;
        }
        let o = c.opts.as_slice().get(opt)?;
        if filter::is_activation(&c.ask) && filter::system_of(o).is_some() {
            return Some(Track { follow: None, round: pp.round(), pre: Snap::of(pp) });
        }
        if let (Some(card), Opt::Strategy(strategy::Opt::Follow)) = (token_follow(&c.ask), o) {
            return Some(Track { follow: Some(card), round: pp.round(), pre: Snap::of(pp) });
        }
        None
    });
    let Some(t) = started.or_else(|| inherited.cloned()) else { return (NodeWaste::default(), None) };
    let (Some(cp), false) = (child, chance) else { return (NodeWaste::default(), None) };
    if !over(cp, &t) {
        return (NodeWaste { pen: 0.0, track: Some(Box::new(t)) }, None);
    }
    let after = Snap::of(cp);
    let s = usize::from(own) % SEATS;
    let dead = match t.follow {
        None => t.pre.same_for(&after, s),
        // A follow also yields by readying planets (Diplomacy) or replenishing commodities (Trade): exhaustion and commodities count.
        Some(_) => t.pre.same_seat(&after, s),
    };
    if dead {
        ctr(own, |c| if t.follow.is_some() { c.pen_fol += 1 } else { c.pen_act += 1 });
        (NodeWaste { pen: cfg.pen, track: None }, Some(t.follow.is_none()))
    } else {
        (NodeWaste::default(), None)
    }
}

/// The tactical + strategy command tokens `own` holds at `pos` (for the `tokv` shaping).
#[must_use]
pub fn own_tokens(pos: &Position, own: u8) -> f32 {
    pos.seen_for(Seat(own)).seat(Seat(own)).map_or(0.0, |v| (v.tactic_tokens + v.strategic_tokens) as f32)
}

/// `v` with `pen` of `own`'s share moved to the other seats equally (the vector keeps its sum).
#[must_use]
pub fn penalised(v: &V, own: u8, pen: f32) -> V {
    if pen == 0.0 {
        return *v;
    }
    let mut out = *v;
    let s = usize::from(own) % SEATS;
    out[s] -= pen;
    let share = pen / (SEATS as f32 - 1.0);
    for (i, x) in out.iter_mut().enumerate() {
        if i != s {
            *x += share;
        }
    }
    out
}

// ---------------------------------------------------------------------------------------------------------------------------------
// The meter (read-only trace of a real game)
// ---------------------------------------------------------------------------------------------------------------------------------

static METER_ON: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// `--waste-trace`: every later game of this process records the meter.
pub fn set_meter(on: bool) {
    METER_ON.store(on, std::sync::atomic::Ordering::SeqCst);
}

#[must_use]
pub fn meter_on() -> bool {
    METER_ON.load(std::sync::atomic::Ordering::SeqCst)
}

struct Act {
    seat: u8,
    round: u32,
    system: System,
    te: bool,
    pre: Snap,
    old_why: u8,
    live: u8,
    n_opts: usize,
    n_kept: usize,
    n_kept_dead: usize,
    n_live: usize,
    unpassed_others: u32,
    mine: u32,
    enemy: u32,
    moves: u32,
    produced: i32,
    rolls: u32,
    last_units: i32,
}

struct Fol {
    seat: u8,
    card: StrategyCard,
    primary: bool,
    costs: bool,
    round: u32,
    pre: Snap,
    static_dead: Option<&'static str>,
    /// Diplomacy: the seat's exhausted planets before.
    exhausted: Vec<Planet>,
}

#[derive(Default)]
struct Meter {
    events: Vec<Value>,
    act: Option<Act>,
    fol: Vec<Fol>,
    /// Diplomacy follows and primaries: (seat, readied planets, spent since).
    dipl: Vec<(u8, u32, bool, Vec<(Planet, bool)>)>,
    /// Token pools after the last answer, and the ask kind being answered.
    pools: [[i32; 3]; SEATS],
    kind: String,
    /// Tokens spent per (seat, ask kind).
    spends: BTreeMap<(u8, String), [i64; 3]>,
    phase: Option<Phase>,
}

thread_local! {
    static METER: RefCell<Option<Meter>> = const { RefCell::new(None) };
    static LAST: RefCell<Option<Value>> = const { RefCell::new(None) };
}

fn pools(pos: &Position) -> [[i32; 3]; SEATS] {
    let seen = pos.seen_for(Seat(0));
    let mut out = [[0; 3]; SEATS];
    for (i, o) in out.iter_mut().enumerate() {
        if let Some(v) = seen.seat(Seat(u8::try_from(i).unwrap_or(0))) {
            *o = [v.tactic_tokens, v.fleet_tokens, v.strategic_tokens];
        }
    }
    out
}

/// Start the meter of a game (when `--waste-trace` is on) at its first position.
pub fn meter_begin(pos: &Position) {
    clear_counters();
    if !meter_on() {
        return;
    }
    METER.with(|m| {
        *m.borrow_mut() = Some(Meter { pools: pools(pos), phase: pos.seen().map(|s| s.phase()), ..Meter::default() });
    });
}

/// Close the meter of the game just played (at its last position): the result waits for [`meter_result`].
pub fn meter_finish(pos: &Position) {
    let done = METER.with(|m| {
        let mut meter = m.borrow_mut().take()?;
        meter.close_all(pos);
        meter.close_dipl();
        let spend: serde_json::Map<String, Value> = meter.spends.iter().map(|((s, k), v)| (format!("{s}|{k}"), json!(v))).collect();
        Some(json!({"ev": meter.events, "spend": spend}))
    });
    LAST.with(|l| *l.borrow_mut() = done);
}

/// The meter of this thread's last game (`None` when off): `{"ev": [...], "spend": {"seat|Ask.Kind": [tactical, fleet, strategy]}}`.
#[must_use]
pub fn meter_result() -> Option<Value> {
    LAST.with(|l| l.borrow_mut().take())
}

/// After every answer of the real game.
pub fn meter_after(pos: &Position) {
    METER.with(|m| {
        if let Some(meter) = m.borrow_mut().as_mut() {
            meter.after(pos);
        }
    });
}

/// Wraps a seat's agent: tells the meter each question and the option answered (read-only).
pub struct MeterAgent {
    pub inner: Box<dyn SeatAgent>,
}

impl SeatAgent for MeterAgent {
    fn decide(&mut self, pos: &Position, choice: &Choice) -> Result<Decision, String> {
        let d = self.inner.decide(pos, choice)?;
        METER.with(|m| {
            if let Some(meter) = m.borrow_mut().as_mut() {
                let opt = pos.resolve(&d.answer).and_then(|p| (0..choice.opts.len()).find(|i| choice.pick(*i) == Some(p)));
                meter.before(pos, choice, opt);
            }
        });
        Ok(d)
    }

    fn observe(&mut self, pos: &Position, applied: &Applied) {
        self.inner.observe(pos, applied);
    }
}

fn exhausted_of(pos: &Position, me: Seat) -> Vec<Planet> {
    let seen = pos.seen_for(me);
    seen.controlled_planets(me).as_slice().iter().map(|(_, p)| *p).filter(|p| !seen.planet_is_ready(*p)).collect()
}

/// `Production(Pay(..))` -> `Production.Pay`.
fn kind_name(ask: &Ask) -> String {
    ti4_mcts_features::kind::ask_name(ask)
}

impl Meter {
    fn before(&mut self, pos: &Position, choice: &Choice, opt: Option<usize>) {
        self.kind = kind_name(&choice.ask);
        let seat = choice.actor.0;
        let o = opt.and_then(|i| choice.opts.as_slice().get(i)).copied();
        if filter::is_activation(&choice.ask)
            && let Some(system) = o.as_ref().and_then(filter::system_of)
        {
            self.close_act(pos);
            let Some(seen) = pos.seen() else { return };
            let cx = ActCx::of(&seen, choice.actor);
            let kept = filter::activate_on(&seen, choice, &cx.board);
            let live: Vec<u8> = choice.opts.iter().map(|o| filter::system_of(o).map_or(MOVE, |s| live_reasons(&seen, choice.actor, s, &cx))).collect();
            let n_kept_dead = kept.keep.iter().zip(&live).filter(|(k, l)| **k && **l == 0).count();
            let pres = present(&seen, choice.actor, system);
            let unpassed_others = (0..SEATS).filter(|s| *s != usize::from(seat)).filter(|s| seen.seat(Seat(u8::try_from(*s).unwrap_or(0))).is_some_and(|v| !v.passed)).count() as u32;
            let idx = opt.unwrap_or(0);
            let pre = Snap::of(pos);
            self.act = Some(Act {
                seat,
                round: pos.round(),
                system,
                te: matches!(choice.ask, Ask::Strategy(strategy::Ask::TeWarfareTactical)),
                pre,
                old_why: kept.why.get(idx).copied().unwrap_or(0),
                live: live.get(idx).copied().unwrap_or(0),
                n_opts: choice.opts.len(),
                n_kept: kept.kept(),
                n_kept_dead,
                n_live: live.iter().filter(|l| **l != 0).count(),
                unpassed_others,
                mine: pres.mine,
                enemy: pres.enemy,
                moves: 0,
                produced: 0,
                rolls: 0,
                last_units: pre.units[usize::from(seat) % SEATS],
            });
            return;
        }
        if let (Ask::Tactical(tactical::Ask::Move { .. }), Some(Opt::Tactical(tactical::Opt::Move { .. }))) = (&choice.ask, o)
            && let Some(a) = self.act.as_mut()
            && a.seat == seat
        {
            a.moves += 1;
        }
        if let Ask::Strategy(strategy::Ask::Follow { card, costs_token, .. }) = choice.ask {
            let follows = matches!(o, Some(Opt::Strategy(strategy::Opt::Follow | strategy::Opt::Waive(_) | strategy::Opt::WaiveBy(..))));
            let paid = matches!(o, Some(Opt::Strategy(strategy::Opt::Follow))) && costs_token;
            let static_dead = follow_dead(pos, choice.actor, card);
            self.events.push(json!({"t": "fq", "s": seat, "r": pos.round(), "card": format!("{:?}", card.data().kind), "ct": costs_token, "y": follows, "sd": static_dead, "no": choice.opts.len(), "dno": (card.data().kind == StrategyCardKind::Diplomacy).then(|| diplomacy_no_outlet(pos, choice.actor))}));
            if follows {
                self.fol.push(Fol { seat, card, primary: false, costs: paid, round: pos.round(), pre: Snap::of(pos), static_dead, exhausted: exhausted_of(pos, choice.actor) });
            }
        }
        if let (Ask::Turn(turn::Ask::ActionMenu), Some(Opt::Turn(turn::Opt::Strategic { card, .. }))) = (&choice.ask, o) {
            self.fol.push(Fol { seat, card, primary: true, costs: false, round: pos.round(), pre: Snap::of(pos), static_dead: None, exhausted: exhausted_of(pos, choice.actor) });
        }
        if let Ask::Turn(turn::Ask::ActionMenu) = choice.ask {
            let pick = match o {
                Some(Opt::Turn(turn::Opt::Tactical)) => "tactical".to_owned(),
                Some(Opt::Turn(turn::Opt::Pass)) => "pass".to_owned(),
                Some(Opt::Turn(turn::Opt::Strategic { .. })) => "strategic".to_owned(),
                Some(other) => {
                    let t = format!("{other:?}");
                    let t = t.trim_start_matches("Turn(");
                    t[..t.find(['(', ' ', ')', '{']).unwrap_or(t.len())].to_owned()
                }
                None => "none".to_owned(),
            };
            let has_pass = choice.opts.iter().any(|o| matches!(o, Opt::Turn(turn::Opt::Pass)));
            let seen = pos.seen_for(choice.actor);
            let tt = seen.seat(choice.actor).map_or(0, |v| v.tactic_tokens);
            let live = choice.opts.iter().any(|o| matches!(o, Opt::Turn(turn::Opt::Tactical))).then(|| any_live_activation(pos, choice.actor));
            self.events.push(json!({"t": "menu", "s": seat, "r": pos.round(), "pick": pick, "pass_ok": has_pass, "tt": tt, "no": choice.opts.len(), "live": live}));
        }
    }

    fn after(&mut self, pos: &Position) {
        let now = pools(pos);
        for s in 0..SEATS {
            let mut spent = [0i64; 3];
            let mut any = false;
            for i in 0..3 {
                let d = now[s][i] - self.pools[s][i];
                if d < 0 {
                    spent[i] = i64::from(-d);
                    any = true;
                }
            }
            if any {
                let e = self.spends.entry((u8::try_from(s).unwrap_or(0), self.kind.clone())).or_default();
                for i in 0..3 {
                    e[i] += spent[i];
                }
            }
        }
        self.pools = now;
        if let Some(a) = self.act.as_mut() {
            a.rolls += pos.rolled().iter().filter(|(r, _)| ti4_engine_search::chance::is_hit_node(r)).count() as u32;
            let u = Snap::of(pos).units[usize::from(a.seat) % SEATS];
            if u > a.last_units {
                a.produced += u - a.last_units;
            }
            a.last_units = u;
        }
        // Diplomacy: a readied planet exhausted again in the action phase was spent.
        let phase = pos.seen().map(|s| s.phase());
        if !self.dipl.is_empty() && phase == Some(Phase::Action) {
            let seen = pos.seen_for(Seat(0));
            for (_, _, _, planets) in &mut self.dipl {
                for (p, spent) in planets.iter_mut() {
                    *spent |= !seen.planet_is_ready(*p);
                }
            }
        }
        if phase != Some(Phase::Action) || pos.choice().is_none() {
            self.close_dipl();
        }
        self.phase = phase;
        let ended = match pos.choice() {
            None => true,
            Some(c) => matches!(c.ask, Ask::Turn(_) | Ask::Strategy(strategy::Ask::Draft)) || phase != Some(Phase::Action),
        };
        if ended {
            self.close_all(pos);
        } else if pos.choice().is_some_and(|c| ends_activation(&c.ask)) {
            self.close_act(pos);
        }
    }

    fn close_all(&mut self, pos: &Position) {
        self.close_act(pos);
        if self.fol.is_empty() {
            return;
        }
        let post = Snap::of(pos);
        let seen = pos.seen_for(Seat(0));
        for f in std::mem::take(&mut self.fol) {
            let s = usize::from(f.seat) % SEATS;
            let kind = f.card.data().kind;
            let d = |a: &[i32; SEATS], b: &[i32; SEATS]| b[s] - a[s];
            let yielded = match kind {
                StrategyCardKind::Leadership => d(&f.pre.tokens, &post.tokens) + i32::from(!f.primary && f.costs),
                StrategyCardKind::Diplomacy => {
                    if f.primary { i32::from(!f.pre.same_for(&post, s) || f.pre.exhausted[s] != post.exhausted[s]) } else { f.pre.exhausted[s] - post.exhausted[s] }
                }
                StrategyCardKind::Politics => d(&f.pre.hand, &post.hand),
                StrategyCardKind::Construction => d(&f.pre.structures, &post.structures) + i32::from(f.pre.units[s] < post.units[s]),
                StrategyCardKind::Trade => d(&f.pre.comm, &post.comm) + d(&f.pre.tg, &post.tg),
                StrategyCardKind::Warfare => i32::from(!f.pre.same_for(&post, s) || f.pre.units[s] != post.units[s]),
                StrategyCardKind::Technology => d(&f.pre.techs, &post.techs),
                StrategyCardKind::Imperial => d(&f.pre.secrets, &post.secrets) + d(&f.pre.vp, &post.vp),
            };
            let same = f.pre.same_seat(&post, s);
            if kind == StrategyCardKind::Diplomacy {
                let readied: Vec<(Planet, bool)> = f.exhausted.iter().copied().filter(|p| seen.planet_is_ready(*p)).map(|p| (p, false)).collect();
                if !readied.is_empty() {
                    self.dipl.push((f.seat, f.round, f.primary, readied));
                }
            }
            self.events.push(json!({"t": if f.primary { "pri" } else { "fol" }, "s": f.seat, "r": f.round, "sec_pre": f.pre.secrets[s], "card": format!("{kind:?}"), "ct": f.costs, "yield": yielded, "same": same, "sd": f.static_dead}));
        }
    }

    fn close_act(&mut self, pos: &Position) {
        let Some(a) = self.act.take() else { return };
        let post = Snap::of(pos);
        let s = usize::from(a.seat) % SEATS;
        let same = a.pre.same_for(&post, s);
        let dead = same && a.rolls == 0;
        self.events.push(json!({
            "t": "act", "s": a.seat, "r": a.round, "sys": format!("{:?}", a.system), "te": a.te,
            "why": a.old_why, "live": a.live, "no": a.n_opts, "nk": a.n_kept, "nkd": a.n_kept_dead, "nl": a.n_live,
            "unp": a.unpassed_others, "mine": a.mine, "enemy": a.enemy,
            "mv": a.moves, "pr": a.produced, "ro": a.rolls,
            "pl": post.planets[s] - a.pre.planets[s], "st": post.structures[s] - a.pre.structures[s], "vp": post.vp[s] - a.pre.vp[s],
            "tg": post.tg[s] - a.pre.tg[s], "dead": dead,
        }));
    }

    fn close_dipl(&mut self) {
        for (seat, round, primary, planets) in std::mem::take(&mut self.dipl) {
            let spent = planets.iter().filter(|(_, s)| *s).count();
            self.events.push(json!({"t": "dspend", "s": seat, "r": round, "pri": primary, "readied": planets.len(), "spent": spent}));
        }
    }
}
