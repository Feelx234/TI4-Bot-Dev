//! Counterfactual reach of the public objectives a seat did NOT meet at a status phase, and of the Imperial point
//! (docs/STUDY_OBJECTIVES.md). Read-only: it replays answer logs with no agent (as `vp_pace`) and only reads the core state;
//! it changes no game and writes JSON lines to stdout.
//!
//! ```text
//! objectives_reach --answers LOG.jsonl[,LOG2..] [--max N] [--skip N] [--net SUBSTR] [--sims S]
//! ```
//!
//! For every round and seat, three looks: `A` = the first action-phase question (all planets ready), `P` = the seat's pass,
//! `S` = the first status-phase question (before any scoring). For each revealed public objective the seat had not scored, the
//! engine's own requirement functions (`query::objectives`) give `have / threshold` at A, P and S. When it is unmet at S, the
//! counterfactual asks whether the seat could have met it:
//!
//! - **board objectives** (planets, systems, ships in systems): the engine's movement (`transit::activatable`, `reach::SeatReach`,
//!   `reach::SeatFleet`, `transit::loadable`) lists the systems one tactical action away, the ships that reach each one (not from a
//!   system holding the seat's command token), the ground forces they can carry and the planets they can take (no rival ground
//!   force; systems with rival ships are left out). Activations are picked greedily by their gain (the engine's progress on the
//!   imagined position) within the tactic tokens the seat had, one activation per origin system. `fixA` = met with the tokens and
//!   units of the action-phase start, `fixP` = met with what was left at the pass. `fixB` (one more round): any system within 3
//!   tiles of the seat's units without rival ships, unlimited ground forces, tokens + 3.
//! - **rule objectives** (technologies, structures, fleet size, flagship, spend / trade goods / tokens): closed-form checks of the
//!   Technology / Construction cards in play, resources, influence, trade goods and tokens, see `rule_fix`.
//!
//! The Imperial entry per round: holder, whether the point was scored, Mecatol's controller, the holder's ships that reach Mecatol at
//! A, the defenders, the tile distance from the holder's nearest ship, and the strategy-phase pick order.

use serde_json::{Value, json};
use ti4_engine_core::generated::{Planet, PublicObjective, StrategyCard, System, UnitBaseType};
use ti4_engine_core::kernel::Kernel;
use ti4_engine_core::query::objectives::{self as q, Imagined, Pos, SeatFacts};
use ti4_engine_core::query::{board, fleet, reach, transit};
use ti4_engine_core::state::ObjectiveRef;
use ti4_engine_core::tables::Scope;
use ti4_engine_core::{CoreState, Seat, SysSet};
use ti4_engine_search::Position;
use ti4_engine_search::answerlog::{self, AnswerLog};
use ti4_engine_search::{mcts_spec, start};

/// One activation the seat could make: the system, the planets it could take there, the ground forces that arrive, whether rival
/// ships sit there, and the origin it uses.
#[derive(Clone)]
struct Move {
    sys: System,
    planets: Vec<Planet>,
    ground: usize,
    origin: Option<System>,
}

fn is_ship(scope: Scope, u: ti4_engine_core::generated::Unit) -> bool {
    scope.unit(u).is_some_and(|d| d.ship)
}

fn non_fighter_ship(scope: Scope, u: ti4_engine_core::generated::Unit) -> bool {
    scope.unit(u).is_some_and(|d| d.ship && d.base_type != UnitBaseType::Fighter)
}

fn rival_ships(core: &CoreState, scope: Scope, seat: Seat, sys: System) -> usize {
    board::space_units(core, sys).iter().filter(|p| p.owner() != seat && non_fighter_ship(scope, p.kind())).count()
}

fn rival_ground(core: &CoreState, seat: Seat, pl: Planet) -> usize {
    board::planet_units(core, pl).iter().filter(|p| p.owner() != seat && fleet::is_ground_force(p.kind())).count()
}

fn open_planets(core: &CoreState, scope: Scope, seat: Seat, sys: System) -> Vec<Planet> {
    board::planets_in(core, scope, sys)
        .as_slice()
        .iter()
        .copied()
        .filter(|pl| !q::is_space_station(*pl) && board::control(core, *pl) != Some(seat) && rival_ground(core, seat, *pl) == 0)
        .collect()
}

/// The activations one tactical action away (engine movement), uncontested only.
fn moves_now(core: &CoreState, k: &Kernel, scope: Scope, seat: Seat) -> Vec<Move> {
    let Some(act) = transit::activatable(core, k, seat, false) else { return Vec::new() };
    let Some(sr) = reach::SeatReach::new(core, k, seat, false) else { return Vec::new() };
    let fl = reach::SeatFleet::new(core, k, seat);
    let mut out = Vec::new();
    for x in act {
        if rival_ships(core, scope, seat, x) > 0 {
            continue;
        }
        let rules = sr.rules_for(core, k, x);
        let mut caps: Vec<(System, i64)> = Vec::new();
        fl.movable_each(&rules, |o, _kind, cap| {
            if board::has_token(core, o, seat) {
                return;
            }
            match caps.iter_mut().find(|(s, _)| *s == o) {
                Some(e) => e.1 += cap,
                None => caps.push((o, cap)),
            }
        });
        if caps.is_empty() {
            continue;
        }
        let mut ground = 0usize;
        let mut best: Option<(System, i64)> = None;
        for (o, cap) in &caps {
            let g = transit::loadable(core, k, seat, *o, false).iter().filter(|c| fleet::is_ground_force(c.piece.kind())).count() as i64;
            let carried = g.min(*cap);
            ground += carried as usize;
            if best.is_none_or(|(_, b)| carried > b) {
                best = Some((*o, carried));
            }
        }
        out.push(Move { sys: x, planets: open_planets(core, scope, seat, x), ground, origin: best.map(|b| b.0) });
    }
    out
}

/// Tile distance (map adjacency) from any system in `from` to every system.
fn distances(core: &CoreState, from: &SysSet) -> Vec<u32> {
    let mut d = vec![u32::MAX; System::COUNT];
    let Some(g) = core.galaxy() else { return d };
    let mut frontier: Vec<usize> = from.iter().collect();
    for s in &frontier {
        d[*s] = 0;
    }
    let mut step = 0;
    while !frontier.is_empty() && step < 8 {
        step += 1;
        let mut next = Vec::new();
        for s in frontier {
            for n in g.adjacent(ti4_engine_core::ids::system_at(s)).iter() {
                if d[n] == u32::MAX {
                    d[n] = step;
                    next.push(n);
                }
            }
        }
        frontier = next;
    }
    d
}

fn ship_systems(core: &CoreState, scope: Scope, seat: Seat) -> SysSet {
    let mut s = SysSet::EMPTY;
    for (sys, cell) in core.board().systems() {
        if cell.units.as_slice().iter().any(|p| p.owner() == seat && is_ship(scope, p.kind())) {
            s.insert(sys.index());
        }
    }
    s
}

/// One more round: every system within 3 tiles of the seat's units without rival ships, any open planet there.
fn moves_relaxed(core: &CoreState, scope: Scope, seat: Seat) -> Vec<Move> {
    let units = board::systems_with_units_anywhere(core, seat);
    let d = distances(core, &units);
    let Some(g) = core.galaxy() else { return Vec::new() };
    let mut out = Vec::new();
    for i in g.in_play().iter() {
        if d[i] > 3 {
            continue;
        }
        let x = ti4_engine_core::ids::system_at(i);
        if g.is_hyperlane(x) || rival_ships(core, scope, seat, x) > 0 {
            continue;
        }
        let planets = open_planets(core, scope, seat, x);
        out.push(Move { sys: x, ground: planets.len(), planets, origin: None });
    }
    out
}

struct Prog {
    have: i64,
    thr: i64,
    met: bool,
    fam: String,
}

fn prog(core: &CoreState, f: &SeatFacts, edge: &SysSet, obj: PublicObjective, im: Imagined<'_>) -> Option<Prog> {
    let pos = Pos::new(core, f, core.galaxy().is_some(), im);
    if let Some(p) = q::counting_progress(&pos, edge, obj).or_else(|| q::remaining_position_progress(&pos, obj)) {
        return Some(Prog { have: p.have as i64, thr: p.threshold as i64, met: p.satisfied(), fam: format!("{:?}", p.family) });
    }
    q::cost_of(obj)?;
    let c = q::bought_progress(&pos, obj)?;
    Some(Prog { have: c.have, thr: c.target, met: c.satisfied(), fam: format!("Cost{:?}", c.family) })
}

/// Families the imagined position answers (planets taken, a ship in a system).
fn board_family(fam: &str) -> bool {
    matches!(
        fam,
        "NonHome" | "OnTheRim" | "SameTrait" | "TechSpecialties" | "PlanetlessSystems" | "NotableSystems" | "ShipsAdjacentToMecatol" | "WeakerNeighbours" | "RivalHomePlanets"
    )
}

/// Greedy: the activations with the largest gain, at most `budget`, one per origin. Returns the activations needed to meet the
/// objective (`None`: not met within the budget) and the best `have` reached.
fn board_fix(core: &CoreState, f: &SeatFacts, edge: &SysSet, obj: PublicObjective, moves: &[Move], budget: i64) -> (Option<i64>, i64) {
    let Some(base) = prog(core, f, edge, obj, Imagined::NONE) else { return (None, 0) };
    if base.met {
        return (Some(0), base.have);
    }
    if budget <= 0 {
        return (None, base.have);
    }
    // per move: the planets it would take (best `ground` of them by single gain) and its gain
    let mut scored: Vec<(i64, Vec<Planet>, System, Option<System>)> = Vec::new();
    for m in moves {
        let mut pls = m.planets.clone();
        if pls.len() > m.ground {
            let mut by: Vec<(i64, Planet)> = pls
                .iter()
                .map(|pl| {
                    let one = [*pl];
                    let sys = [m.sys];
                    let h = prog(core, f, edge, obj, Imagined { planets: &one, systems: &sys, technologies: &[], structures: &[] }).map_or(0, |p| p.have);
                    (h, *pl)
                })
                .collect();
            by.sort_by(|a, b| b.0.cmp(&a.0));
            pls = by.into_iter().take(m.ground).map(|x| x.1).collect();
        }
        let sys = [m.sys];
        let h = prog(core, f, edge, obj, Imagined { planets: &pls, systems: &sys, technologies: &[], structures: &[] }).map_or(0, |p| p.have);
        if h > base.have {
            scored.push((h - base.have, pls, m.sys, m.origin));
        }
    }
    scored.sort_by(|a, b| b.0.cmp(&a.0));
    let (mut pl_acc, mut sys_acc, mut used): (Vec<Planet>, Vec<System>, Vec<System>) = (Vec::new(), Vec::new(), Vec::new());
    let mut best = base.have;
    let mut n = 0;
    for (_, pls, sys, origin) in scored {
        if n >= budget {
            break;
        }
        if let Some(o) = origin {
            if used.contains(&o) {
                continue;
            }
            used.push(o);
        }
        pl_acc.extend(pls);
        sys_acc.push(sys);
        n += 1;
        if let Some(p) = prog(core, f, edge, obj, Imagined { planets: &pl_acc, systems: &sys_acc, technologies: &[], structures: &[] }) {
            best = best.max(p.have);
            if p.met {
                return (Some(n), best);
            }
        }
    }
    (None, best)
}

/// What a seat holds at one look.
#[derive(Clone, Copy, Default)]
struct Kit {
    tactic: i64,
    fleet: i64,
    strat: i64,
    ready_res: i64,
    ready_inf: i64,
    own_res: i64,
    own_inf: i64,
    tg: i64,
    ships: i64,
    max_fleet: i64,
    docks: i64,
    techs: i64,
    planets: i64,
    nonhome_free: i64,
}

fn kit(core: &CoreState, scope: Scope, f: &SeatFacts) -> Kit {
    let seat = f.seat;
    let mut k = Kit::default();
    if let Some(p) = core.players().by_seat(seat) {
        k.tactic = i64::from(p.econ.tactic_tokens);
        k.fleet = i64::from(p.econ.fleet_tokens);
        k.strat = i64::from(p.econ.strategic_tokens);
        k.tg = i64::from(p.econ.trade_goods);
        k.techs = p.tech.owned.iter().count() as i64;
    }
    let structured: Vec<Planet> = f.structures.as_slice().iter().map(|(_, p)| *p).collect();
    for (sys, pl) in board::controlled_planets(core, seat).as_slice() {
        let d = pl.data();
        let (r, i) = (i64::from(d.resources), i64::from(d.influence));
        k.own_res += r;
        k.own_inf += i;
        if !board::exhausted(core, *pl) {
            k.ready_res += r;
            k.ready_inf += i;
        }
        k.planets += 1;
        if Some(*sys) != f.home && !structured.contains(pl) {
            k.nonhome_free += 1;
        }
    }
    let _ = scope;
    for (_, n) in f.fleet.as_slice() {
        k.ships += i64::from(*n);
        k.max_fleet = k.max_fleet.max(i64::from(*n));
    }
    k.docks = i64::from(f.by_base[UnitBaseType::Spacedock.index()]);
    k
}

/// Strategy-card state of the round at one look: holder and whether exhausted.
fn card(core: &CoreState, c: StrategyCard) -> Option<(Seat, bool)> {
    core.players().iter().find(|x| x.strat.as_slice().contains(&c)).map(|x| (x.seat, x.strat_exhausted.contains(c)))
}

/// Closed-form checks for the objectives the imagined position does not answer. `at_pass`: the look is the seat's pass (spends
/// already made). Returns `Some(true)` = closable with this look's means, `Some(false)` not, `None` = not a rule family.
fn rule_fix(core: &CoreState, seat: Seat, fam: &str, short: i64, k: &Kit, at_pass: bool, relaxed: bool) -> Option<bool> {
    let extra = i64::from(relaxed);
    let tech = card(core, StrategyCard::Technology);
    let cons = card(core, StrategyCard::Construction);
    // research / structures this look still allows
    let cap = |c: Option<(Seat, bool)>, primary: i64, primary_cost: i64, sec_cost: i64| -> i64 {
        match c {
            Some((h, ex)) if h == seat => {
                if at_pass && ex {
                    0
                } else if k.ready_res >= primary_cost {
                    primary
                } else {
                    primary - 1
                }
            }
            Some((_, ex)) => i64::from(!(at_pass && ex) && k.strat >= 1 && k.ready_res >= sec_cost),
            None => 0,
        }
    };
    Some(match fam {
        "UnitUpgrades" | "Colours { per_colour: 2 }" => short <= cap(tech, 2, 6, 4) + extra,
        "Structures" | "StructuresAway" => {
            let c = cap(cons, 2, 0, 0) + extra;
            short <= c && (fam == "Structures" || k.nonhome_free >= short)
        }
        "FleetInOneSystem" => {
            // ships in the best system + cheap ships built at a dock (1 resource each), within the fleet supply; relaxed: gather every ship
            let need = k.max_fleet + short;
            let build = if k.docks > 0 { (k.ready_res + k.tg).min(6) } else { 0 };
            let base = if relaxed { k.ships } else { k.max_fleet };
            base + build >= need && k.fleet + extra >= need
        }
        "CapitalShipSystems" => k.docks > 0 && !at_pass && k.ready_res + k.tg + extra * 3 >= 8,
        "CapitalShipsInRivalHomeOrMecatol" | "DistinctRivalHomeReaches" | "AttachedPlanets" => false,
        // bought objectives: affordable at the action-phase start = keep it until the status phase; nothing comes back after the pass
        f if f.starts_with("CostTradeGoods") => {
            let trade = matches!(card(core, StrategyCard::Trade), Some((h, _)) if h == seat);
            !at_pass && short <= 3 * i64::from(trade) + 3 * extra
        }
        f if f.starts_with("Cost") => !at_pass && short <= 2 * extra,
        _ => return None,
    })
}

struct Look {
    kit: Kit,
    rows: Vec<(PublicObjective, Prog, Option<i64>, i64)>,
}

/// Progress of every revealed public objective the seat has not scored, with the board fix within this look's tactic tokens.
fn look(p: &Position, seat: Seat, relaxed: bool) -> Look {
    let core = p.core();
    let k = p.table().kernel;
    let scope = reach::scope_of(k);
    let seen = p.seen_for(seat);
    let f = SeatFacts::of(core, scope, seat, seen.terms(seat, false));
    let edge = q::edge_systems(core);
    let kt = kit(core, scope, &f);
    let scored = core.objectives().scored.get(usize::from(seat.0)).copied().unwrap_or_default();
    let moves = if relaxed { moves_relaxed(core, scope, seat) } else { moves_now(core, k, scope, seat) };
    let budget = if relaxed { kt.tactic + 3 } else { kt.tactic };
    let mut rows = Vec::new();
    for r in core.objectives().revealed.iter() {
        let ObjectiveRef::Public(o) = r else { continue };
        if scored.public.contains(*o) {
            continue;
        }
        let Some(pr) = prog(core, &f, &edge, *o, Imagined::NONE) else { continue };
        let (fix, best) = if !pr.met && board_family(&pr.fam) { board_fix(core, &f, &edge, *o, &moves, budget) } else { (None, pr.have) };
        rows.push((*o, pr, fix, best));
    }
    Look { kit: kt, rows }
}

fn kit_json(k: &Kit) -> Value {
    json!([k.tactic, k.fleet, k.strat, k.ready_res, k.ready_inf, k.own_res, k.own_inf, k.tg, k.ships, k.max_fleet, k.docks, k.techs, k.planets])
}

#[derive(Default)]
struct Tracker {
    n: usize,
    round_a: u32,
    round_s: u32,
    passed: Vec<bool>,
    a: Vec<Option<Look>>,
    b: Vec<Option<Look>>,
    pass: Vec<Option<Look>>,
    imp: Option<Value>,
    picks: Vec<(u8, String)>,
    pick_round: u32,
    held: Vec<Vec<String>>,
    rounds: Vec<Value>,
    mec_ctrl: Vec<Value>,
    vp_seen: usize,
    prev_phase: u8,
    imp_points: Vec<(u32, u8)>,
}

fn mecatol(core: &CoreState) -> Option<u8> {
    board::control(core, Planet::MecatolRex).or_else(|| board::control(core, Planet::MecatolRexTe)).map(|s| s.0)
}

/// The holder's chances on Mecatol at the action-phase start.
fn imperial_look(p: &Position) -> Value {
    let core = p.core();
    let k = p.table().kernel;
    let scope = reach::scope_of(k);
    let m = q::mecatol_in_galaxy(core);
    let mpl: Vec<Planet> = board::planets_in(core, scope, m).as_slice().to_vec();
    let Some((h, _)) = card(core, StrategyCard::Imperial) else { return json!(null) };
    let ctrl = mecatol(core);
    let def_ships = rival_ships(core, scope, h, m);
    let def_ground: usize = mpl.iter().map(|pl| rival_ground(core, h, *pl)).sum();
    let own_ships_there = board::space_units(core, m).iter().filter(|u| u.owner() == h && non_fighter_ship(scope, u.kind())).count();
    // the ships of the holder that reach Mecatol this activation (any rival ships allowed) and the ground forces they carry
    let (mut ships, mut ground, mut activatable) = (0usize, 0i64, false);
    if let (Some(act), Some(sr)) = (transit::activatable(core, k, h, false), reach::SeatReach::new(core, k, h, false)) {
        if act.contains(&m) {
            activatable = true;
            let fl = reach::SeatFleet::new(core, k, h);
            let rules = sr.rules_for(core, k, m);
            let mut caps: Vec<(System, i64)> = Vec::new();
            fl.movable_each(&rules, |o, kind, cap| {
                if board::has_token(core, o, h) {
                    return;
                }
                if non_fighter_ship(scope, kind) {
                    ships += 1;
                }
                match caps.iter_mut().find(|(s, _)| *s == o) {
                    Some(e) => e.1 += cap,
                    None => caps.push((o, cap)),
                }
            });
            for (o, cap) in caps {
                let g = transit::loadable(core, k, h, o, false).iter().filter(|c| fleet::is_ground_force(c.piece.kind())).count() as i64;
                ground += g.min(cap);
            }
        }
    }
    let dist = distances(core, &ship_systems(core, scope, h))[m.index()];
    let tactic = core.players().by_seat(h).map_or(0, |x| x.econ.tactic_tokens);
    let total_ships = ship_systems(core, scope, h).iter().count();
    json!({"holder": h.0, "ctrl": ctrl, "def_ships": def_ships, "def_ground": def_ground, "reach_ships": ships, "reach_ground": ground,
           "activatable": activatable, "dist": if dist == u32::MAX { json!(null) } else { json!(dist) }, "tactic": tactic, "own_ships_there": own_ships_there,
           "ship_systems": total_ships})
}

impl Tracker {
    fn observe(&mut self, p: &Position) {
        let core = p.core();
        let (round, phase) = (p.round(), p.phase_ix());
        if self.n == 0 {
            self.n = core.players().iter().count();
            self.passed = vec![false; self.n];
            self.a = (0..self.n).map(|_| None).collect();
            self.b = (0..self.n).map(|_| None).collect();
            self.pass = (0..self.n).map(|_| None).collect();
            self.held = vec![Vec::new(); self.n];
        }
        for r in core.ledger().vp.iter().skip(self.vp_seen) {
            if format!("{:?}", r.reason) == "ImperialPrimary" {
                self.imp_points.push((round, r.player.0));
            }
        }
        self.vp_seen = core.ledger().vp.len();
        // strategy phase: the pick order
        if phase == 0 {
            if self.pick_round != round {
                self.pick_round = round;
                self.picks.clear();
                self.held = vec![Vec::new(); self.n];
                self.mec_ctrl.push(json!([round, mecatol(core)]));
            }
            for x in core.players().iter() {
                let s = usize::from(x.seat.0);
                for c in x.strat.as_slice() {
                    let name = format!("{c:?}");
                    if s < self.n && !self.held[s].contains(&name) {
                        self.held[s].push(name.clone());
                        self.picks.push((x.seat.0, name));
                    }
                }
            }
        }
        if phase == 1 && self.round_a != round {
            self.round_a = round;
            // late picks (the last card is given without a question)
            for x in core.players().iter() {
                let s = usize::from(x.seat.0);
                for c in x.strat.as_slice() {
                    let name = format!("{c:?}");
                    if s < self.n && !self.held[s].contains(&name) {
                        self.held[s].push(name.clone());
                        self.picks.push((x.seat.0, name));
                    }
                }
            }
            self.passed = vec![false; self.n];
            for s in 0..self.n {
                let seat = Seat(s as u8);
                self.a[s] = Some(look(p, seat, false));
                self.b[s] = Some(look(p, seat, true));
                self.pass[s] = None;
            }
            self.imp = Some(imperial_look(p));
        }
        if phase == 1 || (phase == 2 && self.prev_phase == 1) {
            for x in core.players().iter() {
                let s = usize::from(x.seat.0);
                if s < self.n && x.econ.passed && !self.passed[s] {
                    self.passed[s] = true;
                    self.pass[s] = Some(look(p, x.seat, false));
                }
            }
        }
        if phase == 2 && self.round_s != round && self.round_a == round {
            self.round_s = round;
            let mut seats = Vec::new();
            for s in 0..self.n {
                let seat = Seat(s as u8);
                let st = look(p, seat, false);
                let (a, b, ps) = (self.a[s].take(), self.b[s].take(), self.pass[s].take());
                let mut objs = Vec::new();
                for (o, pr, _, _) in &st.rows {
                    let find = |l: &Option<Look>| l.as_ref().and_then(|l| l.rows.iter().find(|r| r.0 == *o).map(|r| (r.1.have, r.2, r.3)));
                    let (ha, fa, ba) = find(&a).unwrap_or((-1, None, -1));
                    let (hb, fb, bb) = find(&b).unwrap_or((-1, None, -1));
                    let (hp, fp, bp) = find(&ps).unwrap_or((-1, None, -1));
                    let short = (pr.thr - pr.have).max(0);
                    let short_a = (pr.thr - ha).max(0);
                    let ka = a.as_ref().map(|l| l.kit).unwrap_or_default();
                    let kp = ps.as_ref().map(|l| l.kit).unwrap_or_default();
                    let ra = rule_fix(core, seat, &pr.fam, short_a, &ka, false, false);
                    let rb = rule_fix(core, seat, &pr.fam, short_a, &ka, false, true);
                    let rp = rule_fix(core, seat, &pr.fam, short, &kp, true, false);
                    objs.push(json!({"o": format!("{o:?}"), "st": q::stage_of(*o), "fam": pr.fam, "thr": pr.thr, "hA": ha, "hP": hp, "hS": pr.have, "met": pr.met,
                        "fixA": fa, "fixP": fp, "fixB": fb, "bestA": ba, "bestP": bp, "bestB": bb, "hB": hb, "rA": ra, "rP": rp, "rB": rb}));
                }
                seats.push(json!({"seat": s, "objs": objs,
                    "kitA": a.as_ref().map(|l| kit_json(&l.kit)), "kitP": ps.as_ref().map(|l| kit_json(&l.kit)), "kitS": kit_json(&st.kit)}));
            }
            let picks: Vec<Value> = self.picks.iter().map(|(s, c)| json!([s, c])).collect();
            self.rounds.push(json!({"r": round, "seats": seats, "imp": self.imp.take(), "picks": picks, "mec_at_status": mecatol(core)}));
        }
        self.prev_phase = phase;
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let get = |flag: &str| args.iter().position(|a| a == flag).and_then(|i| args.get(i + 1)).cloned();
    let paths = get("--answers").expect("--answers LOG.jsonl");
    let max: usize = get("--max").and_then(|v| v.parse().ok()).unwrap_or(usize::MAX);
    let skip: usize = get("--skip").and_then(|v| v.parse().ok()).unwrap_or(0);
    let net = get("--net").unwrap_or_default();
    let sims = get("--sims").map(|s| format!("sims={s},"));
    let h = std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            let (mut done, mut matched) = (0usize, 0usize);
            for path in paths.split(',') {
                let text = std::fs::read_to_string(path).expect("read log");
                for l in text.lines().filter(|l| !l.trim().is_empty()) {
                    if done >= max {
                        return;
                    }
                    let v: Value = serde_json::from_str(l).expect("json");
                    let seats: Vec<String> = v["seats"].as_array().map(|a| a.iter().filter_map(|s| s.as_str().map(str::to_owned)).collect()).unwrap_or_default();
                    let mcts: Vec<usize> = seats.iter().enumerate().filter(|(_, s)| *s != "rule").map(|(i, _)| i).collect();
                    if seats.len() != 4 || mcts.len() != 1 {
                        continue;
                    }
                    let spec_text = &seats[mcts[0]];
                    if !spec_text.contains(&net) || sims.as_ref().is_some_and(|s| !spec_text.contains(s.as_str())) || v["finished"] != json!(true) {
                        continue;
                    }
                    matched += 1;
                    if matched <= skip {
                        continue;
                    }
                    let seed = v["seed"].as_u64().expect("seed");
                    let ix = AnswerLog::unpack(v["a"].as_str().unwrap_or_default()).expect("answers");
                    let ext: Vec<(u32, String)> = v["x"].as_array().map(|a| a.iter().filter_map(|e| Some((e[0].as_u64()? as u32, e[1].as_str()?.to_owned()))).collect()).unwrap_or_default();
                    let mut spec = mcts_spec(seed);
                    spec.card_set = v["card_set"].as_str().map(str::to_owned);
                    spec.rules_version = v["rules_version"].as_u64().and_then(|r| u32::try_from(r).ok());
                    let mut pos = start(&spec).expect("start");
                    let mut t = Tracker::default();
                    let res = answerlog::replay(&mut pos, &ix, &ext, usize::MAX, |p, _k| t.observe(p));
                    if let Err(e) = res {
                        eprintln!("seed {seed}: {e}");
                        continue;
                    }
                    t.observe(&pos);
                    let ok = answerlog::fingerprint(&pos) == v["end"].as_str().unwrap_or_default();
                    let imp_points: Vec<Value> = t.imp_points.iter().map(|(r, s)| json!([r, s])).collect();
                    println!(
                        "{}",
                        json!({"id": v["id"], "seed": seed, "ok": ok, "round": pos.round(), "vp": pos.vp(), "net": mcts[0], "factions": v["factions"],
                            "rounds": t.rounds, "imp_points": imp_points, "mec_ctrl": t.mec_ctrl})
                    );
                    done += 1;
                }
            }
        })
        .expect("thread");
    h.join().expect("worker");
}
