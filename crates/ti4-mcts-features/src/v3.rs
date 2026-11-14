//! Feature version 3: the cheap feature block (docs/MCTS_FEATURES_V3.md).
//!
//! Every column is appended AFTER the version-2 columns of its block, so a version-3 record starts with the version-2 record of the same
//! state, unchanged (the option block is the version-2 one). Everything is a sum, a count, a flag or a hop distance over the typed state
//! the encoder reads already (the pieces of the systems, the planet cells, the seat's pools, the progress rows), plus one
//! `Seen::movable_counts` per rival and one `objectives_implicating_system` per system; there is no combat solve, no per-option query.
//!
//! | block | columns | content |
//! |---|---|---|
//! | system ([`XS`] = 61) | soft-scaled ship and ground counts per seat (8), space hits / hit points and ground hits / hit points per seat (16), the Lanchester log ratios of the actor against the strongest rival present (2), space-cannon hits of the actor / of rivals (2), the rivals' ships within two hops (3), objectives served (1), hop distances to Mecatol / nearest own / free / rival planet (4), best planet worth and free worth (2), production per seat (4), free capacity per seat (4), supply overflow per seat (4), production potential: the window an activation here gives the actor (11) |
//! | seat ([`XP`] = 49) | ready and exhausted resources / influence (4), spendable resources / influence (2), soft trade goods (1), soft ship and ground totals (2), fleet hits / hit points (2), production total, docks, best dock system (3), the smallest supply headroom (1), command tokens in all (1), leaders: locked / available / spent for the agent, the commander and the hero (9), ready and exhausted planet counts (2), production potential of the best dock system and of the home system for Warfare (22) |
//! | objective ([`XO`] = 10) | threshold, bought, the absolute gap per seat (4), "gap <= 1" per seat (4) |
//! | global ([`XG`] = 8) | stage-I and stage-II objectives revealed, seats passed, the best rival's VP, the actor's VP gap to it, who holds Warfare and whether it is spent (3) |

use ti4_engine_core::generated::{LeaderType, System, Unit};
use ti4_engine_core::query::fleet;
use ti4_engine_core::seen::{SeatView, Seen};
use ti4_engine_core::state::{LeaderStatus, ObjectiveRef};

use crate::encode::{Frame, Progress, Sink, SEATS};

/// Columns of one production-potential block (a dry run of one production window).
pub const PPB: usize = 11;

/// Version-3 columns appended to a system token.
pub const XS: usize = 50 + PPB;
/// Version-3 columns appended to a seat token.
pub const XP: usize = 27 + 2 * PPB;
/// Version-3 columns appended to an objective token.
pub const XO: usize = 10;
/// Version-3 columns appended to the global token.
pub const XG: usize = 5 + 3;

/// What the version-3 columns need from the whole map, computed once per record.
#[derive(Debug, Clone, Default)]
pub struct V3Frame {
    /// `[rival block - 1][slot]`: how many of that rival's ships stand within two hops of the system (a distance proxy of the rival's reach;
    /// `Seen::movable_counts` per rival would be exact but costs about 50 us per rival).
    pub rival_moves: Vec<Vec<u16>>,
    /// `[Mecatol, own planet, free planet, rival planet][slot]`: the hop distance to the nearest such system (255: none).
    pub near: [Vec<u8>; 4],
    /// Per slot: the revealed objectives whose fixed requirement includes the system.
    pub serves: Vec<u8>,
    /// Per seat block: `(ready resources, ready influence, trade goods)`, what a production window can pay with.
    pub money: [(u32, u32, u32); SEATS],
}

impl V3Frame {
    #[must_use]
    pub fn new(seen: &Seen<'_>, f: &Frame) -> Self {
        let n = f.systems.len();
        // Ships per seat block per slot, then the rivals' ships within two hops.
        let mut at = vec![[0u16; SEATS]; n];
        for (slot, system) in f.systems.iter().enumerate() {
            for p in seen.system(*system).units() {
                let kind = p.kind();
                if let Some(r) = f.rel(p.owner()).filter(|_| !fleet::is_ground_force(kind) && !kind.data().structure) {
                    at[slot][r] += 1;
                }
            }
        }
        let rival_moves: Vec<Vec<u16>> = (1..SEATS)
            .map(|r| {
                (0..n)
                    .map(|slot| {
                        let row = f.dist.get(slot);
                        (0..n).filter(|t| row.and_then(|d| d.get(*t)).is_some_and(|d| *d <= 2)).map(|t| at[t][r]).sum()
                    })
                    .collect()
            })
            .collect();
        let objectives_serve = seen.revealed_objectives().iter().any(|o| {
            use ti4_engine_core::generated::PublicObjective as P;
            matches!(o, ObjectiveRef::Public(P::IntimidateCouncil | P::PopulateTheOuterRim | P::ControlTheBorderlands))
        });
        let mut targets: [Vec<usize>; 4] = Default::default();
        let mut serves = Vec::with_capacity(n);
        for (slot, system) in f.systems.iter().enumerate() {
            if system.data().planets.contains(&ti4_engine_core::generated::Planet::MecatolRex) {
                targets[0].push(slot);
            }
            let view = seen.system(*system);
            let (mut own, mut free, mut rival) = (false, false, false);
            for planet in view.planets().as_slice() {
                match view.planet(*planet).control {
                    Some(c) if c == f.actor => own = true,
                    Some(_) => rival = true,
                    None => free = true,
                }
            }
            for (k, on) in [own, free, rival].into_iter().enumerate() {
                if on {
                    targets[k + 1].push(slot);
                }
            }
            serves.push(if objectives_serve { u8::try_from(seen.objectives_implicating_system(f.actor, *system).len()).unwrap_or(u8::MAX) } else { 0 });
        }
        let near = std::array::from_fn(|k| {
            (0..n)
                .map(|slot| {
                    let row = f.dist.get(slot);
                    targets[k].iter().filter_map(|t| row.and_then(|r| r.get(*t)).copied()).min().unwrap_or(u8::MAX)
                })
                .collect()
        });
        let mut money = [(0, 0, 0); SEATS];
        for (r, seat) in f.seats.iter().take(SEATS).enumerate() {
            let (mut res, mut inf) = (0, 0);
            for (_, p) in seen.controlled_planets(*seat).as_slice() {
                if seen.planet_is_ready(*p) {
                    res += u32::from(p.data().resources);
                    inf += u32::from(p.data().influence);
                }
            }
            money[r] = (res, inf, seen.seat(*seat).map_or(0, |v| v.trade_goods.max(0) as u32));
        }
        Self { rival_moves, near, serves, money }
    }
}

/// What the systems add up to per seat block, for the seat tokens.
#[derive(Debug, Clone, Default)]
pub struct Acc {
    pub ships: [u32; SEATS],
    pub ground: [u32; SEATS],
    pub hits: [f32; SEATS],
    pub hp: [f32; SEATS],
    pub prod: [f32; SEATS],
    pub docks: [u32; SEATS],
    pub prod_best: [f32; SEATS],
    /// The most supply-counting ships in any one system.
    pub max_supply: [u32; SEATS],
    /// The production of the seat's home system.
    pub home_prod: [f32; SEATS],
}

/// A dry run of one production window (no engine call): the rule bot's preferred build as a closed form over a small cost table.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Window {
    pub slots: u32,
    pub free: u32,
    pub ground: u32,
    pub small: u32,
    pub capital: u32,
    pub spent: u32,
    pub hits: f32,
    pub hp: f32,
}

/// `(price in resources, slots used, units, class 0 ground / 1 small ship / 2 capital, hits, hp, worth)` of the buys the rule bot ranks:
/// an infantry pair, a mech, a destroyer, a cruiser, a carrier, a dreadnought (worth: its `BASE` table, ground forces x1.6).
const BUYS: [(u32, u32, u32, u8, f32, f32, f32); 6] = [
    (1, 2, 2, 0, 0.6, 2.0, 3.2),
    (2, 1, 1, 0, 0.5, 2.0, 5.6),
    (1, 1, 1, 1, 0.2, 1.0, 1.5),
    (2, 1, 1, 1, 0.4, 1.0, 2.0),
    (3, 1, 1, 2, 0.2, 1.0, 3.5),
    (4, 1, 1, 2, 0.6, 2.0, 4.0),
];

/// The window `slots` production slots and `money` resources (planets and trade goods) give: the best `worth / price` buy first
/// (`worth / slots` once the money is 6 or more: the rule bot's rich rule), ground forces worth 0.4x after four of them.
#[must_use]
pub fn dry_run(slots: u32, money: u32) -> Window {
    let mut w = Window { slots, free: slots, ..Window::default() };
    let rich = money >= 6;
    let mut left = money;
    while w.free > 0 {
        let mut best: Option<(usize, f32)> = None;
        for (i, b) in BUYS.iter().enumerate() {
            if b.0 > left || b.1 > w.free {
                continue;
            }
            let worth = if b.3 == 0 && w.ground >= 4 { b.6 * 0.4 } else { b.6 };
            let score = worth / if rich { b.1 as f32 } else { b.0 as f32 };
            if best.is_none_or(|(_, s)| score > s) {
                best = Some((i, score));
            }
        }
        let Some((i, _)) = best else { break };
        let b = BUYS[i];
        left -= b.0;
        w.free -= b.1;
        w.spent += b.0;
        w.hits += b.4;
        w.hp += b.5;
        match b.3 {
            0 => w.ground += b.2,
            1 => w.small += b.2,
            _ => w.capital += b.2,
        }
    }
    w
}

/// The [`PPB`] columns of a window `slots` slots and the money `(ready resources, ready influence, trade goods)` give (zeros without slots).
fn window_cols(s: &mut impl Sink, name: &str, slots: u32, (res, inf, tg): (u32, u32, u32)) {
    let w = if slots > 0 { dry_run(slots, res + tg) } else { Window::default() };
    let res_spent = w.spent.min(res);
    let tg_spent = w.spent - res_spent;
    let inf_lost = if res > 0 { inf as f32 * res_spent as f32 / res as f32 } else { 0.0 };
    let left = if slots > 0 { (res + tg - w.spent) as f32 } else { 0.0 };
    s.put(slots as f32 / 8.0, &|| format!("{name}_slots"));
    s.put(w.free as f32 / 8.0, &|| format!("{name}_slots_free"));
    s.put(w.ground as f32 / 4.0, &|| format!("{name}_ground"));
    s.put(w.small as f32 / 4.0, &|| format!("{name}_small_ships"));
    s.put(w.capital as f32 / 4.0, &|| format!("{name}_capital_ships"));
    s.put(res_spent as f32 / 10.0, &|| format!("{name}_resources_spent"));
    s.put(tg_spent as f32 / 10.0, &|| format!("{name}_goods_spent"));
    s.put(inf_lost / 10.0, &|| format!("{name}_influence_lost"));
    s.put(left / 15.0, &|| format!("{name}_money_left"));
    s.put(w.hits / 6.0, &|| format!("{name}_hits_added"));
    s.put(w.hp / 8.0, &|| format!("{name}_hp_added"));
}

fn soft(x: f32, cap: f32) -> f32 {
    x.ln_1p() / cap.ln_1p()
}

fn dist(d: u8) -> f32 {
    if d == u8::MAX { 1.0 } else { f32::from(d.min(8)) / 8.0 }
}

/// Expected hits of one round of the unit's combat dice.
fn hits_of(u: Unit) -> f32 {
    u.data().combat.map_or(0.0, |r| if r.hits_on == 0 { 0.0 } else { f32::from(r.dice) * f32::from(11u8.saturating_sub(r.hits_on)) / 10.0 })
}

/// Expected hits of one round of the unit's space cannon.
fn cannon_of(u: Unit) -> f32 {
    u.data().space_cannon.map_or(0.0, |r| if r.hits_on == 0 { 0.0 } else { f32::from(r.dice) * f32::from(11u8.saturating_sub(r.hits_on)) / 10.0 })
}

/// `ln` of the Lanchester-style strength ratio `(hits * hp)` of the actor over the strongest rival, in `[-1, 1]`; 0 when nobody is there.
fn lanchester(hits: &[f32; SEATS], hp: &[f32; SEATS]) -> f32 {
    let s = |i: usize| hits[i] * hp[i];
    let best = (1..SEATS).map(s).fold(0.0f32, f32::max);
    if s(0) <= 0.0 && best <= 0.0 {
        return 0.0;
    }
    (((s(0) + 0.25) / (best + 0.25)).ln() / 4.0).clamp(-1.0, 1.0)
}

/// The per-system columns ([`XS`]).
pub fn system_extras(s: &mut impl Sink, seen: &Seen<'_>, f: &Frame, v: &V3Frame, slot: usize, system: System, acc: &mut Acc) {
    let view = seen.system(system);
    let mut ships = [0u32; SEATS];
    let mut ground = [0u32; SEATS];
    let (mut hits, mut hp) = ([0f32; SEATS], [0f32; SEATS]);
    let (mut ghits, mut ghp) = ([0f32; SEATS], [0f32; SEATS]);
    let mut cannon = [0f32; SEATS];
    let mut prod = [0f32; SEATS];
    let (mut cap, mut used) = ([0i32; SEATS], [0i32; SEATS]);
    let mut supply = [0u32; SEATS];
    for p in view.units() {
        let Some(r) = f.rel(p.owner()) else { continue };
        let kind = p.kind();
        let d = kind.data();
        let hull = 1.0 + f32::from(u8::from(d.sustain_damage && !p.sustained()));
        if fleet::is_ground_force(kind) {
            // Carried by a ship: uses its capacity.
            used[r] += fleet::capacity_cost(kind) as i32;
            continue;
        }
        if d.structure {
            cannon[r] += cannon_of(kind);
            continue;
        }
        ships[r] += 1;
        hits[r] += hits_of(kind);
        hp[r] += hull;
        cap[r] += fleet::capacity(kind) as i32;
        if fleet::consumes_capacity(kind) {
            used[r] += fleet::capacity_cost(kind) as i32;
        }
        supply[r] += u32::from(fleet::counts_against_supply(kind));
    }
    for planet in view.planets().as_slice() {
        let pv = view.planet(*planet);
        let res = f32::from(planet.data().resources);
        for p in pv.units {
            let Some(r) = f.rel(p.owner()) else { continue };
            let kind = p.kind();
            let d = kind.data();
            if fleet::is_ground_force(kind) {
                ground[r] += 1;
                ghits[r] += hits_of(kind);
                ghp[r] += 1.0 + f32::from(u8::from(d.sustain_damage && !p.sustained()));
            }
            if d.structure {
                cannon[r] += cannon_of(kind);
                if let Some(pr) = d.production {
                    prod[r] += f32::from(pr.value) + if pr.plus_planet_resources { res } else { 0.0 };
                }
            }
        }
    }
    for r in 0..SEATS {
        acc.ships[r] += ships[r];
        acc.ground[r] += ground[r];
        acc.hits[r] += hits[r];
        acc.hp[r] += hp[r];
        acc.prod[r] += prod[r];
        acc.docks[r] += u32::from(prod[r] > 0.0);
        acc.prod_best[r] = acc.prod_best[r].max(prod[r]);
        acc.max_supply[r] = acc.max_supply[r].max(supply[r]);
        if f.homes.get(r).copied().flatten() == Some(slot) {
            acc.home_prod[r] = prod[r];
        }
    }
    // Soft-scaled counts.
    for r in 0..SEATS {
        s.put(soft(ships[r] as f32, 8.0), &|| format!("p{r}_ln_ships"));
        s.put(soft(ground[r] as f32, 8.0), &|| format!("p{r}_ln_ground"));
    }
    // Strength sums.
    for r in 0..SEATS {
        s.put(hits[r] / 6.0, &|| format!("p{r}_space_hits"));
        s.put(hp[r] / 8.0, &|| format!("p{r}_space_hp"));
        s.put(ghits[r] / 6.0, &|| format!("p{r}_ground_hits"));
        s.put(ghp[r] / 8.0, &|| format!("p{r}_ground_hp"));
    }
    s.put(lanchester(&hits, &hp), &|| "lanchester_space".into());
    s.put(lanchester(&ghits, &ghp), &|| "lanchester_ground".into());
    let rivals_cannon: f32 = cannon[1..].iter().sum();
    s.put(cannon[0] / 4.0, &|| "cannon_mine".into());
    s.put(rivals_cannon / 4.0, &|| "cannon_rivals".into());
    // The rivals' reach.
    for r in 1..SEATS {
        let n = v.rival_moves.get(r - 1).and_then(|m| m.get(slot)).copied().unwrap_or(0);
        s.put(f32::from(n) / 8.0, &|| format!("p{r}_movable"));
    }
    s.put(f32::from(v.serves.get(slot).copied().unwrap_or(0)) / 2.0, &|| "serves_objective".into());
    for (k, name) in ["mecatol", "own_planet", "free_planet", "rival_planet"].into_iter().enumerate() {
        s.put(dist(v.near[k].get(slot).copied().unwrap_or(u8::MAX)), &|| format!("hops_{name}"));
    }
    // Planet worth.
    let (mut best, mut free) = (0u32, 0u32);
    for planet in view.planets().as_slice() {
        let d = planet.data();
        let worth = u32::from(d.resources) + u32::from(d.influence);
        best = best.max(worth);
        if view.planet(*planet).control.is_none() {
            free += worth;
        }
    }
    s.put(best as f32 / 6.0, &|| "best_planet_worth".into());
    s.put(free as f32 / 6.0, &|| "free_worth".into());
    // Production, capacity, supply.
    for r in 0..SEATS {
        s.put(prod[r] / 8.0, &|| format!("p{r}_production"));
    }
    for r in 0..SEATS {
        s.put((cap[r] - used[r]) as f32 / 4.0, &|| format!("p{r}_capacity_free"));
    }
    for r in 0..SEATS {
        let tokens = f.seats.get(r).and_then(|seat| seen.seat(*seat)).map_or(0, |x| x.fleet_tokens.max(0) as u32);
        s.put(supply[r].saturating_sub(tokens) as f32 / 4.0, &|| format!("p{r}_supply_over"));
    }
    // Production potential: the window an activation of this system would give the actor now (zeros without production).
    window_cols(s, "pp", prod[0].round() as u32, v.money[0]);
}

/// The per-seat columns ([`XP`]).
pub fn seat_extras(s: &mut impl Sink, seen: &Seen<'_>, f: &Frame, r: usize, v: &SeatView<'_>, acc: &Acc) {
    let (mut rr, mut ri, mut er, mut ei) = (0u32, 0u32, 0u32, 0u32);
    let (mut ready, mut exhausted) = (0u32, 0u32);
    for (_, p) in seen.controlled_planets(v.seat).as_slice() {
        let d = p.data();
        if seen.planet_is_ready(*p) {
            rr += u32::from(d.resources);
            ri += u32::from(d.influence);
            ready += 1;
        } else {
            er += u32::from(d.resources);
            ei += u32::from(d.influence);
            exhausted += 1;
        }
    }
    let tg = v.trade_goods.max(0) as f32;
    s.put(rr as f32 / 10.0, &|| "ready_resources".into());
    s.put(ri as f32 / 10.0, &|| "ready_influence".into());
    s.put(er as f32 / 10.0, &|| "exhausted_resources".into());
    s.put(ei as f32 / 10.0, &|| "exhausted_influence".into());
    s.put((rr as f32 + tg) / 15.0, &|| "spendable_resources".into());
    s.put((ri as f32 + tg) / 15.0, &|| "spendable_influence".into());
    s.put(soft(tg, 20.0), &|| "ln_trade_goods".into());
    s.put(soft(acc.ships[r] as f32, 20.0), &|| "ln_ships_total".into());
    s.put(soft(acc.ground[r] as f32, 20.0), &|| "ln_ground_total".into());
    s.put(acc.hits[r] / 20.0, &|| "fleet_hits".into());
    s.put(acc.hp[r] / 20.0, &|| "fleet_hp".into());
    s.put(acc.prod[r] / 10.0, &|| "production_total".into());
    s.put(acc.docks[r] as f32 / 4.0, &|| "docks".into());
    s.put(acc.prod_best[r] / 8.0, &|| "production_best".into());
    s.put((v.fleet_tokens - acc.max_supply[r] as i32) as f32 / 8.0, &|| "supply_headroom".into());
    s.put((v.tactic_tokens + v.fleet_tokens + v.strategic_tokens) as f32 / 12.0, &|| "tokens_total".into());
    for (kind, name) in [(LeaderType::Agent, "agent"), (LeaderType::Commander, "commander"), (LeaderType::Hero, "hero")] {
        let status = v.leaders.status.iter().find(|(l, _)| l.data().kind == kind).map(|(_, st)| *st);
        let locked = matches!(status, Some(LeaderStatus::Locked));
        let available = matches!(status, Some(LeaderStatus::Readied | LeaderStatus::Unlocked));
        let spent = matches!(status, Some(LeaderStatus::Exhausted | LeaderStatus::Purged));
        s.put(f32::from(u8::from(locked)), &|| format!("{name}_locked"));
        s.put(f32::from(u8::from(available)), &|| format!("{name}_available"));
        s.put(f32::from(u8::from(spent)), &|| format!("{name}_spent"));
    }
    s.put(ready as f32 / 10.0, &|| "planets_ready".into());
    s.put(exhausted as f32 / 10.0, &|| "planets_exhausted".into());
    // Production potential: the best window across the seat's dock systems, and the home-system window of a Warfare primary or secondary.
    let money = f.v3.as_ref().map_or((0, 0, 0), |x| x.money[r]);
    window_cols(s, "pp_best", acc.prod_best[r].round() as u32, money);
    window_cols(s, "pp_warfare", acc.home_prod[r].round() as u32, money);
}

/// The per-objective columns ([`XO`]).
pub fn objective_extras(s: &mut impl Sink, o: ObjectiveRef, progress: &[Vec<Progress>]) {
    let row = |r: usize| progress.get(r).and_then(|rows| rows.iter().find(|x| x.objective == o));
    let any = (0..SEATS).find_map(row);
    s.put(any.map_or(0.0, |x| x.threshold as f32 / 10.0), &|| "threshold".into());
    s.put(f32::from(u8::from(any.is_some_and(|x| x.bought))), &|| "bought".into());
    for r in 0..SEATS {
        s.put(row(r).map_or(0.0, |x| (if x.gated { 0 } else { (x.threshold - x.have).max(0) }) as f32 / 4.0), &|| format!("gap_p{r}"));
    }
    for r in 0..SEATS {
        s.put(f32::from(u8::from(row(r).is_some_and(|x| !x.gated && !x.satisfied && x.threshold - x.have <= 1))), &|| format!("gap_le1_p{r}"));
    }
}

/// The global columns ([`XG`]).
pub fn global_extras(s: &mut impl Sink, seen: &Seen<'_>, f: &Frame) {
    let (mut one, mut two) = (0u32, 0u32);
    for o in seen.revealed_objectives() {
        if let ObjectiveRef::Public(p) = o {
            match p.data().points {
                1 => one += 1,
                2 => two += 1,
                _ => {}
            }
        }
    }
    let views: Vec<SeatView<'_>> = f.seats.iter().take(SEATS).filter_map(|seat| seen.seat(*seat)).collect();
    let passed = views.iter().filter(|v| v.passed).count();
    let mine = views.first().map_or(0, |v| v.victory_points);
    let best = views.iter().skip(1).map(|v| v.victory_points).max().unwrap_or(0);
    s.put(one as f32 / 5.0, &|| "stage1_revealed".into());
    s.put(two as f32 / 5.0, &|| "stage2_revealed".into());
    s.put(passed as f32 / 4.0, &|| "seats_passed".into());
    s.put(best as f32 / 10.0, &|| "best_rival_vp".into());
    s.put((best - mine) as f32 / 10.0, &|| "vp_gap_to_best_rival".into());
    // Warfare (initiative 6): who holds it, whether it is spent.
    let holds = |v: &SeatView<'_>| v.strategy_cards.iter().any(|c| c.data().initiative == 6);
    s.put(f32::from(u8::from(views.first().is_some_and(holds))), &|| "warfare_mine".into());
    s.put(f32::from(u8::from(views.iter().skip(1).any(holds))), &|| "warfare_rival".into());
    let spent = views.iter().any(|v| v.strategy_cards.iter().any(|c| c.data().initiative == 6 && v.exhausted_strategy_cards.contains(*c)));
    s.put(f32::from(u8::from(spent)), &|| "warfare_spent".into());
}
