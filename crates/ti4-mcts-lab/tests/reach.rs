//! Feature version 4, the reach of all four seats (`docs/MCTS_REACH_FEATURES.md`): a version-4 record starts with the version-3 record of the
//! same state; the columns equal the engine's own `Seen::movable_into` of every seat (move value, blockade, rifts, anomalies are the engine's);
//! a rival fleet in reach of the home, out of reach, blocked; the retake columns when a home planet is lost.

use ti4_engine_core::choice::Choice;
use ti4_engine_core::generated::{Planet, System, Unit};
use ti4_engine_core::seen::Seen;
use ti4_engine_core::state::{CoreState, Piece};
use ti4_engine_core::Seat;
use ti4_mcts_features::encode::{self, Encoded, Encoder, Frame, FG, FO, FP, FS, FG_V4, FP_V4, FS_V4, FP_V5, FS_V5, MAX_OBJ, MAX_SYS, SEATS};
use ti4_mcts_lab::{rule_bot, start, Asked, Decide, Table};

struct All(Vec<(CoreState, Choice)>);

impl Decide for All {
    fn decide(&mut self, t: &Table, a: &Asked<'_>) -> Result<usize, String> {
        if a.choice.opts.len() >= 2 {
            self.0.push((a.at.clone(), a.choice.clone()));
        }
        Ok(rule_bot(t, a).0)
    }
}

fn game(seed: u64) -> (Table, Vec<(CoreState, Choice)>) {
    let (t, mut pos) = start(&ti4_mcts_lab::spec(seed)).expect("the table builds");
    let mut all = All(Vec::new());
    let _ = ti4_mcts_lab::play(&t, &mut pos, &mut all, 6000, 12, |_, _| {});
    (t, all.0)
}

fn names(t: &Table, core: &CoreState, choice: &Choice) -> [Vec<String>; 5] {
    encode::column_names_v(&Seen::new(core, t.kernel, choice.actor), choice, 4)
}

fn names5(t: &Table, core: &CoreState, choice: &Choice) -> [Vec<String>; 5] {
    encode::column_names_v(&Seen::new(core, t.kernel, choice.actor), choice, 5)
}

fn enc5(t: &Table, core: &CoreState, choice: &Choice) -> Encoded {
    Encoder::with_version(5).encode(&Seen::new(core, t.kernel, choice.actor), choice)
}

fn col(names: &[String], n: &str) -> usize {
    names.iter().position(|x| x == n).unwrap_or_else(|| panic!("no column {n}"))
}

fn enc4(t: &Table, core: &CoreState, choice: &Choice) -> Encoded {
    let seen = Seen::new(core, t.kernel, choice.actor);
    Encoder::with_version(4).encode(&seen, choice)
}

fn soft(x: f32, cap: f32) -> f32 {
    x.ln_1p() / cap.ln_1p()
}

#[test]
fn version_4_extends_version_3_and_the_encoders_agree() {
    let (t, all) = game(11);
    assert!(all.len() > 50);
    let (mut c4, mut c5) = (Encoder::with_version(4), Encoder::with_version(5));
    for (i, (core, choice)) in all.iter().enumerate().step_by(5) {
        let seen = Seen::new(core, t.kernel, choice.actor);
        let (e3, e4) = (encode::encode_v(&seen, choice, 3), encode::encode_v(&seen, choice, 4));
        assert_eq!(e4.sys, e3.sys, "the lite variant has no system columns {i}");
        let e5 = encode::encode_v(&seen, choice, 5);
        assert_eq!(e5.sys.len(), MAX_SYS * FS_V5);
        assert_eq!(e5.seat.len(), SEATS * FP_V5);
        let cut = |v4: &[f32], w4: usize, w3: usize, n: usize| -> Vec<f32> { (0..n).flat_map(|k| v4[k * w4..k * w4 + w3].to_vec()).collect() };
        assert_eq!(cut(&e5.sys, FS_V5, FS, MAX_SYS), e3.sys, "sys v5 {i}");
        assert_eq!(cut(&e5.seat, FP_V5, FP, SEATS), e3.seat, "seat v5 {i}");
        // The seat summaries of the two variants agree on their shared 13 columns.
        let lite = ti4_mcts_features::v4::XP_LITE;
        for k in 0..SEATS {
            assert_eq!(e4.seat[k * FP_V4 + FP..(k + 1) * FP_V4], e5.seat[k * FP_V5 + FP..k * FP_V5 + FP + lite], "lite = full prefix {i}");
        }
        assert_eq!(cut(&e4.seat, FP_V4, FP, SEATS), e3.seat, "seat {i}");
        assert_eq!(e4.obj, e3.obj, "obj {i}");
        assert_eq!(e4.glob[..FG], e3.glob[..], "glob {i}");
        assert_eq!(e4.glob[FG], 1.0, "the presence flag");
        assert_eq!(e4.obj.len(), MAX_OBJ * FO);
        assert_eq!(e4.glob.len(), FG_V4);
        assert_eq!((&e4.opt, &e4.mask, &e4.sys_id, &e4.adj), (&e3.opt, &e3.mask, &e3.sys_id, &e3.adj), "rest {i}");
        assert_eq!(c4.encode(&seen, choice), e4, "cached v4 {i}");
        assert_eq!(c5.encode(&seen, choice), e5, "cached v5 {i}");
        assert!(e4.sys.iter().chain(&e4.seat).chain(&e4.glob).all(|x| x.is_finite() && x.abs() < 64.0), "finite and bounded {i}");
        // Empty slots pad to the version-4 width.
        assert_eq!(e4.seat.len(), SEATS * FP_V4);
    }
}

/// Every system column `pR_reach_ships` is `ln(1+n)` of the engine's own count for the seat of block R.
#[test]
fn the_reach_columns_are_the_engines_own_answer_for_every_seat() {
    let (t, all) = game(7);
    let mut checked = 0;
    for (core, choice) in all.iter().step_by(40) {
        let seen = Seen::new(core, t.kernel, choice.actor);
        let f = Frame::new_v(&seen, choice.actor, 5);
        let e = enc5(&t, core, choice);
        let n = names5(&t, core, choice);
        for r in 0..SEATS {
            let c = col(&n[0], &format!("p{r}_reach_ships"));
            for (slot, sys) in f.systems.iter().enumerate() {
                let engine = seen.movable_into(f.seats[r], *sys).len() as f32;
                assert!((e.sys[slot * FS_V5 + c] - soft(engine, 8.0)).abs() < 1e-6, "seat block {r}, slot {slot}");
                checked += 1;
            }
        }
    }
    assert!(checked > 500);
}

fn home_slot(f: &Frame, r: usize) -> usize {
    f.homes[r].expect("a home")
}

/// A mid-game position, with every ship of the rival block 1 removed, the home slot of the actor and its slot distances.
fn quiet_position() -> (Table, CoreState, Choice) {
    for seed in 1..40 {
        let (t, all) = game(seed);
        if let Some((core, choice)) = all.into_iter().find(|(c, ch)| c.meta().round >= 3 && ch.opts.len() >= 2) {
            return (t, core, choice);
        }
    }
    panic!("no position");
}

fn strip_ships(core: &CoreState, f: &Frame, seat: Seat) -> CoreState {
    let mut c = core.clone();
    for sys in &f.systems {
        let keep: Vec<Piece> = c.board().sys(*sys).units.as_slice().iter().copied().filter(|p| p.owner() != seat).collect();
        let cell = c.board_mut().sys_mut(*sys);
        cell.units.clear();
        for p in keep {
            cell.units.push(p);
        }
    }
    c
}

fn put(core: &CoreState, sys: System, kind: Unit, seat: Seat) -> CoreState {
    let mut c = core.clone();
    c.board_mut().sys_mut(sys).units.push(Piece::new(kind, seat));
    c
}

fn threat(t: &Table, core: &CoreState, choice: &Choice) -> (f32, f32) {
    let e = enc4(t, core, choice);
    let n = names(t, core, choice);
    let b = col(&n[1], "home_threat_ships");
    let s = col(&n[1], "home_threat_sum");
    (e.seat[b], e.seat[s])
}

#[test]
fn a_rival_ship_in_reach_of_my_home_is_a_threat_out_of_reach_it_is_not() {
    let (t, core, choice) = quiet_position();
    let seen = Seen::new(&core, t.kernel, choice.actor);
    let f = Frame::new_v(&seen, choice.actor, 4);
    let home = home_slot(&f, 0);
    let rival = f.seats[1];
    let bare = strip_ships(&core, &f, rival);
    let (n0, s0) = threat(&t, &bare, &choice);
    assert_eq!((n0, s0), (0.0, 0.0), "a rival without ships is no threat (the other two rivals may still reach: they keep theirs)");
    // The other rivals still have ships; strip them too so the column isolates block 1.
    let mut alone = bare;
    for q in 2..SEATS {
        alone = strip_ships(&alone, &f, f.seats[q]);
    }
    let (n0, s0) = threat(&t, &alone, &choice);
    assert_eq!((n0, s0), (0.0, 0.0), "no rival ships on the board, no threat");
    // A destroyer (move 2) next to the home, and one farther than two hops (printed move 2, no boost).
    let near = (0..f.systems.len()).find(|s| f.dist[home][*s] == 1 && f.systems[*s].data().planets.is_empty() || (f.dist[home][*s] == 1 && *s != home)).expect("a neighbour");
    let far = (0..f.systems.len()).find(|s| f.dist[home][*s] >= 5 && f.dist[home][*s] != u8::MAX).expect("a far system");
    let with_near = put(&alone, f.systems[near], Unit::DestroyerI, rival);
    let (n1, s1) = threat(&t, &with_near, &choice);
    assert!(n1 > 0.0 && s1 > 0.0, "a destroyer next door reaches the home");
    let seen2 = Seen::new(&with_near, t.kernel, choice.actor);
    assert_eq!(seen2.movable_into(rival, f.systems[home]).len(), 1, "the engine agrees");
    let with_far = put(&alone, f.systems[far], Unit::DestroyerI, rival);
    let (n2, s2) = threat(&t, &with_far, &choice);
    assert_eq!((n2, s2), (0.0, 0.0), "out of reach by move value: no reach, so no threat");
    let seen3 = Seen::new(&with_far, t.kernel, choice.actor);
    assert!(seen3.movable_into(rival, f.systems[home]).is_empty());
    // A stronger fleet is a larger threat.
    let more = put(&put(&with_near, f.systems[near], Unit::CruiserII, rival), f.systems[near], Unit::DestroyerII, rival);
    let (n3, s3) = threat(&t, &more, &choice);
    assert!(n3 >= n1 && s3 > s1);
}

#[test]
fn a_blockade_of_the_corridor_removes_the_threat() {
    let (t, core, choice) = quiet_position();
    let seen = Seen::new(&core, t.kernel, choice.actor);
    let f = Frame::new_v(&seen, choice.actor, 4);
    let home = home_slot(&f, 0);
    let rival = f.seats[1];
    let mut alone = strip_ships(&core, &f, rival);
    for q in 2..SEATS {
        alone = strip_ships(&alone, &f, f.seats[q]);
    }
    // A system two hops from home with a single common neighbour: block that neighbour with my own ship and the engine (and so the column)
    // must say the route through it is closed, if no other route exists.
    let me = choice.actor;
    for origin in (0..f.systems.len()).filter(|s| f.dist[home][*s] == 2) {
        let mids: Vec<usize> = (0..f.systems.len()).filter(|m| f.dist[home][*m] == 1 && f.dist[*m][origin] == 1).collect();
        if mids.is_empty() {
            continue;
        }
        let open = put(&alone, f.systems[origin], Unit::DestroyerI, rival);
        let engine_open = Seen::new(&open, t.kernel, me).movable_into(rival, f.systems[home]).len();
        if engine_open == 0 {
            continue;
        }
        let mut blocked = open.clone();
        for m in &mids {
            blocked = put(&blocked, f.systems[*m], Unit::DestroyerI, me);
        }
        let engine_blocked = Seen::new(&blocked, t.kernel, me).movable_into(rival, f.systems[home]).len();
        if engine_blocked != 0 {
            continue; // another route (a wormhole, a third path): not the case we test
        }
        let (n_open, _) = threat(&t, &open, &choice);
        let (n_blocked, s_blocked) = threat(&t, &blocked, &choice);
        assert!(n_open > 0.0, "the open corridor is a threat");
        assert_eq!((n_blocked, s_blocked), (0.0, 0.0), "the blockade closes it");
        return;
    }
    panic!("no two-hop corridor with a single closable route found");
}

#[test]
fn my_reach_into_an_enemy_held_home_is_the_retake_feasibility() {
    let (t, core, choice) = quiet_position();
    let me = choice.actor;
    let seen = Seen::new(&core, t.kernel, me);
    let f = Frame::new_v(&seen, me, 4);
    let home = home_slot(&f, 0);
    let n = names(&t, &core, &choice);
    let at = |e: &Encoded, name: &str| e.seat[col(&n[1], name)];
    let held = enc4(&t, &core, &choice);
    assert_eq!((at(&held, "home_planets_not_held"), at(&held, "retake_strength"), at(&held, "retake_margin")), (0.0, 0.0, 0.0), "a held home has no retake columns");
    // The rival takes the first home planet.
    let planet: Planet = *core.players().by_seat(me).expect("player").home_planets.as_slice().first().expect("a home planet");
    let mut lost = core.clone();
    lost.board_mut().planet_mut(planet).control = Some(f.seats[1]);
    // My ships: keep only one dreadnought next to the home.
    let mut mine = strip_ships(&lost, &f, me);
    let near = (0..f.systems.len()).find(|s| f.dist[home][*s] == 1).expect("a neighbour");
    let e0 = enc4(&t, &mine, &choice);
    assert!(at(&e0, "home_planets_not_held") > 0.0);
    assert_eq!(at(&e0, "retake_strength"), 0.0, "no ship in reach: nothing to retake with");
    mine = put(&mine, f.systems[near], Unit::DreadnoughtI, me);
    let e1 = enc4(&t, &mine, &choice);
    let engine = Seen::new(&mine, t.kernel, me).movable_into(me, f.systems[home]).len();
    assert_eq!(engine, 1);
    assert!(at(&e1, "retake_strength") > 0.0, "the dreadnought next door can reach the lost home");
}

#[test]
fn the_flag_off_default_is_version_3() {
    let (t, all) = game(3);
    let (core, choice) = &all[all.len() / 2];
    let seen = Seen::new(core, t.kernel, choice.actor);
    assert_eq!(encode::default_version(), 3);
    assert_eq!(encode::Encoder::default().encode(&seen, choice), encode::encode_v(&seen, choice, 3));
    assert_eq!(encode::Layout::of(4).map(|l| (l.fs, l.fp, l.fg)), Some((FS_V4, FP_V4, FG_V4)));
}
