//! Root stability of the fake-opponent search (docs/MCTS_FAKEOPP_DIAGNOSIS.md): replay logged games (answer logs of `mcts_tables`),
//! pick `--roots` of the net seat's action-phase tree questions per game (2+ options), and at each one run `--seeds` fresh fake-opponent
//! searches and as many normal searches with different search seeds. One JSON line per root: kind, round, the logged answer, every
//! search's option / candidates / visits / q / prior.
//!
//! usage: fakeopp_stab --answers LOG.jsonl --net-spec SPEC --fake-keys ",fakeopp=1" [--roots 5] [--seeds 6] [--only-id-prefix fakeopp]
//! [--kinds menu,activate,closing,move,secondary] --out OUT.jsonl (plus `--bot-version 10 --no-support-trade --rule-leadership-multi`)
use std::io::Write;

use serde_json::{Value, json};
use ti4_engine_search::Position;
use ti4_engine_search::agent::SeatAgent;
use ti4_engine_search::answerlog::{self, AnswerLog};
use ti4_engine_search::{mcts_spec, start};
use ti4_mcts::agent::MctsAgent;
use ti4_mcts::search::Config;
use ti4_mcts::seats::{NetCache, SeatSpec, bot_version_from_args};
use ti4_mcts_features::kind::tree_kind_of;

#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;

fn agent_of(spec: &SeatSpec, seat: u8, seed: u64, salt: u64) -> MctsAgent {
    let SeatSpec::Mcts(m) = spec.base() else { panic!("not an mcts spec") };
    let cfg = Config { seed: m.cfg.seed ^ seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) ^ (u64::from(seat) << 56) ^ salt.wrapping_mul(0x5851_f42d_4c95_7f2d), ..m.cfg.clone() };
    ti4_mcts_features::encode::set_home_gate(m.hgate);
    ti4_mcts_features::encode::set_reach(m.reach);
    MctsAgent::new(cfg, m.eval.build())
}

fn run(spec: &SeatSpec, pos: &Position, seat: u8, seed: u64, salt: u64) -> Value {
    let Some(choice) = pos.choice().cloned() else { return Value::Null };
    let mut a = agent_of(spec, seat, seed, salt);
    let t = std::time::Instant::now();
    let d = a.decide(pos, &choice);
    let ms = t.elapsed().as_secs_f64() * 1e3;
    let Ok(d) = d else { return Value::Null };
    let opt = pos.resolve(&d.answer).and_then(|p| (0..choice.opts.len()).find(|i| choice.pick(*i).as_ref() == Some(&p)));
    a.last.as_ref().map_or(json!({"opt": opt, "nosearch": true}), |r| {
        json!({"opt": opt, "cands": r.cands, "visits": r.visits, "q": r.q.iter().map(|x| if x.is_nan() { Value::Null } else { json!(x) }).collect::<Vec<_>>(), "prior": r.prior, "sims": r.sims, "ms": ms})
    })
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let get = |f: &str| args.iter().position(|a| a == f).and_then(|i| args.get(i + 1)).cloned();
    let fail = |e: String| -> ! {
        eprintln!("{e}");
        std::process::exit(2)
    };
    let _ = bot_version_from_args(&args).unwrap_or_else(|e| fail(e));
    ti4_mcts::seats::set_no_support_trade(args.iter().any(|a| a == "--no-support-trade"));
    ti4_mcts::seats::set_rule_leadership_multi(args.iter().any(|a| a == "--rule-leadership-multi"));
    let paths = get("--answers").unwrap_or_else(|| fail("--answers".into()));
    let nroots: usize = get("--roots").and_then(|v| v.parse().ok()).unwrap_or(5);
    let nseeds: u64 = get("--seeds").and_then(|v| v.parse().ok()).unwrap_or(6);
    let prefix = get("--only-id-prefix").unwrap_or_default();
    let kinds: Vec<String> = get("--kinds").unwrap_or_else(|| "menu,activate,closing,move,secondary".into()).split(',').map(str::to_owned).collect();
    let net_spec = get("--net-spec").unwrap_or_else(|| fail("--net-spec".into()));
    let fake_keys = get("--fake-keys").unwrap_or_else(|| ",fakeopp=1".to_owned());
    let out = get("--out").unwrap_or_else(|| fail("--out".into()));
    let mut nets = NetCache::default();
    let normal = SeatSpec::parse(&net_spec, &mut nets).unwrap_or_else(|e| fail(e));
    let fake = SeatSpec::parse(&format!("{net_spec}{fake_keys}"), &mut nets).unwrap_or_else(|e| fail(e));
    let mut sink = std::fs::OpenOptions::new().create(true).append(true).open(&out).unwrap_or_else(|e| fail(format!("{out}: {e}")));
    let h = std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            for path in paths.split(',') {
                let text = std::fs::read_to_string(path).expect("read log");
                for l in text.lines().filter(|l| !l.trim().is_empty()) {
                    let v: Value = serde_json::from_str(l).expect("json");
                    let id = v["id"].as_str().unwrap_or_default().to_owned();
                    if !id.starts_with(&prefix) {
                        continue;
                    }
                    let seats: Vec<String> = v["seats"].as_array().map(|a| a.iter().filter_map(|s| s.as_str().map(str::to_owned)).collect()).unwrap_or_default();
                    let Some(net) = seats.iter().position(|s| s != "rule") else { continue };
                    let net = u8::try_from(net).unwrap_or(0);
                    let seed = v["seed"].as_u64().expect("seed");
                    let ix = AnswerLog::unpack(v["a"].as_str().unwrap_or_default()).expect("answers");
                    let ext: Vec<(u32, String)> = v["x"].as_array().map(|a| a.iter().filter_map(|e| Some((e[0].as_u64()? as u32, e[1].as_str()?.to_owned()))).collect()).unwrap_or_default();
                    let mut spec = mcts_spec(seed);
                    spec.card_set = v["card_set"].as_str().map(str::to_owned);
                    spec.rules_version = v["rules_version"].as_u64().and_then(|r| u32::try_from(r).ok());
                    // pass 1: the qualifying roots
                    let mut cands = Vec::new();
                    let mut pos = start(&spec).expect("start");
                    let _ = answerlog::replay(&mut pos, &ix, &ext, usize::MAX, |p, k| {
                        if let Some(c) = p.choice() {
                            if c.actor.0 == net && p.phase_ix() == 1 && c.opts.len() >= 2 && !ext.iter().any(|(e, _)| *e as usize == k) {
                                if let Some(t) = tree_kind_of(c) {
                                    if kinds.iter().any(|x| x == t.name()) {
                                        cands.push(k);
                                    }
                                }
                            }
                        }
                    });
                    let n = nroots.min(cands.len());
                    let roots: Vec<usize> = (0..n).map(|j| cands[((2 * j + 1) * cands.len()) / (2 * n)]).collect();
                    // pass 2: search at the roots
                    let mut pos = start(&spec).expect("start");
                    let mut lines = Vec::new();
                    let _ = answerlog::replay(&mut pos, &ix, &ext, usize::MAX, |p, k| {
                        if !roots.contains(&k) {
                            return;
                        }
                        let Some(c) = p.choice() else { return };
                        let kind = tree_kind_of(c).map_or("?", |t| t.name());
                        let opts: Vec<String> = c.opts.as_slice().iter().map(|o| format!("{o:?}").chars().take(60).collect()).collect();
                        let fs: Vec<Value> = (0..nseeds).map(|s| run(&fake, p, net, seed, s)).collect();
                        let ns: Vec<Value> = (0..nseeds).map(|s| run(&normal, p, net, seed, s)).collect();
                        lines.push(json!({"id": id, "seed": seed, "k": k, "round": p.round(), "kind": kind, "logged": ix.get(k), "opts": opts, "fake": fs, "normal": ns}));
                    });
                    for x in lines {
                        let _ = writeln!(sink, "{x}");
                    }
                    let _ = sink.flush();
                }
            }
        })
        .expect("thread");
    h.join().expect("worker");
}
