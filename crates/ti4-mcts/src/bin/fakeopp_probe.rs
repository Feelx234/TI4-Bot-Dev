//! The offline probe of the fake-opponent round search (`docs/MCTS_FAKE_OPPONENT_SEARCH.md`): play a game (the net seat with the normal
//! search against 3 rule bots), pick up to `--roots` of the net seat's action-phase roots (menu, activation, closing), and at each one run
//! the normal search and the fake-opponent search (fresh agents, same seed). When they choose differently, play both choices on to the
//! end of the round with the REAL opponents (`--k` paired continuations, chance reseeded by salt 1..=K on both arms; the net seat plays on
//! with the normal search) and record the net seat's VP gained over the round and its margin to the best rival.
//!
//! usage: fakeopp_probe --seed0 N --games G --net-spec SPEC --fake-keys ",fakeopp=1,..." [--roots 4] [--k 8] [--workers 4] --out OUT.jsonl
//! (plus the harness flags `--bot-version 10 --no-support-trade --rule-leadership-multi`). The net seat's place is (i / 24) % 4 as in the
//! benches; seeds seed0 + i.
use std::cell::RefCell;
use std::io::Write;
use std::rc::Rc;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

use serde_json::{Value, json};
use ti4_engine_core::choice::Choice;
use ti4_engine_search::Position;
use ti4_engine_search::agent::{Decision, SeatAgent};
use ti4_engine_search::driver::{Limits, Record, replay};
use ti4_engine_search::{mcts_spec, start};
use ti4_mcts::agent::MctsAgent;
use ti4_mcts::search::Config;
use ti4_mcts::seats::{NetCache, SeatSpec, bot_version_from_args, play_from, play_table_wrapped};
use ti4_mcts_features::kind::{TreeKind, tree_kind_of};

#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;

struct Wrap {
    seat: u8,
    net: u8,
    inner: Box<dyn SeatAgent>,
    tape: Rc<RefCell<Vec<(u8, Decision, bool)>>>,
}

fn root_kind(k: TreeKind) -> bool {
    matches!(k, TreeKind::Menu | TreeKind::Activate | TreeKind::Closing)
}

impl SeatAgent for Wrap {
    fn decide(&mut self, pos: &Position, choice: &Choice) -> Result<Decision, String> {
        // Rendered as the replay renders every question (the code table: as forkeval).
        let _ = pos.rendered();
        let root = self.seat == self.net && pos.phase_ix() == 1 && tree_kind_of(choice).is_some_and(root_kind) && pos.legal().len() >= 2;
        let d = self.inner.decide(pos, choice)?;
        self.tape.borrow_mut().push((self.seat, d.clone(), root));
        Ok(d)
    }
    fn observe(&mut self, pos: &Position, applied: &ti4_engine_search::agent::Applied) {
        self.inner.observe(pos, applied);
    }
}

/// A fresh MCTS agent of `spec` at `seat` (the seed mixing of the harness).
fn agent_of(spec: &SeatSpec, seat: u8, seed: u64) -> MctsAgent {
    let SeatSpec::Mcts(m) = spec.base() else { panic!("not an mcts spec") };
    let cfg = Config { seed: m.cfg.seed ^ seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) ^ (u64::from(seat) << 56), ..m.cfg.clone() };
    ti4_mcts_features::encode::set_home_gate(m.hgate);
    ti4_mcts_features::encode::set_reach(m.reach);
    let a = MctsAgent::new(cfg, m.eval.build());
    ti4_mcts_features::encode::set_home_gate(false);
    ti4_mcts_features::encode::set_reach(false);
    a
}

fn res_json(a: &MctsAgent, ms: f64) -> Value {
    a.last.as_ref().map_or(Value::Null, |r| {
        json!({"option": r.option, "cands": r.cands, "visits": r.visits, "q": r.q.iter().map(|x| if x.is_nan() { Value::Null } else { json!(x) }).collect::<Vec<_>>(),
               "prior": r.prior, "sims": r.sims, "ms": ms})
    })
}

#[allow(clippy::too_many_lines)]
fn main() {
    let args: Vec<String> = std::env::args().collect();
    let get = |f: &str| args.iter().position(|a| a == f).and_then(|i| args.get(i + 1)).cloned();
    let fail = |e: String| -> ! {
        eprintln!("{e}");
        std::process::exit(2)
    };
    let bot_version = bot_version_from_args(&args).unwrap_or_else(|e| fail(e));
    ti4_mcts::seats::set_no_support_trade(args.iter().any(|a| a == "--no-support-trade"));
    ti4_mcts::seats::set_rule_leadership_multi(args.iter().any(|a| a == "--rule-leadership-multi"));
    let seed0: u64 = get("--seed0").and_then(|v| v.parse().ok()).unwrap_or(1_000_000);
    let first: usize = get("--first").and_then(|v| v.parse().ok()).unwrap_or(0);
    let games: usize = get("--games").and_then(|v| v.parse().ok()).unwrap_or(10);
    let nroots: usize = get("--roots").and_then(|v| v.parse().ok()).unwrap_or(4);
    let k: u64 = get("--k").and_then(|v| v.parse().ok()).unwrap_or(8);
    let workers: usize = get("--workers").and_then(|v| v.parse().ok()).unwrap_or(4).max(1);
    let net_spec = get("--net-spec").unwrap_or_else(|| fail("--net-spec".into()));
    let fake_keys = get("--fake-keys").unwrap_or_else(|| ",fakeopp=1".to_owned());
    let out = get("--out").unwrap_or_else(|| fail("--out".into()));
    let done: std::collections::BTreeSet<u64> =
        std::fs::read_to_string(&out).unwrap_or_default().lines().filter_map(|l| serde_json::from_str::<Value>(l).ok()).filter(|v| v.get("game_done").is_some()).filter_map(|v| v["seed"].as_u64()).collect();
    let mut nets = NetCache::default();
    let normal = SeatSpec::parse(&net_spec, &mut nets).unwrap_or_else(|e| fail(e));
    let fake = SeatSpec::parse(&format!("{net_spec}{fake_keys}"), &mut nets).unwrap_or_else(|e| fail(e));
    let rule = SeatSpec::parse("rule", &mut nets).unwrap_or_else(|e| fail(e));
    let sink = Mutex::new(std::fs::OpenOptions::new().create(true).append(true).open(&out).unwrap_or_else(|e| fail(format!("{out}: {e}"))));
    let emit = |v: Value| {
        if let Ok(mut f) = sink.lock() {
            let _ = writeln!(f, "{v}");
            let _ = f.flush();
        }
    };
    let next = AtomicUsize::new(first);
    eprintln!("rule bot version {bot_version}: games {first}..{} ({} done)", first + games, done.len());
    std::thread::scope(|s| {
        for _ in 0..workers {
            let (next, normal, fake, rule, emit, done) = (&next, &normal, &fake, &rule, &emit, &done);
            std::thread::Builder::new()
                .stack_size(64 << 20)
                .spawn_scoped(s, move || {
                    loop {
                        let i = next.fetch_add(1, Ordering::Relaxed);
                        if i >= first + games {
                            break;
                        }
                        let seed = seed0 + i as u64;
                        if done.contains(&seed) {
                            continue;
                        }
                        ti4_rule_bot::tuning::set_lead_multi_places(0);
                        ti4_mcts::diversity::set_table_xp(Vec::new());
                        let place = ((i / 24) % 4) as u8;
                        let specs: Vec<SeatSpec> = (0..4).map(|p| if p == place { normal.clone() } else { rule.clone() }).collect();
                        let limits = Limits { max_steps: 20_000, max_rounds: 12 };
                        let tape: Rc<RefCell<Vec<(u8, Decision, bool)>>> = Rc::default();
                        let t2 = tape.clone();
                        let t0 = Instant::now();
                        let g = match play_table_wrapped(seed, &specs, limits, move |seat, inner| Box::new(Wrap { seat, net: place, inner, tape: t2.clone() }) as Box<dyn SeatAgent>) {
                            Ok(g) => g,
                            Err(e) => {
                                emit(json!({"seed": seed, "error": e, "game_done": true}));
                                continue;
                            }
                        };
                        let tape = tape.borrow().clone();
                        let cands: Vec<usize> = tape.iter().enumerate().filter(|(_, t)| t.2).map(|(j, _)| j).collect();
                        let n = nroots.min(cands.len());
                        let roots: Vec<usize> = (0..n).map(|j| cands[((2 * j + 1) * cands.len()) / (2 * n)]).collect();
                        let recs: Vec<Record> = tape.iter().map(|(s, d, _)| Record { seat: *s, answer: d.answer.clone() }).collect();
                        let mut pos = match start(&mcts_spec(seed)) {
                            Ok(p) => p,
                            Err(e) => {
                                emit(json!({"seed": seed, "error": e, "game_done": true}));
                                continue;
                            }
                        };
                        let mut cursor = 0usize;
                        for &t in &roots {
                            if let Err(e) = replay(&mut pos, &recs[cursor..t]) {
                                emit(json!({"seed": seed, "root": t, "error": format!("replay: {e}")}));
                                break;
                            }
                            cursor = t;
                            let Some(choice) = pos.choice().cloned() else { break };
                            let root_round = pos.round();
                            let root_vp = pos.vp();
                            let kind = tree_kind_of(&choice).map_or("?", |k| k.name());
                            let ta = Instant::now();
                            let mut an = agent_of(normal, place, seed);
                            let dn = an.decide(&pos, &choice);
                            let msn = ta.elapsed().as_secs_f64() * 1e3;
                            let tb = Instant::now();
                            let mut af = agent_of(fake, place, seed);
                            let df = af.decide(&pos, &choice);
                            let msf = tb.elapsed().as_secs_f64() * 1e3;
                            let (Ok(dn), Ok(df)) = (dn, df) else {
                                emit(json!({"seed": seed, "root": t, "error": "decide failed"}));
                                continue;
                            };
                            let (pn, pf) = (pos.resolve(&dn.answer), pos.resolve(&df.answer));
                            let same = pn == pf;
                            let mut arms: Vec<Value> = Vec::new();
                            if !same && let (Some(pn), Some(pf)) = (pn, pf) {
                                for (arm, pick) in [("normal", pn), ("fake", pf)] {
                                    let mut gains = Vec::new();
                                    let mut margins = Vec::new();
                                    let mut errs = 0;
                                    for salt in 1..=k {
                                        let mut p = pos.fork();
                                        p.reseed_chance(salt);
                                        if p.answer(pick).is_err() {
                                            errs += 1;
                                            continue;
                                        }
                                        let (o, err) = play_from(&mut p, seed, &specs, Limits { max_steps: 20_000, max_rounds: root_round }, salt);
                                        if err.is_some() {
                                            errs += 1;
                                            continue;
                                        }
                                        let own = usize::from(place);
                                        let mine = o.vp.get(own).copied().unwrap_or(0);
                                        let best = o.vp.iter().enumerate().filter(|(s, _)| *s != own).map(|(_, v)| *v).max().unwrap_or(0);
                                        gains.push(mine - root_vp.get(own).copied().unwrap_or(0));
                                        margins.push(mine - best);
                                    }
                                    arms.push(json!({"arm": arm, "gain": gains, "margin": margins, "errors": errs}));
                                }
                            }
                            emit(json!({"seed": seed, "place": place, "root": t, "round": root_round, "kind": kind, "n_opts": choice.opts.len(), "same": same,
                                "normal": res_json(&an, msn), "fake": res_json(&af, msf), "fake_search": af.stats.fake.json(), "arms": arms}));
                        }
                        emit(json!({"seed": seed, "place": place, "game_done": true, "vp": g.outcome.vp, "round": g.outcome.round, "roots": roots.len(), "secs": t0.elapsed().as_secs_f64()}));
                    }
                })
                .expect("spawn");
        }
    });
}
