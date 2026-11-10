//! Throwaway: play one table and write a JSONL decision log (every decision of every seat) with state snapshots.
//! playlog --seed N --seats "a;b;c;d" --out DIR [--max-rounds 12] [--bot-version 7] [--snap-seat S]
use std::cell::RefCell;
use std::io::Write as _;
use std::rc::Rc;

use serde_json::{Value, json};
use ti4_engine_core::choice::Choice;
use ti4_engine_search::agent::{Answer, Decision, SeatAgent};
use ti4_engine_search::driver::Limits;
use ti4_engine_search::Position;
use ti4_mcts::seats::{NetCache, SeatSpec, bot_version_from_args, play_table_wrapped, score};

struct Log {
    out: std::fs::File,
    n: usize,
    last_round: u32,
    snap_seat: u8,
    snaps: std::fs::File,
}

struct Wrap {
    seat: u8,
    inner: Box<dyn SeatAgent>,
    log: Rc<RefCell<Log>>,
}

impl SeatAgent for Wrap {
    fn decide(&mut self, pos: &Position, choice: &Choice) -> Result<Decision, String> {
        let rendered = pos.rendered().and_then(|r| serde_json::to_value(&r).ok()).unwrap_or(Value::Null);
        let d = self.inner.decide(pos, choice)?;
        let opts: Vec<Value> = rendered.get("options").and_then(Value::as_array).cloned().unwrap_or_default();
        let idx: Option<usize> = match &d.answer {
            Answer::Index(k) => Some(*k),
            Answer::Id(id) => opts.iter().position(|o| o.get("id").and_then(Value::as_str) == Some(id.as_str())),
            Answer::Pick(p) => (0..choice.opts.len()).find(|i| choice.pick(*i).as_ref() == Some(p)),
        };
        let mut lg = self.log.borrow_mut();
        lg.n += 1;
        let round = pos.round();
        if self.seat == lg.snap_seat || round != lg.last_round {
            if let Ok(js) = pos.materialized_json() {
                let n = lg.n;
                let _ = writeln!(lg.snaps, "{{\"n\":{n},\"round\":{round},\"state\":{js}}}");
            }
        }
        lg.last_round = round;
        let labels: Vec<String> = opts
            .iter()
            .map(|o| o.get("label").and_then(Value::as_str).filter(|s| !s.is_empty()).or_else(|| o.get("id").and_then(Value::as_str)).unwrap_or("?").to_owned())
            .collect();
        let chosen = idx.and_then(|i| labels.get(i).cloned()).unwrap_or_else(|| format!("{:?}", d.answer));
        let line = json!({"n": lg.n, "round": round, "seat": self.seat,
            "prompt": rendered.get("prompt"), "context": rendered.get("context"), "details": rendered.get("details"),
            "options": labels, "idx": idx, "chosen": chosen});
        let _ = writeln!(lg.out, "{line}");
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
    let dir = get("--out").unwrap_or_else(|| fail("--out".into()));
    let snap_seat: u8 = get("--snap-seat").and_then(|v| v.parse().ok()).unwrap_or(0);
    let max_rounds = get("--max-rounds").and_then(|v| v.parse().ok()).unwrap_or(12);
    let mut nets = NetCache::default();
    let specs: Vec<SeatSpec> = get("--seats")
        .unwrap_or_else(|| fail("--seats".into()))
        .split(';')
        .map(|s| SeatSpec::parse(s, &mut nets).unwrap_or_else(|e| fail(e)))
        .collect();
    std::fs::create_dir_all(&dir).unwrap();
    let log = Rc::new(RefCell::new(Log {
        out: std::fs::File::create(format!("{dir}/decisions.jsonl")).unwrap(),
        n: 0,
        last_round: 0,
        snap_seat,
        snaps: std::fs::File::create(format!("{dir}/snapshots.jsonl")).unwrap(),
    }));
    let l2 = log.clone();
    let g = play_table_wrapped(seed, &specs, Limits { max_steps: 20_000, max_rounds }, move |seat, inner| {
        Box::new(Wrap { seat, inner, log: l2.clone() }) as Box<dyn SeatAgent>
    })
    .unwrap_or_else(|e| fail(e));
    let (z, vp) = score(&g.outcome);
    let res = json!({"seed": seed, "factions": g.factions, "z": z, "vp": vp, "finished": g.outcome.finished, "round": g.outcome.round, "error": g.error, "secs": g.secs, "decisions": g.decisions});
    std::fs::write(format!("{dir}/result.json"), res.to_string()).unwrap();
    println!("{res}");
}
