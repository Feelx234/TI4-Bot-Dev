//! The home gate (`docs/MCTS_HOMEGATE.md`): a seat that does not control every planet of its home system (61.16) has its objective
//! progress, satisfied and gap columns zeroed; a seat that holds its home, and a gate that is off, change nothing.

use ti4_engine_core::choice::Choice;
use ti4_engine_core::seen::Seen;
use ti4_engine_core::state::CoreState;
use ti4_engine_core::Seat;
use ti4_mcts_features::encode::{self, Encoded, Encoder, FO, MAX_OBJ};
use ti4_mcts_lab::{rule_bot, start, Asked, Decide, Table};

struct Catch<F: Fn(&Asked<'_>) -> bool> {
    want: F,
    got: Option<(CoreState, Choice)>,
}

impl<F: Fn(&Asked<'_>) -> bool> Decide for Catch<F> {
    fn decide(&mut self, t: &Table, a: &Asked<'_>) -> Result<usize, String> {
        if self.got.is_none() && (self.want)(a) {
            self.got = Some((a.at.clone(), a.choice.clone()));
            return Err("caught".to_owned());
        }
        Ok(rule_bot(t, a).0)
    }
}

fn position(seed: u64, want: impl Fn(&Asked<'_>) -> bool) -> Option<(Table, CoreState, Choice)> {
    let (t, mut pos) = start(&ti4_mcts_lab::spec(seed)).expect("the table builds");
    let mut c = Catch { want, got: None };
    let _ = ti4_mcts_lab::play(&t, &mut pos, &mut c, 6000, 12, |_, _| {});
    c.got.map(|(core, choice)| (t, core, choice))
}

fn enc(t: &Table, core: &CoreState, choice: &Choice, gate: bool) -> Encoded {
    let seen = Seen::new(core, t.kernel, choice.actor);
    let mut e = Encoded::default();
    Encoder::with_version(3).with_home_gate(gate).encode_into(&seen, choice, &mut e);
    e
}

/// The columns of the objective block named `progress_pR`, `satisfied_pR`, `gap_pR`, `gap_le1_pR` for block seat R, over all slots.
fn gated_cols(t: &Table, core: &CoreState, choice: &Choice, e: &Encoded, r: usize) -> Vec<f32> {
    let seen = Seen::new(core, t.kernel, choice.actor);
    let names = &encode::column_names(&seen, choice)[2];
    let mut out = Vec::new();
    for slot in 0..MAX_OBJ {
        for (c, n) in names.iter().enumerate() {
            if [format!("progress_p{r}"), format!("satisfied_p{r}"), format!("gap_p{r}"), format!("gap_le1_p{r}")].contains(n) {
                out.push(e.obj[slot * FO + c]);
            }
        }
    }
    out
}

fn home_of(core: &CoreState, seat: Seat) -> Vec<ti4_engine_core::generated::Planet> {
    core.players().by_seat(seat).map(|p| p.home_planets.as_slice().to_vec()).unwrap_or_default()
}

/// A mid-game position (round 3, an activation question) whose actor has `n_home` home planets, from the first seed that has one.
fn find(n_home: impl Fn(usize) -> bool) -> (Table, CoreState, Choice) {
    for seed in 1..60 {
        if let Some(p) = position(seed, |a| a.at.meta().round >= 3 && a.choice.opts.len() >= 2 && n_home(home_of(a.at, a.choice.actor).len())) {
            return p;
        }
    }
    panic!("no such position");
}

fn lose(core: &CoreState, seat: Seat, which: usize) -> CoreState {
    let mut c = core.clone();
    let rival = Seat(if seat.0 == 0 { 1 } else { 0 });
    let p = home_of(core, seat)[which];
    c.board_mut().planet_mut(p).control = Some(rival);
    c
}

fn check(t: &Table, core: &CoreState, choice: &Choice, which: usize) {
    let seat = choice.actor;
    let held_gate = enc(t, core, choice, true);
    let held_off = enc(t, core, choice, false);
    assert_eq!(held_gate, held_off, "a seat that holds its home is unchanged");
    let lost = lose(core, seat, which);
    let off = enc(t, &lost, choice, false);
    let on = enc(t, &lost, choice, true);
    let seen = Seen::new(&lost, t.kernel, seat);
    assert!(seen.home_bars_scoring(seat), "the home is lost");
    let before = gated_cols(t, &lost, choice, &off, 0);
    assert!(before.iter().any(|x| *x != 0.0), "the ungated encoding shows progress, so the test means something");
    assert!(gated_cols(t, &lost, choice, &on, 0).iter().all(|x| *x == 0.0), "the gated seat's progress/satisfied/gap read 0");
    // The rivals' columns are untouched (their homes are held).
    for r in 1..4 {
        assert_eq!(gated_cols(t, &lost, choice, &off, r), gated_cols(t, &lost, choice, &on, r), "rival block {r}");
    }
}

#[test]
fn a_lost_home_zeroes_the_seats_objective_progress() {
    let (t, core, choice) = find(|n| n >= 1);
    check(&t, &core, &choice, 0);
}

#[test]
fn a_home_of_several_planets_is_lost_with_any_one() {
    let (t, core, choice) = find(|n| n >= 2);
    let n = home_of(&core, choice.actor).len();
    for which in 0..n {
        check(&t, &core, &choice, which);
    }
}
