//! Victory-point pace, command-token and influence economy over recorded games (docs/STUDY_VP_PACE.md). Read-only: it replays answer logs with
//! no agent (as `leader_usage`) and watches the core state between questions; it changes no game and writes only to stdout.
//!
//! ```text
//! vp_pace --answers LOG.jsonl[,LOG2..] [--max N] [--skip N] [--net SUBSTR] [--sims S]
//! ```
//!
//! Only games with exactly one MCTS seat and three rule seats; `--net` / `--sims` filter the MCTS seat's spec text. One JSON line per
//! game: `seed`, `round`, `vp`, `net` (the MCTS seat), `vp_rows` (`[round, phase, seat, delta, reason]` per victory-point ledger row;
//! phase of the question answered before it), `status` (per round, at the first status-phase question: per seat
//! `[scoreable stage I, scoreable stage II, scoreable status secrets, secrets in hand, scored this status so far]`, plus the revealed
//! publics `[stage I, stage II]`), `imperial` (per round: holder seat, holder controls Mecatol at the end of the action phase, the card
//! exhausted, the Mecatol controller), `tok` (`[round, phase, seat, d_tactic, d_fleet, d_strategy, label]` per token change; label =
//! the question answered before it), `start` (per round, per seat `[tactic, fleet, strategy]` at the first action-phase question),
//! `pass` (`[round, seat, actions before passing, tactic, fleet, strategy, last passer]`), `acts` (per round, per seat non-pass actions),
//! `econ` (per round: the planets of each seat at the first action-phase question, the last action-phase question and the last agenda
//! question, see `econ_of`). The status entry also lists each seat's scoreable and already scored publics and the revealed objectives.

use serde_json::{Value, json};
use ti4_engine_core::Seat;
use ti4_engine_core::generated::{ObjectivePhase, Planet, StrategyCard};
use ti4_engine_core::query::{board, economy};
use ti4_engine_core::query::objectives::stage_of;
use ti4_engine_core::state::ObjectiveRef;
use ti4_engine_search::Position;
use ti4_engine_search::answerlog::{self, AnswerLog};
use ti4_engine_search::{mcts_spec, start};

#[derive(Default)]
struct Tracker {
    vp_seen: usize,
    prev: Option<(u32, u8, String)>,
    tok: Vec<[i16; 3]>,
    passed: Vec<bool>,
    vp_rows: Vec<Value>,
    tok_rows: Vec<Value>,
    status: Vec<Value>,
    status_round: u32,
    action_round: u32,
    starts: Vec<Value>,
    passes: Vec<Value>,
    imperial: Vec<Value>,
    last_imp: Option<(u32, Value)>,
    acts: Vec<Value>,
    last_acts: Option<(u32, Vec<u8>)>,
    econ: Vec<Value>,
    econ_start: Option<(u32, Value)>,
    econ_action: Option<Value>,
    econ_agenda: Option<Value>,
}

fn val(core: &ti4_engine_core::CoreState, pl: Planet) -> (i64, i64) {
    let d = pl.data();
    (
        i64::from(d.resources) + economy::attachment_bonus(core, pl, economy::Spend::Resources),
        i64::from(d.influence) + economy::attachment_bonus(core, pl, economy::Spend::Influence),
    )
}

/// Per seat `[planets, influence, resources, ready influence, ready resources, influence-heavy planets, non-home influence, non-home resources, trade goods]`.
fn econ_of(p: &Position) -> Value {
    let core = p.core();
    let homes: Vec<_> = core.players().iter().filter_map(|x| x.home_system).collect();
    let mut out = Vec::new();
    for x in core.players().iter() {
        let mut a = [0i64; 9];
        for (sys, pl) in board::controlled_planets(core, x.seat).as_slice() {
            let (r, i) = val(core, *pl);
            a[0] += 1;
            a[1] += i;
            a[2] += r;
            if !board::exhausted(core, *pl) {
                a[3] += i;
                a[4] += r;
            }
            if i > r {
                a[5] += 1;
            }
            if !homes.contains(sys) {
                a[6] += i;
                a[7] += r;
            }
        }
        a[8] = i64::from(x.econ.trade_goods);
        out.push(json!(a));
    }
    json!(out)
}

fn mecatol(p: &Position) -> Option<u8> {
    let c = p.core();
    board::control(c, Planet::MecatolRex).or_else(|| board::control(c, Planet::MecatolRexTe)).map(|s| s.0)
}

impl Tracker {
    fn observe(&mut self, p: &Position, label: String) {
        let core = p.core();
        let (round, phase) = (p.round(), p.phase_ix());
        let n = core.players().iter().count();
        if self.tok.is_empty() {
            self.tok = vec![[0; 3]; n];
            self.passed = vec![false; n];
        }
        let (pr, pp, pl) = self.prev.clone().unwrap_or((round, phase, "start".to_owned()));
        // victory-point rows since the last look, stamped with the question answered before them
        let rows: Vec<_> = core.ledger().vp.iter().skip(self.vp_seen).copied().collect();
        self.vp_seen += rows.len();
        for r in rows {
            self.vp_rows.push(json!([pr, pp, r.player.0, r.delta, format!("{:?}", r.reason)]));
        }
        for pl_ in core.players().iter() {
            let s = usize::from(pl_.seat.0);
            if s >= n {
                continue;
            }
            let e = &pl_.econ;
            let now = [e.tactic_tokens, e.fleet_tokens, e.strategic_tokens];
            let d: Vec<i16> = (0..3).map(|i| now[i] - self.tok[s][i]).collect();
            if d.iter().any(|x| *x != 0) {
                self.tok_rows.push(json!([pr, pp, s, d[0], d[1], d[2], pl]));
            }
            self.tok[s] = now;
            if e.passed && !self.passed[s] && (phase == 1 || pp == 1) {
                // the last passer of a round is seen at the first question after the action phase: its actions from the last look in it
                let acts = if phase == 1 { p.clock().acts.get(s).copied() } else { self.last_acts.as_ref().and_then(|(_, a)| a.get(s).copied()) };
                self.passes.push(json!([pr, s, acts.unwrap_or(0), now[0], now[1], now[2], u8::from(phase != 1)]));
            }
            self.passed[s] = e.passed;
        }
        let ec = (phase == 1 || phase == 3).then(|| econ_of(p));
        if phase == 1 && self.econ_start.as_ref().is_none_or(|(r, _)| *r != round) {
            if let Some((r, s0)) = self.econ_start.take() {
                self.econ.push(json!([r, s0, self.econ_action.take(), self.econ_agenda.take()]));
            }
            self.econ_start = Some((round, ec.clone().unwrap_or_default()));
        }
        if phase == 1 {
            self.econ_action = ec.clone();
        }
        if phase == 3 {
            self.econ_agenda = ec;
        }
        if phase == 1 {
            if self.action_round != round {
                self.action_round = round;
                let st: Vec<Value> = core.players().iter().map(|x| json!([x.econ.tactic_tokens, x.econ.fleet_tokens, x.econ.strategic_tokens])).collect();
                let cards: Vec<Value> = core.players().iter().flat_map(|x| x.strat.as_slice().iter().map(move |c| json!([format!("{c:?}"), x.seat.0]))).collect();
                self.starts.push(json!([round, st, cards]));
            }
            let holder = core.players().iter().find(|x| x.strat.as_slice().contains(&StrategyCard::Imperial));
            let imp = holder.map_or(json!([round, null, null, null, mecatol(p)]), |h| {
                json!([round, h.seat.0, mecatol(p) == Some(h.seat.0), h.strat_exhausted.contains(StrategyCard::Imperial), mecatol(p)])
            });
            self.last_imp = Some((round, imp));
            self.last_acts = Some((round, p.clock().acts[..n.min(p.clock().acts.len())].to_vec()));
        }
        if phase != 1 {
            if let Some((r, v)) = self.last_imp.take() {
                let _ = r;
                self.imperial.push(v);
            }
            if let Some((r, a)) = self.last_acts.take() {
                self.acts.push(json!([r, a]));
            }
        }
        if phase == 2 && self.status_round != round {
            self.status_round = round;
            let mut per = Vec::new();
            for s in 0..n {
                let seat = Seat(u8::try_from(s).unwrap_or(0));
                let seen = p.seen_for(seat);
                let (mut s1, mut s2) = (0, 0);
                let mut names: Vec<String> = Vec::new();
                if let Some(l) = seen.scoreable_publics(seat) {
                    for r in l.iter() {
                        if let ObjectiveRef::Public(o) = r {
                            names.push(format!("{o:?}"));
                            match stage_of(*o) {
                                Some(2) => s2 += 1,
                                _ => s1 += 1,
                            }
                        }
                    }
                }
                let sec = seen.scoreable_secrets(seat, ObjectivePhase::Status, None).map_or(-1, |l| l.len() as i64);
                let hand = core.players().by_seat(seat).map_or(0, |x| x.cards.secrets.iter().count());
                let already = self.vp_rows.iter().filter(|v| v[0] == json!(round) && v[1] == json!(2) && v[2] == json!(s)).count();
                let scored: Vec<String> = core.objectives().scored.get(s).map(|x| x.public.iter().map(|o| format!("{o:?}")).collect()).unwrap_or_default();
                per.push(json!([s1, s2, sec, hand, already, names, scored]));
            }
            let (mut r1, mut r2) = (0, 0);
            for r in core.objectives().revealed.iter() {
                if let ObjectiveRef::Public(o) = r {
                    if stage_of(*o) == Some(2) { r2 += 1 } else { r1 += 1 }
                }
            }
            let rev: Vec<String> = core.objectives().revealed.iter().map(|r| format!("{r:?}")).collect();
            self.status.push(json!([round, per, [r1, r2], rev]));
        }
        self.prev = Some((round, phase, label));
    }
}

fn label(p: &Position, ix: &[u32], ext: &[(u32, String)], n: usize) -> String {
    let Some(c) = p.choice() else { return "none".to_owned() };
    let ask = format!("{:?}", c.ask);
    let ask: String = ask.chars().take(48).collect();
    let picked = if ext.iter().any(|(k, _)| *k as usize == n) {
        "ext".to_owned()
    } else {
        ix.get(n).and_then(|i| c.opts.as_slice().get(*i as usize)).map_or_else(|| "?".to_owned(), |o| format!("{o:?}").chars().take(48).collect())
    };
    format!("{}|{ask}|{:?}|{picked}", c.actor.0, c.ctx.origin)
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
                    let res = answerlog::replay(&mut pos, &ix, &ext, usize::MAX, |p, k| {
                        let lb = label(p, &ix, &ext, k);
                        t.observe(p, lb);
                    });
                    if let Err(e) = res {
                        eprintln!("seed {seed}: {e}");
                        continue;
                    }
                    t.observe(&pos, "end".to_owned());
                    if let Some((r, s0)) = t.econ_start.take() {
                        t.econ.push(json!([r, s0, t.econ_action.take(), t.econ_agenda.take()]));
                    }
                    let ok = answerlog::fingerprint(&pos) == v["end"].as_str().unwrap_or_default();
                    println!(
                        "{}",
                        json!({"id": v["id"], "seed": seed, "ok": ok, "round": pos.round(), "vp": pos.vp(), "net": mcts[0], "spec": spec_text, "factions": v["factions"],
                            "vp_rows": t.vp_rows, "status": t.status, "imperial": t.imperial, "tok": t.tok_rows, "start": t.starts, "pass": t.passes, "acts": t.acts, "econ": t.econ})
                    );
                    done += 1;
                }
            }
        })
        .expect("thread");
    h.join().expect("worker");
}
