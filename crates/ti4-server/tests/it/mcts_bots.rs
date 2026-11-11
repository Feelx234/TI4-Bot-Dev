//! The MCTS bot seats (`SeatController::BotMctsFast` / `BotMctsStrong`, docs/MCTS_ALPHA.md): whole four-player games against rule
//! bots through the session path (the same worker, deciders and engine as the server), the fallback to the rule bot, and the lobby's
//! refusals outside the table the net was trained on. Delay 0.

use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use ti4_content::ContentStore;
use ti4_host::maps::MapChoice;
use ti4_host::setup::{SpeakerOrder, TableSetup};
use ti4_mcts_bot::COUNTERS;
use ti4_model::id::PlayerId;
use ti4_server::session::{GameSession, SeatController, SessionConfig};

const FACTIONS: [&str; 4] = ["sol", "letnev", "xxcha", "jolnar"];

fn setup(seed: u64) -> TableSetup {
    TableSetup {
        player_count: 4,
        map: MapChoice::Template { alias: ti4_mcts_bot::MAP.to_owned() },
        strategy_cards: ti4_mcts_bot::CARD_SET.to_owned(),
        speaker_order: SpeakerOrder::Random,
        start_from: None,
        preset: None,
        starting_tech: true,
        thunders_edge: false,
        seed,
    }
}

/// The session of the table of `seed` with `controllers` at the seats and the shadow's start `shadow` (`None`: the game's own).
fn config(id: &str, seed: u64, controllers: &[SeatController], shadow: Option<u64>) -> SessionConfig {
    let content = ContentStore::embedded();
    // Ids that sort against the seat order: the shadow must follow the core's seat numbers, not the order the server lists them.
    let ids: Vec<PlayerId> = ["pd", "pc", "pb", "pa"].iter().map(|i| PlayerId::new(*i)).collect();
    let table = setup(seed);
    let chosen: Vec<Option<String>> = FACTIONS.iter().map(|f| Some((*f).to_owned())).collect();
    let drawn = ti4_host::setup::draw(&table, &chosen).expect("draw");
    let start = ti4_host::setup::create_start(content, &table, &ids, &drawn).expect("start").expect("a plain table");
    let other = shadow.map(|s| {
        ti4_host::setup::create_start(content, &setup(s), &ids, &ti4_host::setup::draw(&setup(s), &chosen).expect("draw"))
            .expect("start")
            .expect("a plain table")
    });
    let state = start.opening_state().expect("opening");
    let galaxy = start.raw_galaxy().clone();
    let tiles = ti4_host::map::build_board_tiles(content, &galaxy);
    let mut config = SessionConfig::new(id, state)
        .with_seed(table.game_seed())
        .with_player_ids(ids.clone())
        .with_galaxy(galaxy, tiles)
        .with_random_bot_delay_ms(0)
        .with_mcts_start(other.unwrap_or_else(|| start.clone()))
        .with_start(start);
    for (id, controller) in ids.into_iter().zip(controllers) {
        config = config.with_seat(id, controller.clone());
    }
    config
}

struct Played {
    decisions: usize,
    finished: bool,
    error: Option<String>,
    secs: f64,
}

fn play(id: &str, seed: u64, controllers: &[SeatController], shadow: Option<u64>) -> Played {
    let session = GameSession::start(config(id, seed, controllers, shadow));
    let started = Instant::now();
    let mut last = (0, Instant::now());
    let stalled = loop {
        let len = session.decision_log().len();
        if len != last.0 {
            last = (len, Instant::now());
        }
        if session.is_finished() || session.error().is_some() || session.current_state().round > 30 {
            break false;
        }
        if last.1.elapsed() > Duration::from_secs(120) {
            break true;
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    session.stop();
    let log = session.decision_log();
    for (index, record) in log.iter().enumerate() {
        assert!(record.offered.contains(&record.chosen), "decision {index} chose {:?} outside {:?}", record.chosen, record.offered);
    }
    assert!(!stalled, "stalled after {} decisions", log.len());
    Played { decisions: log.len(), finished: session.is_finished(), error: session.error(), secs: started.elapsed().as_secs_f64() }
}

fn table(level: SeatController, place: usize) -> Vec<SeatController> {
    let mut seats = vec![SeatController::BotSmart; 4];
    seats[place] = level;
    seats
}

#[test]
fn slow_each_level_plays_a_four_player_game_against_rule_bots_with_no_error() {
    for (name, level, place, seed) in [
        ("fast", SeatController::BotMctsFast, 0, 3_u64),
        ("strong", SeatController::BotMctsStrong, 2, 5_u64),
    ] {
        let (answered, searched, fallbacks, nanos) = (
            COUNTERS.answered.load(Ordering::Relaxed),
            COUNTERS.searched.load(Ordering::Relaxed),
            COUNTERS.fallbacks.load(Ordering::Relaxed),
            COUNTERS.nanos.load(Ordering::Relaxed),
        );
        let out = play(&format!("mcts_{name}"), seed, &table(level, place), None);
        assert!(out.error.is_none(), "{name}: {:?}", out.error);
        assert!(out.finished, "{name}: no game over by round 30");
        let searched = COUNTERS.searched.load(Ordering::Relaxed) - searched;
        let answered = COUNTERS.answered.load(Ordering::Relaxed) - answered;
        let secs = (COUNTERS.nanos.load(Ordering::Relaxed) - nanos) as f64 / 1e9;
        eprintln!(
            "{name}: {} decisions, {:.1}s, mcts seat answered {answered}, searched {searched}, {secs:.2}s in the agent ({:.3}s per searched question), max {:.2}s, fallbacks {}",
            out.decisions,
            out.secs,
            secs / searched.max(1) as f64,
            COUNTERS.max_nanos.load(Ordering::Relaxed) as f64 / 1e9,
            COUNTERS.fallbacks.load(Ordering::Relaxed) - fallbacks,
        );
        assert!(searched > 20, "{name}: the seat searched only {searched} questions");
        assert_eq!(COUNTERS.fallbacks.load(Ordering::Relaxed), fallbacks, "{name}: the seat fell back to the rule bot");
    }
}

#[test]
fn slow_a_seat_whose_shadow_cannot_follow_the_game_plays_the_rule_bot_and_the_game_finishes() {
    // The shadow starts from another table (seed 9, the game is seed 4): the first answer it is fed is not what it waits for.
    let fallbacks = COUNTERS.fallbacks.load(Ordering::Relaxed);
    let out = play("mcts_desync", 4, &table(SeatController::BotMctsFast, 1), Some(9));
    assert!(out.error.is_none(), "{:?}", out.error);
    assert!(out.finished);
    assert!(COUNTERS.fallbacks.load(Ordering::Relaxed) > fallbacks, "the fallback was not counted");
}

#[test]
fn slow_a_seat_with_no_start_plays_the_rule_bot() {
    let content = ContentStore::embedded();
    let _ = content;
    let mut cfg = config("mcts_nostart", 6, &table(SeatController::BotMctsStrong, 3), None);
    cfg.mcts_start = None;
    let session = GameSession::start(cfg);
    let begun = Instant::now();
    while !session.is_finished() && session.error().is_none() && begun.elapsed() < Duration::from_secs(120) {
        std::thread::sleep(Duration::from_millis(20));
    }
    session.stop();
    assert!(session.error().is_none(), "{:?}", session.error());
    assert!(session.is_finished());
}

#[test]
fn the_table_problem_names_what_is_outside_the_training() {
    let ok: Vec<String> = FACTIONS.iter().map(|f| (*f).to_owned()).collect();
    let map = Some(ti4_mcts_bot::MAP);
    assert_eq!(ti4_mcts_bot::table_problem(4, map, "pok", &ok, false), None);
    assert!(ti4_mcts_bot::table_problem(3, map, "pok", &ok, false).unwrap().contains("four players"));
    assert!(ti4_mcts_bot::table_problem(6, map, "pok", &ok, false).unwrap().contains("four players"));
    assert!(ti4_mcts_bot::table_problem(4, None, "pok", &ok, false).unwrap().contains("Learn to Play"));
    assert!(ti4_mcts_bot::table_problem(4, Some("4pOuterRim"), "pok", &ok, false).unwrap().contains("Learn to Play"));
    assert!(ti4_mcts_bot::table_problem(4, map, "te", &ok, false).unwrap().contains("strategy cards"));
    assert!(ti4_mcts_bot::table_problem(4, map, "pok", &ok, true).unwrap().contains("Thunder"));
    let other: Vec<String> = ["sol", "letnev", "xxcha", "hacan"].iter().map(|f| (*f).to_owned()).collect();
    assert!(ti4_mcts_bot::table_problem(4, map, "pok", &other, false).unwrap().contains("Jol-Nar"));
}
