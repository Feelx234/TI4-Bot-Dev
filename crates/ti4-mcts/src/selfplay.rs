//! Self-play recording (lane L8, `docs/L8_RESUME.md`; plan `docs/MCTS_BOT_PLAN.md` 4.2).
//!
//! * [`Recorder`]: kept by an [`crate::MctsAgent`]; notes every search of its seat (decision count, round, the root value) and, for the
//!   **full** searches of the playout cap (KataGo: only those are training targets), the features of the root (`ti4-mcts-features`,
//!   the actor's `Seen` of the real game: the determinised root shows the seat the same), the improved policy of the Gumbel search
//!   spread over the question's options (0 outside the candidates), and the meta.
//! * [`td_lambda`]: the value target `G_t = (1 - lambda) V_{t+1} + lambda G_{t+1}` over the seat's next searched root values (all
//!   searches, full and fast), ending in the outcome (`G` of the last search = the outcome).
//! * [`Recorder::finish`]: the game's records with their value targets (TD(lambda), absolute seats) and the final points, into a
//!   [`ShardWriter`] (rotated to the actor there) and the outcome alone as the optional `zo` column (diagnostics).

use ti4_engine_core::choice::Choice;
use ti4_engine_search::Position;
use ti4_mcts_features::encode::{self, Encoder};
use ti4_mcts_features::shard::{Meta, Record, ShardWriter};

use crate::search::SearchResult;
use crate::value::{SEATS, Value};

/// The feature version the recorders write: `MCTS_RECORD_FEATURES` (2 or 3), default the latest ([`encode::FEATURE_VERSION`]).
#[must_use]
pub fn features_version_from_env() -> u32 {
    std::env::var("MCTS_RECORD_FEATURES").ok().and_then(|v| v.parse().ok()).filter(|v| encode::Layout::of(*v).is_some()).unwrap_or(encode::FEATURE_VERSION)
}

/// One search of the seat.
#[derive(Debug, Clone)]
pub struct Sample {
    pub decisions: usize,
    pub round: u32,
    /// The root's value (absolute seats, normalised to sum 1).
    pub root_value: Value,
    pub full: bool,
    /// The fractional-round clock of the seat at the search (`Position::clock_t`).
    pub t: f32,
    /// The training record of a full search (features, policy target, meta; outcome columns filled at the end).
    pub record: Option<Record>,
}

/// The recorder of one seat in one game.
pub struct Recorder {
    pub game: u64,
    pub seed: u64,
    /// The net generation that plays (meta `net`).
    pub net: u32,
    pub samples: Vec<Sample>,
    /// Record the fast searches' features too (off: KataGo's playout cap, only full searches are targets).
    pub record_fast: bool,
    /// Column names (taken once, for `schema.json`).
    pub names: Option<[Vec<String>; 5]>,
    enc: Encoder,
    version: u32,
}

impl Recorder {
    #[must_use]
    pub fn new(game: u64, seed: u64, net: u32) -> Self {
        Self::with_version(game, seed, net, features_version_from_env())
    }

    /// A recorder that writes the records of a feature version (2 or 3).
    #[must_use]
    pub fn with_version(game: u64, seed: u64, net: u32, version: u32) -> Self {
        Self { game, seed, net, samples: Vec::new(), record_fast: false, names: None, enc: Encoder::with_version(version), version }
    }

    /// Note a search of the question `choice` at the real position `pos`.
    pub fn note(&mut self, pos: &Position, choice: &Choice, r: &SearchResult) {
        let sum: f32 = r.root_value.iter().sum();
        let root_value = if sum > 0.0 { r.root_value.map(|v| v / sum) } else { [0.25; SEATS] };
        let mut sample = Sample { decisions: pos.decisions(), round: pos.round(), root_value, full: r.full, t: pos.clock_t(usize::from(choice.actor.0)), record: None };
        if (r.full || self.record_fast)
            && let Some(seen) = pos.seen()
        {
            let mut enc = self.enc.encode(&seen, choice);
            if self.names.is_none() {
                self.names = Some(encode::column_names_v(&seen, choice, self.version));
            }
            let mut pi = vec![0.0; enc.k()];
            for (c, p) in r.cands.iter().zip(&r.policy) {
                if let Some(slot) = pi.get_mut(*c) {
                    *slot = *p;
                }
                // A candidate outside the filter's mask (none expected: the candidates are the filter's options) is put back.
                if let Some(m) = enc.mask.get_mut(*c) {
                    *m = true;
                }
            }
            let mut rel = [0u8; SEATS];
            for (i, s) in encode::relative_seats(&seen, choice.actor).iter().take(SEATS).enumerate() {
                rel[i] = s.0;
            }
            let meta = Meta {
                game: self.game,
                seed: self.seed,
                round: pos.round(),
                actor: choice.actor.0,
                faction: enc.seat_fac.first().copied().unwrap_or(-1),
                ask_kind: enc.ask_kind,
                tree_kind: i8::try_from(r.kind.index()).unwrap_or(-1),
                smart: true,
                picked: u16::try_from(r.option).unwrap_or(u16::MAX),
                decision: u32::try_from(pos.decisions()).unwrap_or(u32::MAX),
                net: self.net,
                sims: u32::try_from(r.budget).unwrap_or(u32::MAX),
                rel,
                played: u16::try_from(r.option).unwrap_or(u16::MAX),
                noise: false,
            };
            sample.record = Some(Record { enc, pi, meta });
        }
        self.samples.push(sample);
    }

    /// Records noted so far (full searches).
    #[must_use]
    pub fn records(&self) -> usize {
        self.samples.iter().filter(|s| s.record.is_some()).count()
    }

    /// The game ended with the absolute outcome `z` and points `vp`: the value targets (TD(`lambda`) over the root values, the outcome
    /// with `lambda = 1`) of every record, into `w`. Returns the records written and their mean |target - outcome| (how far the
    /// bootstrap moves the targets).
    pub fn finish(&mut self, z: &Value, vp: &[f32], lambda: f32, w: &mut ShardWriter) -> (usize, f64) {
        if w.names.is_none() {
            w.names.clone_from(&self.names);
        }
        let values: Vec<Value> = self.samples.iter().map(|s| s.root_value).collect();
        let targets = td_lambda(&values, z, lambda);
        let (mut n, mut gap) = (0usize, 0.0f64);
        for (s, g) in self.samples.drain(..).zip(targets) {
            if let Some(r) = s.record {
                gap += g.iter().zip(z).map(|(a, b)| f64::from((a - b).abs())).sum::<f64>();
                w.push_finished(r, &g, vp, Some(z));
                n += 1;
            }
        }
        (n, if n > 0 { gap / n as f64 } else { 0.0 })
    }
}

impl Recorder {
    /// The game of a SOLO seat ended (`docs/MCTS_SOLO.md`): the value target of every record is the discounted victory `gamma^(t_win - t)` for the
    /// seat (the fractional-round clock; `t_win` `None`: the seat did not win, censored at the cap: `gamma^(cap + 2 - t)`), the other seats share the
    /// rest. Maximising it minimises the expected time to victory (a risk-seeking discount: exp utility of the remaining time). Outcome only
    /// (no bootstrap). Returns the records written.
    pub fn finish_time(&mut self, gamma: f32, t_win: Option<f32>, cap: f32, seat: u8, vp: &[f32], w: &mut ShardWriter) -> usize {
        if w.names.is_none() {
            w.names.clone_from(&self.names);
        }
        let mut n = 0;
        let mut zo = [0.0; SEATS];
        zo[usize::from(seat).min(SEATS - 1)] = f32::from(t_win.is_some());
        for s in self.samples.drain(..) {
            if let Some(r) = s.record {
                let rem = t_win.map_or(cap + 2.0 - s.t, |tw| tw - s.t).max(0.0);
                let za = gamma.powf(rem);
                let mut g = [(1.0 - za) / (SEATS as f32 - 1.0); SEATS];
                g[usize::from(seat).min(SEATS - 1)] = za;
                w.push_finished(r, &g, vp, Some(&zo));
                n += 1;
            }
        }
        n
    }
}

/// TD(`lambda`) targets of a seat's searches: `values[t]` the root value of search `t` (absolute), `outcome` the game's. `G_{n-1}` is
/// the outcome, `G_t = (1 - lambda) values[t + 1] + lambda G_{t + 1}`: each search's target looks at the later searches and the end,
/// never at its own root value. `lambda = 1` is the outcome everywhere, `lambda = 0` the next root value. Each target sums to 1 when
/// the inputs do.
#[must_use]
pub fn td_lambda(values: &[Value], outcome: &Value, lambda: f32) -> Vec<Value> {
    let n = values.len();
    let mut out = vec![*outcome; n];
    let mut g = *outcome;
    for t in (0..n.saturating_sub(1)).rev() {
        let next = values[t + 1];
        for k in 0..SEATS {
            g[k] = (1.0 - lambda) * next[k] + lambda * g[k];
        }
        out[t] = g;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn td_lambda_ends_in_the_outcome_and_mixes_the_next_values() {
        let z = [1.0, 0.0, 0.0, 0.0];
        let v = [[0.25; 4], [0.5, 0.5, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0]];
        // lambda 1: the outcome everywhere; lambda 0: the next root value (the last one the outcome).
        assert_eq!(td_lambda(&v, &z, 1.0), vec![z; 3]);
        assert_eq!(td_lambda(&v, &z, 0.0), vec![v[1], v[2], z]);
        // lambda 0.5 by hand: G2 = z; G1 = 0.5 v2 + 0.5 z = [0.5, 0.5, 0, 0]; G0 = 0.5 v1 + 0.5 G1 = [0.5, 0.5, 0, 0].
        let g = td_lambda(&v, &z, 0.5);
        assert_eq!(g[2], z);
        assert_eq!(g[1], [0.5, 0.5, 0.0, 0.0]);
        assert_eq!(g[0], [0.5, 0.5, 0.0, 0.0]);
        for t in &g {
            assert!((t.iter().sum::<f32>() - 1.0).abs() < 1e-6);
        }
        assert!(td_lambda(&[], &z, 0.9).is_empty());
        assert_eq!(td_lambda(&[[0.25; 4]], &z, 0.0), vec![z]);
    }
}
