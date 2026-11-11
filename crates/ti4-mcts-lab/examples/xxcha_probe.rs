//! Probe of the Xxcha ability asks (Peace Accords, Quash, Ggrocuto Rinn) and the Elder Qanoj unlock in 4p LTP games
//! (docs/BOT_XXCHA.md). Every seat is the rule bot of `--bot-version` (default the shipped one).
//!
//! ```text
//! cargo run --release -p ti4-mcts-lab --example xxcha_probe -- FIRST N WORKERS [--bot-version 7] > games.jsonl
//! python3 tools/rulebot/xxcha/analyze.py games.jsonl [other.jsonl]
//! ```

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

use serde_json::{json, Value};
use ti4_engine_core::seen::Seen;
use ti4_mcts_features::kind;
use ti4_mcts_lab::agents::{Agent, Table4};
use ti4_mcts_lab::{outcome, play, spec, start, Asked, Decide, Table};
use ti4_rule_bot::view::SeatView;
use ti4_rule_bot_typed::seen_view::SeenView;

struct Probe {
    inner: Table4,
    xx: usize,
    log: Vec<Value>,
    subtypes: std::collections::BTreeMap<String, u64>,
    secs: Vec<Value>,
    commander_round: Option<u32>,
}

fn pval(t: &Table, id: &str) -> Option<(i64, i64)> {
    ti4_content::galaxy::planet(t.content, id, t.sources).map(|r| (r.resources(), r.influence()))
}

impl Decide for Probe {
    fn decide(&mut self, t: &Table, a: &Asked<'_>) -> Result<usize, String> {
        let pick = self.inner.decide(t, a)?;
        let r = a.rendered;
        let sub = r.context.as_ref().map(|c| c.subtype.clone()).unwrap_or_default();
        if matches!(a.choice.ask, ti4_engine_core::choice::Ask::Strategy(ti4_engine_core::choice::strategy::Ask::Follow { .. })) {
            let st = a.at.players().by_seat(a.choice.actor).map_or(-1, |p| i32::from(p.econ.strategic_tokens));
            let card = format!("{:?}", a.choice.ask);
            self.secs.push(json!({"place": a.place, "round": a.at.meta().round, "st": st, "picked": r.options[pick].id, "ids": r.options.iter().map(|o| o.id.as_str()).collect::<Vec<_>>(), "card": card, "prompt": r.prompt}));
        }
        if a.place != self.xx {
            return Ok(pick);
        }
        if self.commander_round.is_none() {
            let seen = Seen::new(a.at, t.kernel, a.choice.actor);
            let view = SeenView::new(&seen, &t.owners, t.content, t.sources, Some(&t.galaxy));
            let me = view.bound_seat().clone();
            let unlocked = view.observed().seat(&me).is_some_and(|s| {
                s.leaders.get(&ti4_model::id::LeaderId::new("xxchacommander")) == Some(&ti4_model::state::LeaderStatus::Unlocked)
            });
            if unlocked {
                self.commander_round = Some(a.at.meta().round);
            }
        }
        *self.subtypes.entry(sub.clone()).or_default() += 1;
        let ids: Vec<&str> = r.options.iter().map(|o| o.id.as_str()).collect();
        let agent_offered = ids.iter().any(|i| i.contains("xxchaagent"));
        let src = r.context.as_ref().map(|c| format!("{:?}", c.source)).unwrap_or_default();
        let interesting = sub.contains("quash") || sub.contains("peace") || sub.contains("xxchaagent") || agent_offered || src.contains("iplomacy") || sub == "draft_strategy_card";
        if !interesting {
            return Ok(pick);
        }
        let seen = Seen::new(a.at, t.kernel, a.choice.actor);
        let view = SeenView::new(&seen, &t.owners, t.content, t.sources, Some(&t.galaxy));
        let me = view.bound_seat().clone();
        let v = view.observed();
        let seat = v.seat(&me);
        let st = seat.as_ref().map_or(-1, |s| s.strategic_tokens);
        let tt = seat.as_ref().map_or(-1, |s| s.tactic_tokens);
        let vp: Vec<i32> = t.seats.iter().map(|s| v.seat(&ti4_model::id::PlayerId::new(s.as_str())).map_or(-1, |x| x.victory_points)).collect();
        let exhausted: Vec<(String, i64, i64)> = v
            .controlled_planets(&me)
            .into_iter()
            .filter(|(_, p)| !v.planet_is_ready(p))
            .filter_map(|(_, p)| pval(t, p.as_str()).map(|(rr, ii)| (p.as_str().to_owned(), rr, ii)))
            .collect();
        let opts: Vec<Value> = r
            .options
            .iter()
            .map(|o| {
                let pv = pval(t, &o.id);
                json!({"id": o.id, "kind": o.kind, "pv": pv})
            })
            .collect();
        let agenda = r.details.get("agenda").and_then(|x| x.get("id")).cloned();
        // Infantry on the planets of the board by owner (own, rival), for the removal question.
        let infantry: Vec<(String, usize, usize)> = if sub.contains("remove_infantry") {
            v.board()
                .values()
                .flat_map(|sys| sys.planet_units.iter())
                .filter_map(|(p, units)| {
                    let inf = |own: bool| {
                        units
                            .iter()
                            .filter(|u| (u.owner == me) == own && ti4_content::units::unit_type(t.content, u.type_id.as_str(), t.sources).is_some_and(|k| k.base_type() == "infantry"))
                            .count()
                    };
                    let (o, r) = (inf(true), inf(false));
                    (o + r > 0 && v.controlled_planets(&me).iter().any(|(_, q)| *q == p)).then(|| (p.as_str().to_owned(), o, r))
                })
                .collect()
        } else {
            Vec::new()
        };
        let tree = kind::tree_kind_of(a.choice).map(|k| k.name());
        self.log.push(json!({
            "sub": sub, "src": src, "round": v.round(), "picked": ids[pick], "opts": if sub == "draft_strategy_card" || agent_offered { Value::Null } else { Value::from(opts) },
            "agent_offered": agent_offered, "st": st, "tt": tt, "vp": vp, "exhausted": exhausted, "agenda": agenda, "tree": tree,
            "n_opts": ids.len(), "has_pass": ids.contains(&"pass"),
            "ask": kind::ask_name(&a.choice.ask), "infantry": infantry,
        }));
        Ok(pick)
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let first: u64 = args[1].parse().unwrap();
    let n: u64 = args[2].parse().unwrap();
    let workers: u64 = args[3].parse().unwrap();
    let bot_version = ti4_mcts_lab::bot_version_from_args(&args).unwrap();
    eprintln!("rule bot version {bot_version}");
    let xx_agent = args.get(4).filter(|s| !s.starts_with("--")).map(|s| Agent::parse(s).unwrap());
    let next = AtomicU64::new(0);
    let out = Mutex::new(());
    std::thread::scope(|sc| {
        for _ in 0..workers {
            sc.spawn(|| loop {
                let k = next.fetch_add(1, Ordering::SeqCst);
                if k >= n {
                    break;
                }
                let seed = first + k;
                let sp = spec(seed);
                let (t, mut pos) = start(&sp).unwrap();
                let xx = t.factions.iter().position(|f| f == "xxcha").unwrap();
                let mut agents = vec![Agent::Rule; 4];
                if let Some(ag) = &xx_agent {
                    agents[xx] = ag.clone();
                }
                let mut probe = Probe { inner: Table4::new(agents, seed), xx, log: Vec::new(), subtypes: Default::default(), secs: Vec::new(), commander_round: None };
                let ended = play(&t, &mut pos, &mut probe, 6000, 12, |_, _| {});
                let (z, vpf) = outcome(&ended.vp);
                let line = json!({
                    "seed": seed, "bot_version": bot_version, "commander_round": probe.commander_round, "factions": t.factions, "xx": xx, "vp": ended.vp, "z": z, "vpf": vpf, "round": ended.round,
                    "finished": ended.finished, "error": ended.error, "log": probe.log, "subtypes": probe.subtypes, "secs": probe.secs,
                });
                let _g = out.lock().unwrap();
                println!("{line}");
            });
        }
    });
}
