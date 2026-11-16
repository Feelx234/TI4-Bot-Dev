//! The data-diversity lane (`docs/MCTS_DIVERSITY.md`): per-seat exploration of the non-tree answers and rule-bot variants as seats.
//!
//! Every seat of a table may carry a [`SeatXp`] (the table line's `"xp"` and `"knobs"` fields, default off): with probability `eps` per

//! payments, retreat announcements, votes; production bundles through [`crate::prodplan::ProdAgent`]), and a rule seat may play with
//! other rule-bot knobs than the harness's. The draws are hashes of (game seed, seat, decision, class), so a replay from the seed and the
//! table line reproduces them. Every explored answer is logged (`xp` of the game's result line) with the rule bot's answer and the chosen
//! one; the game's result line carries the outcome. Search forks never see the exploration: enemy nodes keep the rule bot's answers.

use std::cell::RefCell;

use serde_json::{Value, json};
use ti4_engine_core::choice::production::{Ask as PAsk, Opt as POpt};
use ti4_engine_core::choice::{Ask, Choice, Opt, Pick};
use ti4_engine_search::agent::{Answer, Applied, Decision, SeatAgent};
use ti4_engine_search::Position;

use crate::prodplan::{Q, quest};

/// One seat's exploration rates (0 = off) and rule-bot knob overrides.
#[derive(Debug, Clone, Default)]
pub struct SeatXp {
    /// Production windows: the seat plays one of the first `prod_k` candidate bundles with this probability.
    pub prod: f64,
    pub prod_k: usize,
    /// Leadership purchases: 0 tokens / the minimum / the product's count / uniform 0..max, with this probability per purchase point.
    pub lead: f64,
    /// Token splits (`gain_command_token`, `redistribute`): a uniform other legal answer.
    pub split: f64,
    /// Payments (`pay_*`): a uniform other legal payment.
    pub pay: f64,
    /// Retreat announcements and destinations.
    pub retreat: f64,
    /// Agenda votes (`cast_vote`).
    pub vote: f64,
    /// Tally every own answer of the classes (Leadership tokens, token split labels, production spend) into the game's log, explored or not.
    pub tally: bool,
    /// Log every own Leadership point (round, yes/no or purchase, tokens, the points' max, influence available, token pools) once at drop (`leadpts`).
    pub leadlog: bool,
    /// `key=value` overrides of the rule-bot tuning the seat plays with (a rule seat; the harness's tuning is the base).
    pub knobs: Vec<(String, String)>,
    /// Own-seat rule `own_split` (`docs/MCTS_OWNSEAT.md`, `"own_split": true|false`; `None`: not given). On an MCTS seat it overrides the
    /// seat's own setting (default on; `false` is the off switch next to the seat key `split=off`); on another seat `true` switches it on.
    pub own_split: Option<bool>,
}

impl SeatXp {
    /// Whether anything is switched on.
    #[must_use]
    pub fn any(&self) -> bool {
        self.prod > 0.0 || self.lead > 0.0 || self.split > 0.0 || self.pay > 0.0 || self.retreat > 0.0 || self.vote > 0.0 || self.tally || self.leadlog || !self.knobs.is_empty() || self.own_split == Some(true)
    }

    /// Parse a table line's seat object: `{"prod":0.2,"prod_k":8,"lead":0.3,"split":0.2,"pay":0.1,"retreat":0.1,"vote":0.2,"knobs":"k=v,k=v"}`.
    ///
    /// # Errors
    /// A knob that does not parse.
    pub fn from_json(v: &Value) -> Result<Self, String> {
        let f = |k: &str| v.get(k).and_then(Value::as_f64).unwrap_or(0.0);
        let mut knobs = Vec::new();
        if let Some(text) = v.get("knobs").and_then(Value::as_str) {
            for kv in text.split(',').filter(|s| !s.is_empty()) {
                let (k, val) = kv.split_once('=').ok_or_else(|| format!("knobs {kv}: key=value"))?;
                knobs.push((k.trim().to_owned(), val.trim().to_owned()));
            }
        }
        Ok(Self { prod: f("prod"), prod_k: v.get("prod_k").and_then(Value::as_u64).map_or(12, |k| k as usize), lead: f("lead"), split: f("split"), pay: f("pay"), retreat: f("retreat"), vote: f("vote"), tally: v.get("tally").and_then(Value::as_bool).unwrap_or(false), leadlog: v.get("leadlog").and_then(Value::as_bool).unwrap_or(false), knobs, own_split: v.get("own_split").and_then(Value::as_bool) })
    }

    /// The tuning this seat plays with: `base` plus the knobs.
    ///
    /// # Errors
    /// An unknown key.
    pub fn tuning(&self, base: ti4_rule_bot::tuning::Tuning) -> Result<ti4_rule_bot::tuning::Tuning, String> {
        let mut t = base;
        for (k, v) in &self.knobs {
            t.set_key(k, v)?;
        }
        Ok(t)
    }
}

thread_local! {
    static TABLE_XP: RefCell<Vec<Option<SeatXp>>> = const { RefCell::new(Vec::new()) };
    static XP_LOG: RefCell<Vec<Value>> = const { RefCell::new(Vec::new()) };
}

/// Install the seats' settings of the next table on this thread (`None` per seat: off).
pub fn set_table_xp(xp: Vec<Option<SeatXp>>) {
    TABLE_XP.with(|t| *t.borrow_mut() = xp);
}

/// The settings of `seat` for the table being built.
#[must_use]
pub fn seat_xp(seat: u8) -> Option<SeatXp> {
    TABLE_XP.with(|t| t.borrow().get(usize::from(seat)).cloned().flatten()).filter(SeatXp::any)
}

/// The table line's `own_split` for `seat` (`None`: not given; unlike [`seat_xp`] also when nothing else is switched on).
#[must_use]
pub fn seat_own_split(seat: u8) -> Option<bool> {
    TABLE_XP.with(|t| t.borrow().get(usize::from(seat)).and_then(|x| x.as_ref().and_then(|x| x.own_split)))
}

/// Log one explored answer (drained into the result line by [`take_log`]).
pub fn log(rec: Value) {
    XP_LOG.with(|l| l.borrow_mut().push(rec));
}

/// The explored answers logged on this thread since the last call.
#[must_use]
pub fn take_log() -> Vec<Value> {
    XP_LOG.with(|l| std::mem::take(&mut *l.borrow_mut()))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Cls {
    Lead,
    Split,
    Pay,
    Retreat,
    Vote,
}

impl Cls {
    fn of(subtype: &str) -> Option<Self> {
        match subtype {
            "buy_token_with_influence" => Some(Self::Lead),
            "gain_command_token" | "redistribute" => Some(Self::Split),
            "announce_retreat" | "retreat_to" => Some(Self::Retreat),
            "cast_vote" => Some(Self::Vote),
            s if s.starts_with("pay_") => Some(Self::Pay),
            _ => None,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Lead => "lead",
            Self::Split => "split",
            Self::Pay => "pay",
            Self::Retreat => "retreat",
            Self::Vote => "vote",
        }
    }

    fn salt(self) -> u64 {
        self as u64 + 101
    }
}

/// The wrapper: the seat's tuning variant around every decision, and the exploration of the classes above.
pub struct DiversityAgent {
    pub seat: u8,
    pub game: u64,
    inner: Box<dyn SeatAgent>,
    xp: SeatXp,
    tuning: Option<ti4_rule_bot::tuning::Tuning>,
    /// A secondary's flipped "yes": the purchase question that follows buys this many tokens.
    lead_pending: Option<u8>,
    lead_tally: [u32; 9],
    split_tally: std::collections::BTreeMap<String, u32>,
    lead_pts: Vec<Value>,
    /// Apply [`own_split`] here (a non-MCTS seat whose xp says `"own_split": true`; set by the harness).
    pub own_split: bool,
}

fn unit(h: u64) -> f64 {
    #[allow(clippy::cast_precision_loss)]
    let u = (h >> 11) as f64 / (1u64 << 53) as f64;
    u
}

fn answer_index(a: &Answer, q: &Q, choice: &Choice, pos: &Position) -> Option<usize> {
    match a {
        Answer::Id(id) => q.ids.iter().position(|x| x == id),
        Answer::Index(i) => Some(*i),
        Answer::Pick(p) => (0..choice.opts.len()).find(|i| choice.pick(*i).as_ref() == Some(p)).or_else(|| {
            let _ = pos;
            None
        }),
    }
}

impl DiversityAgent {
    #[must_use]
    pub fn new(seat: u8, game: u64, inner: Box<dyn SeatAgent>, xp: SeatXp, tuning: Option<ti4_rule_bot::tuning::Tuning>) -> Self {
        Self { seat, game, inner, xp, tuning, lead_pending: None, lead_tally: [0; 9], split_tally: std::collections::BTreeMap::new(), lead_pts: Vec::new(), own_split: false }
    }

    fn rate(&self, c: Cls) -> f64 {
        match c {
            Cls::Lead => self.xp.lead,
            Cls::Split => self.xp.split,
            Cls::Pay => self.xp.pay,
            Cls::Retreat => self.xp.retreat,
            Cls::Vote => self.xp.vote,
        }
    }

    fn h(&self, pos: &Position, salt: u64) -> u64 {
        crate::prodplan::mix(crate::prodplan::mix(crate::prodplan::mix(self.game, pos.decisions() as u64), u64::from(self.seat)), salt)
    }

    /// The tokens of the rule bot's answer at a Leadership question (yes/no: 1 for yes).
    fn rule_tokens(pos: &Position, d: &Decision, q: &Q, choice: &Choice) -> u8 {
        let yesno = q.ids.iter().any(|i| i == "yes") && q.ids.iter().any(|i| i == "no");
        if yesno {
            let yes = q.ids.iter().position(|i| i == "yes").and_then(|i| choice.pick(i));
            return u8::from(pos.resolve(&d.answer).is_some() && pos.resolve(&d.answer) == yes);
        }
        match pos.resolve(&d.answer) {
            Some(Pick::Opt(Opt::Production(POpt::Set(s)))) => s.buy,
            _ => 0,
        }
    }

    /// The explored Leadership answer, if this question is explored.
    fn lead_alt(&mut self, pos: &Position, choice: &Choice, q: &Q, d: &Decision) -> Option<(Decision, Value)> {
        let yesno = q.ids.iter().any(|i| i == "yes") && q.ids.iter().any(|i| i == "no");
        let rule = Self::rule_tokens(pos, d, q, choice);
        if !yesno && let Some(n) = self.lead_pending.take() {
            let (dec, _) = crate::choose::lead_decision(pos, choice, q, n).ok()?;
            return Some((Decision { answer: dec.answer, memory: d.memory.clone() }, json!({"rule": rule, "tokens": n, "mode": "flip"})));
        }
        if unit(self.h(pos, Cls::Lead.salt())) >= self.xp.lead {
            return None;
        }
        let (_, max, _, _) = crate::choose::lead_max(pos).unwrap_or(("", 0, 0, 0));
        let max = u8::try_from(max.clamp(0, 7)).unwrap_or(0);
        let r = self.h(pos, 977);
        if yesno {
            return None; // no flip / toggle mode (user 2026-11-13): the follow question keeps the bot's answer, the purchase question that follows is explored
        }
        let (amin, amax) = match choice.ask {
            Ask::Production(PAsk::Purchase(a)) => (a.min, a.max),
            _ => return None,
        };
        // Modes of the purchase question (user 2026-11-13: no flip, no min): zero 5 % (only where 0 is allowed and differs from the rule), the product's
        // count 30 %, uniform 0..max 30 %, the rule's answer shifted by -2..+3 tokens 35 % (never equal to the rule's answer).
        let pick = r % 100;
        let shift = [-2i64, -1, 1, 2, 3, 1][(self.h(pos, 555) % 6) as usize];
        let (mode, mut n) = if pick < 5 && amin == 0 && rule != 0 {
            ("zero", 0i64)
        } else if pick < 35 {
            ("product", i64::from(crate::choose::product_tokens(pos).unwrap_or(amin)))
        } else if pick < 65 {
            ("random", (self.h(pos, 4242) % (u64::from(amax) + 1)) as i64)
        } else {
            ("shift", i64::from(rule) + shift)
        };
        n = n.clamp(i64::from(amin), i64::from(amax));
        if n == i64::from(rule) && mode != "zero" {
            // an explored draw differs from the rule's answer where the question allows it
            n = if n < i64::from(amax) { n + 1 } else { n - 1 }.clamp(i64::from(amin), i64::from(amax));
        }
        let n = n as u8;
        let (dec, _) = crate::choose::lead_decision(pos, choice, q, n).ok()?;
        Some((Decision { answer: dec.answer, memory: d.memory.clone() }, json!({"rule": rule, "tokens": n, "mode": mode})))
    }

    fn explore(&mut self, pos: &Position, choice: &Choice, q: &Q, c: Cls, d: Decision) -> Decision {
        let alt = if c == Cls::Lead {
            self.lead_alt(pos, choice, q, &d)
        } else {
            if unit(self.h(pos, c.salt())) >= self.rate(c) || choice.opts.len() < 2 {
                return d;
            }
            let rule = answer_index(&d.answer, q, choice, pos);
            let n = choice.opts.len();
            let mut i = (self.h(pos, 31) % (n as u64)) as usize;
            if Some(i) == rule {
                i = (i + 1) % n;
            }
            let label = |i: Option<usize>| i.and_then(|i| q.labels.get(i).cloned()).unwrap_or_default();
            Some((Decision { answer: Answer::Index(i), memory: d.memory.clone() }, json!({"rule": label(rule), "alt": label(Some(i)), "options": n})))
        };
        match alt {
            Some((dec, mut rec)) => {
                rec["kind"] = json!(c.name());
                rec["seat"] = json!(self.seat);
                rec["round"] = json!(pos.round());
                rec["decision"] = json!(pos.decisions());
                rec["subtype"] = json!(q.subtype);
                log(rec);
                dec
            }
            None => d,
        }
    }
}

/// `"tactic T / fleet F / strategy S"` -> (T, F, S).
fn split_of(label: &str) -> Option<(u32, u32, u32)> {
    let mut it = label.split(" / ");
    let t = it.next()?.strip_prefix("tactic ")?.trim().parse().ok()?;
    let f = it.next()?.strip_prefix("fleet ")?.trim().parse().ok()?;
    let s = it.next()?.strip_prefix("strategy ")?.trim().parse().ok()?;
    Some((t, f, s))
}

/// The own-seat "+1 tactic" split: the answer's (t, f, s) becomes (t+1, f-1, s) when f >= s, else (t+1, f, s-1) (the W5f review's arm).
#[must_use]
pub fn plus_tactic(rule: (u32, u32, u32)) -> Option<(u32, u32, u32)> {
    let (t, f, s) = rule;
    if f >= s { f.checked_sub(1).map(|f| (t + 1, f, s)) } else { s.checked_sub(1).map(|s| (t + 1, f, s)) }
}

/// The own-seat rule `own_split` (`docs/MCTS_OWNSEAT.md`; default on for the MCTS seats, [`crate::search::Config::own_split`]): at the
/// round-2 status redistribution (`status_redistribute_tokens`) the answer `d` becomes its split with one token moved to tactic, when
/// that split is an option; any other question, or no such option, keeps `d`. Logged as `own_split` in the harness's `xp_log`.
#[must_use]
pub fn own_split(pos: &Position, choice: &Choice, d: Decision) -> Decision {
    if pos.round() != 2 {
        return d;
    }
    let Some(q) = quest(pos) else { return d };
    if q.subtype != "status_redistribute_tokens" {
        return d;
    }
    let Some(ri) = answer_index(&d.answer, &q, choice, pos) else { return d };
    let Some(rule) = q.labels.get(ri).and_then(|l| split_of(l)) else { return d };
    let Some(want) = plus_tactic(rule) else { return d };
    let Some(ai) = q.labels.iter().position(|l| split_of(l) == Some(want)) else { return d };
    // Only a harness table (one installed by `set_table_xp`) drains the log; the server's seats must not grow it.
    if TABLE_XP.with(|t| !t.borrow().is_empty()) {
        log(json!({"kind": "own_split", "seat": choice.actor.0, "round": pos.round(), "decision": pos.decisions(), "rule": q.labels[ri], "alt": q.labels[ai]}));
    }
    Decision { answer: Answer::Index(ai), memory: d.memory }
}

impl SeatAgent for DiversityAgent {
    fn decide(&mut self, pos: &Position, choice: &Choice) -> Result<Decision, String> {
        let saved = self.tuning.map(|t| {
            let s = ti4_rule_bot::tuning::get();
            ti4_rule_bot::tuning::set(t);
            s
        });
        let out = (|| {
            let own = choice.actor.0 == self.seat;
            let cls = if own { quest(pos).and_then(|q| Cls::of(&q.subtype).map(|c| (q, c))) } else { None };
            let d = self.inner.decide(pos, choice)?;
            // A non-MCTS seat with `"own_split": true` (an MCTS seat applies its own setting inside the agent).
            let d = if own && self.own_split { own_split(pos, choice, d) } else { d };
            let d = match &cls {
                Some((q, c)) if self.rate(*c) > 0.0 || (*c == Cls::Lead && self.lead_pending.is_some()) => self.explore(pos, choice, q, *c, d),
                _ => d,
            };
            if self.xp.tally && let Some((q, c)) = &cls {
                let yesno = q.ids.iter().any(|i| i == "yes") && q.ids.iter().any(|i| i == "no");
                match c {
                    Cls::Lead if !yesno => self.lead_tally[usize::from(Self::rule_tokens(pos, &d, q, choice)).min(8)] += 1,
                    Cls::Split => {
                        if let Some(l) = answer_index(&d.answer, q, choice, pos).and_then(|i| q.labels.get(i)) {
                            *self.split_tally.entry(l.clone()).or_insert(0) += 1;
                        }
                    }
                    _ => {}
                }
            }
            if self.xp.leadlog && let Some((q, Cls::Lead)) = &cls {
                let yesno = q.ids.iter().any(|i| i == "yes") && q.ids.iter().any(|i| i == "no");
                let (_, max, avail, goods) = crate::choose::lead_max(pos).unwrap_or(("", -1, -1, -1));
                let seen = pos.seen_for(ti4_engine_core::Seat(self.seat));
                let (tac, st, fl) = seen.seat(ti4_engine_core::Seat(self.seat)).map_or((-1, -1, -1), |v| (v.tactic_tokens, v.strategic_tokens, v.fleet_tokens));
                let (amin, amax) = match choice.ask {
                    Ask::Production(PAsk::Purchase(a)) => (i64::from(a.min), i64::from(a.max)),
                    _ => (-1, -1),
                };
                self.lead_pts.push(json!([pos.round(), u8::from(yesno), Self::rule_tokens(pos, &d, q, choice), max, avail, goods, tac, st, fl, amin, amax]));
            }
            Ok(d)
        })();
        if let Some(s) = saved {
            ti4_rule_bot::tuning::set(s);
        }
        out
    }

    fn observe(&mut self, pos: &Position, applied: &Applied) {
        self.inner.observe(pos, applied);
    }
}


#[cfg(test)]
mod own_split_tests {
    #[test]
    fn plus_tactic_moves_one_token_to_tactic() {
        assert_eq!(super::plus_tactic((1, 3, 1)), Some((2, 2, 1)));
        assert_eq!(super::plus_tactic((1, 3, 0)), Some((2, 2, 0)));
        assert_eq!(super::plus_tactic((1, 1, 2)), Some((2, 1, 1)));
        assert_eq!(super::plus_tactic((3, 0, 0)), None);
        assert_eq!(super::split_of("tactic 1 / fleet 3 / strategy 1"), Some((1, 3, 1)));
    }

    /// The off switch of the table line: `"own_split": false` is kept (it overrides an MCTS seat's default) without switching the
    /// seat's wrapper on; `true` does.
    #[test]
    fn own_split_xp_flag() {
        let off = super::SeatXp::from_json(&serde_json::json!({"own_split": false})).unwrap();
        assert_eq!(off.own_split, Some(false));
        assert!(!off.any());
        let on = super::SeatXp::from_json(&serde_json::json!({"own_split": true})).unwrap();
        assert!(on.any());
        assert_eq!(super::SeatXp::from_json(&serde_json::json!({})).unwrap().own_split, None);
        super::set_table_xp(vec![None, Some(off)]);
        assert_eq!(super::seat_own_split(1), Some(false));
        assert_eq!(super::seat_own_split(0), None);
        assert!(super::seat_xp(1).is_none());
        super::set_table_xp(Vec::new());
    }
}

impl Drop for DiversityAgent {
    fn drop(&mut self) {
        if self.xp.leadlog {
            log(json!({"kind": "leadpts", "seat": self.seat, "pts": std::mem::take(&mut self.lead_pts), "cols": ["round", "yesno", "tokens", "max", "influence", "goods", "tactic", "strategic", "fleet", "ask_min", "ask_max"]}));
        }
        if self.xp.tally {
            log(json!({"kind": "tally", "seat": self.seat, "lead_tokens": self.lead_tally, "split": self.split_tally}));
        }
    }
}
