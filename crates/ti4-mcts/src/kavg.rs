//! K-averaged search (seat key `kavg=K`, docs/MCTS_GENERATION_TEACHER_KNOBS.md): the K independent searches of one decision combined
//! into one [`SearchResult`]: the mean improved policy (the played move's distribution and the recorded policy target), the mean prior,
//! the summed visits, the visit-weighted Q, the mean root value; the played candidate drawn from the mean policy as the single search
//! draws (Gumbel-max over the candidates some search visited) or its argmax.

use ti4_engine_core::choice::Choice;
use ti4_engine_search::chance::SearchRng;

use crate::search::SearchResult;
use crate::value::SEATS;

/// The sub-seed of averaged search `j` of a decision (`j = 0..K`; each drives its own determinisation, chance and Gumbel streams).
#[must_use]
pub fn sub_seed(seed: u64, j: usize) -> u64 {
    (seed ^ (j as u64 + 1).wrapping_mul(0xd1b5_4a32_d192_ed03)).rotate_left(17).wrapping_mul(0x9e37_79b9_7f4a_7c15)
}

/// Whether two results of the same decision are over the same root candidates (a fused root: the same pairs).
fn same_root(a: &SearchResult, b: &SearchResult) -> bool {
    a.cands == b.cands && a.fused.as_ref().map(|f| (&f.firsts, &f.pairs)) == b.fused.as_ref().map(|f| (&f.firsts, &f.pairs))
}

/// Combine the K results of one decision (`rs` non-empty). `rng` draws the pick's Gumbel noise (one draw per candidate, always), scaled by
/// `gumbel_scale`; `argmax`: no noise. `None` in the second slot: the results were over the same candidates; `Some(())`: they were not
/// (a fused root whose pairs differed between determinisations) and the first result is returned unchanged.
///
/// # Errors
/// No results, or a chosen candidate without a pick.
pub fn average(mut rs: Vec<SearchResult>, choice: &Choice, rng: &mut SearchRng, gumbel_scale: f32, argmax: bool) -> Result<(SearchResult, bool), String> {
    if rs.is_empty() {
        return Err("kavg: no search result".to_owned());
    }
    if rs.len() == 1 || rs.iter().any(|r| !same_root(&rs[0], r)) {
        let mismatch = rs.len() > 1;
        return Ok((rs.swap_remove(0), mismatch));
    }
    let k = rs[0].cands.len();
    let n = rs.len() as f32;
    let mut policy = vec![0.0f32; k];
    // `tcscale=`: the play policies averaged too (the pick follows them, the target is `policy`).
    let mut play = rs.iter().all(|r| r.play_policy.is_some()).then(|| vec![0.0f32; k]);
    let mut prior = vec![0.0f32; k];
    let mut visits = vec![0u32; k];
    let mut qw = vec![0.0f64; k];
    let mut root_value = [0.0f32; SEATS];
    let mut out = rs[0].clone();
    out.stats = crate::search::Stats::default();
    out.sims = 0;
    out.attempted = 0;
    out.budget = 0;
    for r in &rs {
        for a in 0..k {
            policy[a] += r.policy[a] / n;
            if let (Some(p), Some(rp)) = (play.as_mut(), r.play_policy.as_ref()) {
                p[a] += rp[a] / n;
            }
            prior[a] += r.prior[a] / n;
            visits[a] += r.visits[a];
            if r.visits[a] > 0 {
                qw[a] += f64::from(r.visits[a]) * f64::from(r.q[a]);
            }
        }
        for (s, v) in root_value.iter_mut().enumerate() {
            *v += r.root_value[s] / n;
        }
        out.stats.add(&r.stats);
        out.sims += r.sims;
        out.attempted += r.attempted;
        out.budget += r.budget;
    }
    let q: Vec<f32> = (0..k).map(|a| if visits[a] > 0 { (qw[a] / f64::from(visits[a])) as f32 } else { f32::NAN }).collect();
    let g: Vec<f32> = (0..k).map(|_| crate::gumbel::gumbel(rng) * gumbel_scale).collect();
    let visited: Vec<usize> = (0..k).filter(|a| visits[*a] > 0).collect();
    let pool = if visited.is_empty() { (0..k).collect() } else { visited };
    let pp = play.as_ref().unwrap_or(&policy);
    let score = |a: usize| pp[a].max(1e-30).ln() + if argmax { 0.0 } else { g[a] };
    let chosen = pool.iter().copied().max_by(|a, b| score(*a).total_cmp(&score(*b)).then(b.cmp(a))).unwrap_or(0);
    out.chosen = chosen;
    out.option = out.cands[chosen];
    out.pick = choice.pick(out.option).ok_or("kavg: the chosen option has no pick")?;
    out.second = out.fused.as_ref().and_then(|f| f.second(chosen));
    out.policy = policy;
    out.play_policy = play;
    out.prior = prior;
    out.visits = visits;
    out.q = q;
    out.root_value = root_value;
    Ok((out, false))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::search::Stats;
    use ti4_engine_search::{Node, mcts_spec, start};
    use ti4_mcts_features::kind::{TreeKind, tree_kind_of};

    fn result(cands: &[usize], policy: &[f32], visits: &[u32], q: &[f32], rv: [f32; 4], choice: &Choice) -> SearchResult {
        SearchResult {
            second: None,
            fused: None,
            chosen: 0,
            option: cands[0],
            pick: choice.pick(cands[0]).unwrap(),
            actor: choice.actor.0,
            kind: tree_kind_of(choice).unwrap_or(TreeKind::Menu),
            cands: cands.to_vec(),
            policy: policy.to_vec(),
            play_policy: None,
            prior: vec![1.0 / cands.len() as f32; cands.len()],
            visits: visits.to_vec(),
            q: q.to_vec(),
            root_value: rv,
            sims: visits.iter().sum::<u32>() as usize,
            attempted: visits.iter().sum::<u32>() as usize,
            budget: 16,
            full: true,
            stats: Stats { searches: 1, sims: 16, ..Stats::default() },
        }
    }

    /// A question with 3+ options of a real game.
    fn a_choice() -> Choice {
        let pos = start(&mcts_spec(3)).unwrap();
        match pos.node() {
            Node::Decide(c) if c.opts.as_slice().len() >= 3 => c.clone(),
            _ => panic!("the first question has 3+ options"),
        }
    }

    #[test]
    fn the_average_is_the_mean_policy_and_the_argmax_pick() {
        let c = a_choice();
        let cands = [0usize, 1, 2];
        let a = result(&cands, &[0.6, 0.3, 0.1], &[10, 6, 0], &[0.5, 0.4, f32::NAN], [0.4, 0.2, 0.2, 0.2], &c);
        let b = result(&cands, &[0.2, 0.7, 0.1], &[4, 12, 0], &[0.3, 0.6, f32::NAN], [0.2, 0.4, 0.2, 0.2], &c);
        let (r, mismatch) = average(vec![a, b], &c, &mut SearchRng::at(1, &[2]), 1.0, true).unwrap();
        assert!(!mismatch);
        assert!((r.policy[0] - 0.4).abs() < 1e-6 && (r.policy[1] - 0.5).abs() < 1e-6 && (r.policy[2] - 0.1).abs() < 1e-6, "{:?}", r.policy);
        assert_eq!(r.visits, vec![14, 18, 0]);
        assert!((r.q[0] - (10.0 * 0.5 + 4.0 * 0.3) / 14.0).abs() < 1e-6 && r.q[2].is_nan());
        assert!((r.root_value[0] - 0.3).abs() < 1e-6 && (r.root_value[1] - 0.3).abs() < 1e-6);
        assert_eq!((r.chosen, r.option), (1, 1));
        assert_eq!(r.pick, c.pick(1).unwrap());
        assert_eq!((r.sims, r.budget, r.stats.searches, r.stats.sims), (32, 32, 2, 32));
    }

    #[test]
    fn the_sampled_pick_follows_the_mean_policy_over_the_visited_candidates() {
        let c = a_choice();
        let cands = [0usize, 1, 2];
        let a = result(&cands, &[0.7, 0.1, 0.2], &[10, 6, 0], &[0.5, 0.4, f32::NAN], [0.25; 4], &c);
        let mut counts = [0usize; 3];
        let mut rng = SearchRng::at(9, &[1]);
        for _ in 0..4000 {
            let (r, _) = average(vec![a.clone(), a.clone()], &c, &mut rng, 1.0, false).unwrap();
            counts[r.chosen] += 1;
        }
        // Candidate 2 was never visited: never played. The others in proportion 0.7 : 0.1 (= 0.875 : 0.125).
        assert_eq!(counts[2], 0);
        let share = counts[0] as f64 / 4000.0;
        assert!((share - 0.875).abs() < 0.03, "{counts:?}");
    }

    #[test]
    fn different_candidates_keep_the_first_result() {
        let c = a_choice();
        let a = result(&[0, 1], &[0.6, 0.4], &[3, 1], &[0.5, 0.4], [0.25; 4], &c);
        let b = result(&[0, 2], &[0.6, 0.4], &[3, 1], &[0.5, 0.4], [0.25; 4], &c);
        let (r, mismatch) = average(vec![a, b], &c, &mut SearchRng::at(1, &[2]), 1.0, false).unwrap();
        assert!(mismatch);
        assert_eq!((r.cands.clone(), r.sims), (vec![0, 1], 4));
    }

    #[test]
    fn sub_seeds_differ() {
        let s: std::collections::BTreeSet<u64> = (0..16).map(|j| sub_seed(42, j)).collect();
        assert_eq!(s.len(), 16);
        assert!(!s.contains(&42));
    }
}
