//! Rules version 37 (`RULES_DECLARE_BEFORE_SABOTAGE`, docs/MCTS_SABOTAGE.md): a played action card's player declares its targets before the
//! other seats' `ACTION_CARD_PLAYED` windows (Sabotage). An answer log of version 36 still replays byte-identically at its own version.
//!
//! * `a_rules_36_answer_log_replays_identically_at_36`: a game of the diversity v5 data (rules 36) in which target cards were played while a
//!   Sabotage window opened before their target question (fixture `fixtures/answerlogs/rv36_sabotage.jsonl`) replays to its logged end.
//! * `scan` (ignored; `TI4_SABOTAGE_LOGS=a.jsonl[,b.jsonl]`, `TI4_SABOTAGE_MAX=N`): replays logged games at their own versions and counts,
//!   per play that opened windows of `ACTION_CARD_PLAYED`, whether its target question came before or after them.

use serde_json::Value;
use ti4_engine_core::choice::{Ask, Choice};
use ti4_engine_core::state::EventKind;
use ti4_engine_search::answerlog::{self, AnswerLog};
use ti4_engine_search::{mcts_spec, start};

struct Logged {
    seed: u64,
    rules_version: u32,
    card_set: Option<String>,
    ix: Vec<u32>,
    ext: Vec<(u32, String)>,
    end: String,
}

fn parse(line: &str) -> Logged {
    let v: Value = serde_json::from_str(line).expect("json");
    Logged {
        seed: v["seed"].as_u64().expect("seed"),
        rules_version: v["rules_version"].as_u64().map_or(0, |r| u32::try_from(r).unwrap_or(0)),
        card_set: v["card_set"].as_str().map(str::to_owned),
        ix: AnswerLog::unpack(v["a"].as_str().unwrap_or_default()).expect("answers"),
        ext: v["x"].as_array().map(|a| a.iter().filter_map(|e| Some((u32::try_from(e[0].as_u64()?).ok()?, e[1].as_str()?.to_owned()))).collect()).unwrap_or_default(),
        end: v["end"].as_str().unwrap_or_default().to_owned(),
    }
}

/// A window of the play of an action card (Sabotage's slot, Instinct Training, the Watcher).
fn is_play_window(c: &Choice) -> bool {
    use ti4_engine_core::choice::reaction::Ask as R;
    matches!(&c.ask, Ask::Reaction(R::Window { event: EventKind::ActionCardPlayed, .. } | R::InstinctTraining { .. } | R::Watcher { .. }))
}

/// A question about a played card's targets (a card pick or prediction; Skilled Retreat's system; Fire Team's dice).
fn is_target(c: &Choice) -> bool {
    use ti4_engine_core::choice::combat::{Ask as C, RerollSource};
    use ti4_engine_core::choice::cards::Ask as K;
    matches!(&c.ask, Ask::Cards(K::Pick { .. } | K::Predict { .. }) | Ask::Combat(C::Withdraw { .. } | C::RerollDie { source: RerollSource::FireTeam, .. }))
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
struct Order {
    /// Groups of play windows right after a target question of another seat (the new order).
    after_target: usize,
    /// Groups of play windows right before a target question of another seat (the old order).
    before_target: usize,
    /// Groups with no target question on either side (a card without targets, or a card played inside another window).
    neither: usize,
}

/// Replay `log` at its own rules version (or `version`); the end fingerprint, the number of answers replayed and the order counts.
fn replay(log: &Logged, version: Option<u32>) -> Result<(String, usize, Order), String> {
    let mut spec = mcts_spec(log.seed);
    spec.card_set.clone_from(&log.card_set);
    spec.rules_version = Some(version.unwrap_or(log.rules_version));
    let mut pos = start(&spec)?;
    let mut asked: Vec<Choice> = Vec::new();
    let n = answerlog::replay(&mut pos, &log.ix, &log.ext, usize::MAX, |p, _| {
        if let Some(c) = p.choice() {
            asked.push(c.clone());
        }
    })?;
    let mut order = Order::default();
    let mut i = 0;
    while i < asked.len() {
        if !is_play_window(&asked[i]) {
            i += 1;
            continue;
        }
        let mut j = i;
        while j < asked.len() && is_play_window(&asked[j]) {
            j += 1;
        }
        let windows = &asked[i..j];
        let other = |c: &Choice| windows.iter().all(|w| w.actor != c.actor);
        let prev = i.checked_sub(1).map(|p| &asked[p]).filter(|c| is_target(c) && other(c));
        let next = asked.get(j).filter(|c| is_target(c) && other(c));
        match (prev, next) {
            (Some(_), _) => order.after_target += 1,
            (None, Some(t)) => {
                order.before_target += 1;
                if std::env::var("TI4_SABOTAGE_SHOW").is_ok() {
                    println!("  before: windows {:?} then {:?} by {:?}", windows.iter().map(|w| (w.actor, &w.ask)).collect::<Vec<_>>(), t.ask, t.actor);
                    for c in &asked[i.saturating_sub(4)..(j + 4).min(asked.len())] {
                        println!("    earlier: {:?} {:?}", c.actor, c.ask);
                    }
                }
            }
            (None, None) => order.neither += 1,
        }
        i = j;
    }
    Ok((answerlog::fingerprint(&pos), n, order))
}

const FIXTURE: &str = include_str!("../../../fixtures/answerlogs/rv36_sabotage.jsonl");

#[test]
fn a_rules_36_answer_log_replays_identically_at_36() {
    let mut games = 0;
    for line in FIXTURE.lines().filter(|l| !l.trim().is_empty()) {
        let log = parse(line);
        assert_eq!(log.rules_version, 36);
        let (end, n, order) = replay(&log, None).expect("replays at 36");
        assert_eq!(n, log.ix.len(), "seed {}: every answer replayed", log.seed);
        assert_eq!(end, log.end, "seed {}: the replayed game ends where the logged one did", log.seed);
        assert!(order.before_target > 0, "seed {}: the fixture has a Sabotage window before a target question (the old order): {order:?}", log.seed);
        assert_eq!(order.after_target, 0, "seed {}: no window after a target at 36: {order:?}", log.seed);
        games += 1;
    }
    assert!(games > 0);
}

/// The same log at 37 is another game: the first target card played into a Sabotage window asks in the other order, so the answers
/// no longer fit (or the game ends elsewhere). Answer logs are bound to their version.
#[test]
fn the_same_log_at_37_is_another_game() {
    let line = FIXTURE.lines().find(|l| !l.trim().is_empty()).expect("a fixture line");
    let log = parse(line);
    match replay(&log, Some(ti4_model::state::RULES_DECLARE_BEFORE_SABOTAGE)) {
        Ok((end, n, _)) => assert!(end != log.end || n != log.ix.len(), "the order changed nothing"),
        Err(_) => {}
    }
}

#[test]
#[ignore = "a scan of answer logs on disk: TI4_SABOTAGE_LOGS=a.jsonl[,b.jsonl] [TI4_SABOTAGE_MAX=N]"]
fn scan() {
    let paths = std::env::var("TI4_SABOTAGE_LOGS").expect("TI4_SABOTAGE_LOGS");
    let max: usize = std::env::var("TI4_SABOTAGE_MAX").ok().and_then(|v| v.parse().ok()).unwrap_or(usize::MAX);
    let (mut total, mut games, mut errors, mut mismatched) = (Order::default(), 0usize, 0usize, 0usize);
    'outer: for p in paths.split(',') {
        let text = std::fs::read_to_string(p).expect("read");
        for line in text.lines().filter(|l| !l.trim().is_empty()) {
            if games >= max {
                break 'outer;
            }
            let log = parse(line);
            games += 1;
            match replay(&log, None) {
                Ok((end, n, o)) => {
                    let same = log.end.is_empty() || (end == log.end && n == log.ix.len());
                    if !same {
                        mismatched += 1;
                    }
                    println!("seed {} v{} answers {n}/{} end {} order {o:?}", log.seed, log.rules_version, log.ix.len(), if same { "same" } else { "DIFFERS" });
                    total.after_target += o.after_target;
                    total.before_target += o.before_target;
                    total.neither += o.neither;
                }
                Err(e) => {
                    errors += 1;
                    println!("seed {} v{}: ERROR {e}", log.seed, log.rules_version);
                }
            }
        }
    }
    println!("games {games}, errors {errors}, end mismatches {mismatched}, window groups: {total:?}");
}
