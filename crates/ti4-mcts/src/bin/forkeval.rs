//! Throwaway: fork a game at decision --at (1-based, the playlog numbering), force option --force for arm B, original answer for arm A,
//! K paired continuations (chance reseeded by salt 1..=K, same salts both arms). One JSON line per continuation.
use std::cell::RefCell;
use std::rc::Rc;

use serde_json::{Value, json};
use ti4_engine_core::choice::Choice;
use ti4_engine_search::agent::{Decision, SeatAgent};
use ti4_engine_search::driver::{Limits, Record, replay};
use ti4_engine_search::Position;
use ti4_engine_search::{mcts_spec, start};
use ti4_mcts::seats::{NetCache, SeatSpec, bot_version_from_args, play_from, play_table_wrapped};

struct Wrap {
    seat: u8,
    inner: Box<dyn SeatAgent>,
    tape: Rc<RefCell<Vec<(u8, Decision)>>>,
}

impl SeatAgent for Wrap {
    fn decide(&mut self, pos: &Position, choice: &Choice) -> Result<Decision, String> {
        let _ = pos.rendered();
        let d = self.inner.decide(pos, choice)?;
        self.tape.borrow_mut().push((self.seat, d.clone()));
        Ok(d)
    }
    fn observe(&mut self, pos: &Position, applied: &ti4_engine_search::agent::Applied) {
        self.inner.observe(pos, applied);
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let get = |f: &str| args.iter().position(|a| a == f).and_then(|i| args.get(i + 1)).cloned();
    let fail = |e: String| -> ! {
        eprintln!("{e}");
        std::process::exit(2)
    };
    let _ = bot_version_from_args(&args).unwrap_or_else(|e| fail(e));
    let seed: u64 = get("--seed").and_then(|v| v.parse().ok()).unwrap_or_else(|| fail("--seed".into()));
    let at: usize = get("--at").and_then(|v| v.parse().ok()).unwrap_or_else(|| fail("--at".into()));
    let force: Option<usize> = get("--force").and_then(|v| v.parse().ok());
    let k: u64 = get("--k").and_then(|v| v.parse().ok()).unwrap_or(16);
    let max_rounds = get("--max-rounds").and_then(|v| v.parse().ok()).unwrap_or(12);
    let mut nets = NetCache::default();
    let specs: Vec<SeatSpec> = get("--seats")
        .unwrap_or_else(|| fail("--seats".into()))
        .split(';')
        .map(|s| SeatSpec::parse(s, &mut nets).unwrap_or_else(|e| fail(e)))
        .collect();
    let limits = Limits { max_steps: 20_000, max_rounds };
    let tape: Rc<RefCell<Vec<(u8, Decision)>>> = Rc::default();
    let t2 = tape.clone();
    let g = play_table_wrapped(seed, &specs, limits, move |seat, inner| Box::new(Wrap { seat, inner, tape: t2.clone() }) as Box<dyn SeatAgent>)
        .unwrap_or_else(|e| fail(e));
    eprintln!("original: factions {:?} vp {:?} round {} decisions {}", g.factions, g.outcome.vp, g.outcome.round, g.decisions);
    let tape = tape.borrow().clone();
    if at == 0 || at > tape.len() {
        fail(format!("--at {at} out of 1..={}", tape.len()));
    }
    let mut pos = start(&mcts_spec(seed)).unwrap_or_else(|e| fail(e));
    let recs: Vec<Record> = tape[..at - 1].iter().map(|(s, d)| Record { seat: *s, answer: d.answer.clone() }).collect();
    replay(&mut pos, &recs).unwrap_or_else(|e| fail(e));
    let rendered = pos.rendered().and_then(|r| serde_json::to_value(&r).ok()).unwrap_or(Value::Null);
    eprintln!("at decision {at}: seat {} prompt {}", tape[at - 1].0, rendered.get("prompt").unwrap_or(&Value::Null));
    if let Some(o) = rendered.get("options").and_then(Value::as_array) {
        for (i, x) in o.iter().enumerate() {
            eprintln!("  [{i}] {}", x.get("label").and_then(Value::as_str).unwrap_or(""));
        }
    }
    let sol = g.factions.iter().position(|f| f == "sol").unwrap_or(0);
    for salt in 1..=k {
        let arms: Vec<(&str, Option<usize>)> = if force.is_some() { vec![("A", None), ("B", force)] } else { vec![("A", None)] };
        for (arm, f) in arms {
            let mut p = pos.fork();
            p.reseed_chance(salt);
            let r = match f {
                None => p.apply(tape[at - 1].1.clone()),
                Some(i) => p.answer_index(i),
            };
            if let Err(e) = r {
                println!("{}", json!({"salt": salt, "arm": arm, "error": e.to_string()}));
                continue;
            }
            let (o, err) = play_from(&mut p, seed, &specs, limits, salt);
            let mine = o.vp.get(sol).copied().unwrap_or(0);
            let rank = 1 + o.vp.iter().filter(|v| **v > mine).count();
            println!("{}", json!({"salt": salt, "arm": arm, "vp": o.vp, "sol": sol, "sol_vp": mine, "rank": rank, "winner": o.winner, "finished": o.finished, "round": o.round, "error": err}));
        }
    }
}
