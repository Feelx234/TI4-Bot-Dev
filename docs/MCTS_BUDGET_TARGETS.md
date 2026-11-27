# Does a larger search budget give better training data? (branch mcts-budget-targets-1)

Question (2026-11-26): every warm / scratch net plateaus at about +12 pp prior-only win vs W5f (about 26-27 % league win). Would data generated with more
simulations per move (policy and value targets) lift the plateau? Run 2026-11-26 22:30 - 2026-11-27 07:30 Berlin, at most 4 threads, next to the live
generator. Scratch data in `/root/deploytmp/budget-targets/`; scripts in `tools/mcts/budget/` (`pipeline.sh`, `phase3.sh`; `analyze_targets.py` is part (a),
`held_rows.py` + `paired_held.py` + `seed_summary.py` + `bench_diff.py` + `h2h_stat.py` part (b)); small result files in `docs/mcts_budget_data/`.

## Summary (read this first)

1. **The simulation budget cannot be raised past ~2048 sims today.** `Config::max_nodes = 2048` (`crates/ti4-mcts/src/search.rs`) stops tree growth at 2048
   nodes and no seat key sets it. Measured: seconds per search grow 0.124 / 0.24 / 0.44 / 0.66 / 0.72 s for 256 / 512 / 1024 / 2048 / 4096 sims. So
   "4096" is the same search as "2048", and the earlier "1024/256 gives +0.4" and "deep" 1024/2048 reanalyse runs sat right at the cap. Anything above
   ~1024 sims needs `TI4_MAX_NODES` (added here, default unchanged) and costs linearly again.
2. **A larger budget does give better single-search targets, with diminishing returns, but the noise ceiling is high.** On 960 fixed positions
   (30 fresh games, all kinds) the argmax of ONE search agrees with the reference (mean of 4 searches at 4096/1024) 54 % (256/64), 57 % (512), 58 % (1024),
   62 % (2048); the reference's own single searches agree with the other three only 61 %. Root values are already stable (s.d. across repeats ~1 pp at every
   budget; bias to the reference 0.3 pp at 256, 0.06 pp at 2048). The gain per doubling is 1-2 pp of agreement, cost doubles.
3. **Training on it (equal records) is a small policy gain and no value gain.** Warm start from W5f on 250 games, same recipe, 3 training seeds: held-out
   policy CE against the reference, 4x minus 1x: -0.022 +- 0.014 (menu+activate -0.016 +- 0.028, draft -0.085 +- 0.074); 2x minus 1x +0.001 +- 0.013; the value
   head gets worse with 4x data (+0.0066 +- 0.0030 CE). Training-seed noise is tiny (CE s.d. 0.0006) but position sampling is not (+-0.014).
4. **Per unit of compute the extra budget loses or ties.** 4x data of 250 games costs the same worker-seconds as 1,000 games at 1x (16.8k vs 17.5k s):
   1x-1000 games: policy CE -0.018 +- 0.008 (4x-250: -0.022 +- 0.014) and value CE -0.0036 +- 0.0010 (4x: +0.0066 +- 0.0030). At 2x the same story
   (1x-500 games -0.011 +- 0.007 vs 2x-250 +0.001 +- 0.013).
5. **Strength does not follow.** Prior-only, 3,840 fresh seeds: vs three rule bots v10 every arm is within +-2.1 pp of W5f (64.6 %); head to head against W5f
   (two seats each) the arms land at 40.7-49.6 % with no ordering by budget (1x 49.6, 2x 40.7, 4x 45.3, 1x-500 46.5, 1x-1000 46.7; +-1.6 each). See section 4 for the
   training-seed replicates: [[REPLICATES]]
6. **Recommendation: do not raise the generator's budget for training data.** Keep 256/64 (the adaptive schedule stays); spend extra compute on more
   games and on several determinisations per decision, not on deeper single searches. Details and what is still open in section 6.

## 1. What was already known (read-only survey, before the run)

* **Play strength vs sims** (docs/MCTS_SCALING_RESULTS.md, docs/MCTS_ALPHA.md): 64/16 -> 256/64 is the big step; 1024/256 added only ~+0.4 points of win share
  in the scaling data. The alpha's "strong" level stays at 256/64. (Now explained: 1024 sims is where the 2048-node cap starts to bite.)
* **Round-deep search vs uniform u256** (docs/MCTS_ROUND_SEARCH_VS_U256.md, four seats of W5f at one table, 960 games): vs the 64/16 baseline u256 +10.5 +- 2.2 win
  points at 3.3x CPU, round-constant-128 +12.2 +- 2.2 at 4.3x, round-constant-40 +3.5 +- 2.0 at 1.4x; u256 - rndc128 = -1.7 +- 2.5. Play strength rises at the
  low end of the budget range and flattens above 256.
* **Agreement with a 1024/256 reference** (docs/mcts_speed_c/stab48-ref1024.md, 10,309 positions): argmax agreement with the 1024 choice: prior 57 %, 16/4 56 %,
  64/16 60 %, 256/64 71 %; regret (win-share points x100) 0.62 / 0.66 / 0.49 / 0.25. Median reference Q gap 0.6 pp: most positions are near ties.
* **Reanalyse lane** (docs/MCTS_REANALYSE.md, -2, -3): two searches of the same position (same net, budget, other seed) agree on the argmax only 62.7 % (256/64) and
  58.9 % (1024 vs 1024); relabelling 861 games with W5f 256/64 moved held CE toward the reference (-0.015) but not strength (paired -1.5 +- 3.6 vs original targets);
  averaged soft targets on split rows: CE -0.006, bench -1.7 +- 3.7. Conclusion then: "deep single searches are not the lever; determinisation noise dominates."
* **Not measured before:** (i) target quality against a reference with several determinisations averaged, per budget, separately from per-search noise;
  (ii) a training test in which the generation budget is the only difference, on equal records AND on equal compute; (iii) that the tree cap makes budgets
  above ~2048 meaningless.

## 2. Design

**Fresh seeds only** (none in the v5d tables or earlier benches; the rotating eval of `loop_v5d.py` uses 7,000,000+10,000k, so this study starts at 7,500,000):
held games 7,600,000+ (30), training games 7,500,000+ (1,000, `seed % 20 == 19` skipped), prior-only benches 7,700,000+ (rule bots, 3,840), head to head
7,800,000+ (3,840). **Opponent set (fixed, named):** W5f seats (`mcts:net=reach-w5f,...,hgate=1,reach=1`, the generator's plain seat key `gumbel=1,full=0.25,
waste=both,wpen=0.02,wmove=1`) at places p and p+2 against two `rulebot-v10` seats, te cards, no Support trades, bot version 10 with leadership multi: the
generator binary `bin-speed/mcts_tables`. Records are v5 features, 13 kinds (W5f's layout), plus the answer log; `source=budget-targets-<arm>` is the arm's
directory and result ids (`bt-<arm>-<seed>`), so the games can enter training later (shards in `/root/deploytmp/budget-targets/gen/{1x,2x,4x}/shards`, same
format as the generator's).

**(a) Target quality on fixed positions.** 960 rows (stratified: menu 200, activate 120, draft 80, secondary 120, closing 120, move 120, other kinds 200) of the 30 held
games; each searched again with `mcts_reanalyse` (rows from the answer log, `--rows`, one search per run, 4 salts = 4 root determinisations / Gumbel draws) at
256/64, 512/128, 1024/256, 2048/512 and 4096/1024 (full = fast/4, Move/Closing halved as in play). Reference = mean policy and root value of the four 4096/1024
searches. Metrics per budget: argmax agreement of a single search with the reference argmax, reference mass on the option a single search picks, pairwise
agreement between repeats (target noise), total variation of a single search / of the mean of the 4 repeats to the reference, and root-value s.d. / bias.
The reference's own leave-one-out numbers (one of its 4 searches against the mean of the other 3) are the ceiling.

**(b) Paired training test.** Arms (same recipe: warm start from W5f, lr 3e-4, imitation 0.10/0.05 of the v7 data, 300,000 samples = 1,171 steps, 3 threads,
`train_budget.sh` = `train_arm.sh` of the reanalyse lane; three training seeds 0/1/2): `1x-N` (250 games at 256/64), `2x-N` (the same 250 seeds at 512/128), `4x-N` (1024/256),
`1x-2N` (500 games at 256/64) and `1x-4N` (1,000 games at 256/64). 4x-N and 1x-4N cost the same compute (table below); 2x-N and 1x-2N too. Measures: held-out policy CE / top-1 /
probability on the reference argmax against the reference targets (the 960 rows above, held games never in training), value CE of the win head against the TD
target on all 2,806 held rows; prior-only strength (sims=1/1, i.e. the net's own pick) in two benches: vs three rule bots v10 (3,840 seeds, place (i/24)%4), and head to head vs
W5f (two seats of the arm, two of W5f, 3,840 seeds, places alternate).

## 3. Results (a): target quality

960 rows, mean +- SE over rows. "agree" = single search argmax equals reference argmax; "mass" = reference mass on the single search's pick; "self" = pairwise argmax agreement
between the 4 repeats of that budget; "TV1" = TV of one search to the reference, "TV4" = TV of the mean of the 4 repeats to the reference; "v sd" = s.d. of the root value (win share) over the 4 repeats;
"v mae" = |mean of 4 - reference mean| of the root value. Seconds are per row-search on the loaded box (load ~19).

| budget | s/search | agree | mass | self | TV1 | TV4 | v sd | v bias | v mae(4) |
|---|---|---|---|---|---|---|---|---|---|
| 256/64 | 0.124 | 0.543 +- .013 | 0.516 +- .011 | 0.676 | 0.474 | 0.364 | 0.0079 | +0.0031 | 0.013 |
| 512/128 | 0.240 | 0.566 +- .013 | 0.540 +- .011 | 0.673 | 0.450 | 0.330 | 0.0085 | +0.0024 | 0.010 |
| 1024/256 | 0.437 | 0.578 +- .012 | 0.552 +- .010 | 0.644 | 0.440 | 0.297 | 0.0092 | +0.0017 | 0.007 |
| 2048/512 | 0.660 | 0.616 +- .011 | 0.578 +- .010 | 0.612 | 0.417 | 0.248 | 0.0100 | +0.0006 | 0.005 |
| 4096/1024 (reference, leave-one-out) | 0.724 | 0.614 +- .013 | 0.583 +- .011 | 0.586 | 0.410 | - | 0.0112 | 0 | - |

Reading: (1) 2048 and 4096 are the same search (same cost, same quality; the 2048-node cap, see summary 1), and a single 2048 search is as close to the
reference as one reference search is to the others: the ceiling is reached there. (2) Single-search agreement rises ~1.5-2 pp per doubling, +7 pp in total from 256 to 2048 at
5.3x the time (0.124 -> 0.66 s). (3) Self-agreement FALLS with budget (0.68 -> 0.61): deeper searches commit less hard, their improved policy is more spread. (4) Value is not the
problem: the root value is stable to ~1 pp at every budget and 256's bias is 0.3 pp; value targets gain almost nothing from more sims. (5) The 8 repeats-per-cost comparison:
the MEAN of 4 searches at 256/64 (cost 4 x 0.124 = 0.50 s) has TV 0.364 to the reference, better than one 1024/256 search (0.44 s, TV 0.440), and argmax agreement of that mean
(0.584) equals one 1024/256 search (0.578): per unit of compute repeats with other determinisations are at least as good as depth for policy targets (caveat: a mean is smoother than a
single search, so TV is biased in its favour; the argmax comparison is the fair one and is a tie).

By group (agree single search, 256 / 512 / 1024 / 2048; reference leave-one-out ceiling): menu+activate .53 / .58 / .58 / .60 (.55); draft .60 / .71 / .75 / .78 (.76); move .72 / .73 / .73 / .78
(.77); closing .42 / .39 / .42 / .48 (.45); **secondary .44 / .44 / .45 / .49 (.64)**. Secondary is the odd one: a 256 search is very self-consistent (0.86) yet agrees with the deep reference only 44 %:
a stable, budget-dependent bias, not noise (a deeper search overturns it; the secondary decision is prior-dominated at low budgets). Draft is where more sims help most (agree +17 pp
256 -> 2048, 80 rows). Closing is noise-bound at every budget (reference ceiling 0.45).

[[DEEP]]

## 4. Results (b): paired training test

Cost to generate (worker-seconds on the 4-worker, load ~19 box, from `results.jsonl`; `cost.py`): 1x 17.7 s/game (0.186 s per recorded row), 2x 35.5 s/game (0.369), 4x 67.3 s/game
(0.688): cost per record rises x2.0 and x3.7. Rows per game ~95 (one record per full search of the two W5f seats), the same for all budgets.
250 games: 1x 4.4 ks, 2x 8.9 ks, 4x 16.8 ks; 1,000 games at 1x: 17.5 ks.

Held-out numbers (960 reference rows; 2,806 value rows). Mean over three training seeds; the difference column is the seed-averaged paired difference to `1x-N` with 95 %
cluster-bootstrap intervals over the 30 held games (training-seed s.d. of the mean CE is 0.0005-0.0012, so the intervals are dominated by position sampling):

| arm | games x budget | compute (ks) | policy CE vs reference (mean of seeds) | dCE vs 1x-N | dTop1 pp | dP(ref argmax) pp | value CE | dValue CE |
|---|---|---|---|---|---|---|---|---|
| W5f (init) | - | - | 1.2675 | +0.0023 +- 0.0176 | +0.3 +- 1.7 | -1.20 +- 0.49 | 0.8657 | +0.0020 +- 0.0011 |
| 1x-N | 250 x 256/64 | 4.4 | 1.2652 | - | - | - | 0.8637 | - |
| 2x-N | 250 x 512/128 | 8.9 | 1.2665 | +0.0012 +- 0.0125 | +0.6 +- 1.7 | +0.11 +- 0.44 | 0.8640 | +0.0003 +- 0.0021 |
| 4x-N | 250 x 1024/256 | 16.8 | 1.2435 | **-0.0217 +- 0.0138** | +0.4 +- 1.9 | +0.01 +- 0.64 | 0.8703 | **+0.0066 +- 0.0030** |
| 1x-2N | 500 x 256/64 | 8.8 | 1.2548 | -0.0105 +- 0.0068 | -0.6 +- 1.2 | -0.23 +- 0.24 | 0.8615 | -0.0022 +- 0.0010 |
| 1x-4N | 1000 x 256/64 | 17.5 | 1.2478 | -0.0175 +- 0.0084 | +0.7 +- 1.2 | -0.25 +- 0.27 | 0.8602 | **-0.0036 +- 0.0010** |

By kind (dCE vs 1x-N, see `docs/mcts_budget_data/seed_summary.txt`): the 4x gain sits in draft (-0.085 +- 0.074) and menu+activate (-0.016 +- 0.028), nowhere else
(secondary -0.018 +- 0.035, closing +0.002 +- 0.010, move -0.005 +- 0.033); the equal-compute 1x-1000 games gain is menu+activate -0.025 +- 0.016, closing -0.006 +- 0.009, move -0.011 +- 0.025.

Prior-only strength, 3,840 fresh seeds each (seed 0 nets; paired to W5f on the same seeds for the rule-bot bench):

| net | vs 3 rule bots v10: win % | paired vs W5f (pp) | VP | head to head vs W5f: win share of the two net seats (50 = equal) | VP diff |
|---|---|---|---|---|---|
| W5f | 64.6 | - | 8.84 | 50 (by construction) | - |
| 1x-N | 62.5 | -2.2 +- 2.1 | 8.83 | 49.6 +- 1.6 | +0.06 +- 0.09 |
| 2x-N | 64.5 | -0.2 +- 2.0 | 8.83 | 40.7 +- 1.6 | -0.75 +- 0.09 |
| 4x-N | 64.0 | -0.7 +- 2.0 | 8.78 | 45.3 +- 1.6 | -0.44 +- 0.09 |
| 1x-2N | 63.3 | -1.4 +- 2.0 | 8.82 | 46.5 +- 1.6 | -0.22 +- 0.09 |
| 1x-4N | 65.5 | +0.9 +- 2.0 | 8.91 | 46.7 +- 1.6 | -0.29 +- 0.09 |

[[REPLICATES]]

Reading: the held CE difference of 4x data is real-looking but small (-0.022 +- 0.014, ~1.7 % of the CE) and comes with a worse value head; 1x data with 4x the games gets the same policy CE and a better
value head for the same compute. In play nothing is separable from noise vs rule bots (all within +-2.1 of W5f); head to head vs W5f every fine-tune is at or below W5f and the ordering has no relation
to the generation budget (2x lowest, 1x highest): the dominant effect is the drift of a warm start on a few hundred games (as in the reanalyse lane arms, -2 to -3.5 pp), not the budget.

## 5. Cost per record and per unit of gain

* One record costs 0.186 / 0.369 / 0.688 worker-s at 256 / 512 / 1024 sims (x1, x2.0, x3.7). Target-quality gain per doubling: +1.5-2 pp single-search agreement with the deep reference, TV to the
  reference -0.02 to -0.03, value unchanged.
* Equal compute (4x-N vs 1x-4N): same policy CE (-0.022 vs -0.018, intervals +-0.014 / +-0.008), value CE 0.0066 worse vs 0.0036 better, strength tie. No gain per compute from depth.
* Equal records the 4x arm is better on the policy CE (-0.022) by a margin of 1.6 standard errors for 3.8x the cost: to be worth it per compute the gain would have to be 3.8x
  what 1x gets from 3.8x the data (-0.018): it is not.
* More sims past 2048 are free of effect today because of the node cap; with `TI4_MAX_NODES` raised they cost linearly. See [[DEEP]].

## 6. Recommendation

1. **Do not raise the budget of the training-data generator.** Keep 256/64 for menu/activate/draft/secondary and the adaptive 16/4 for minor kinds. 4x budget costs 3.7x per record for a
   policy-CE gain (-0.022 +- 0.014) that 4x the games match (-0.018 +- 0.008) and a worse value head; 2x gives nothing measurable. No budget above ~1024 is meaningful without raising `max_nodes`.
2. **Where more budget does help**, if a single decision kind is to get it: draft (single-search agreement 60 % -> 75 % from 256 to 1024, the biggest rise; the only kind where the 4x arm shows a
   visible CE gain, -0.085 +- 0.074 on 80 rows, not significant) and menu/activate (+4-5 pp agreement 256 -> 1024). It does nothing for closing (noise-bound), secondary (needs a different fix: it is a
   stable bias, not noise) or the value targets.
3. **If target quality is the aim, buy determinisations, not depth:** four 256/64 searches with other roots, averaged, match one 1024/256 search on argmax agreement and beat it on TV at the same cost
   (section 3); that is the lever the reanalyse lane named (docs/MCTS_REANALYSE.md) and it has never been tried in the generator. A test at equal cost belongs here: generator seats that average
   K=4 searches (soft targets on split rows) vs one 4x search, same recipe as section 4.
4. Do not read the plateau as a budget problem: warm starts from W5f on 250-1,000 games land at or below W5f head to head whatever the budget (40.7-49.6 %), and the held CE of all arms is within 0.02 of W5f's.

## 7. Caveats

* Small training sets (250-1,000 games, 300k samples): the arms measure the effect of target quality on a short fine-tune, not on a full-scale loop with ~10k games; a large-scale effect that
  only appears with the net's capacity used up is not excluded.
* One net (W5f), one generator seat key, one map; opponents are two rule bots and the other W5f seat.
* The reference is the same net's deep search: "closer to the reference" is self-consistency, not strength. Strength is measured only by the prior-only benches.
* Held CE uses 960 rows of 30 games: +-0.014 on the 4x vs 1x difference; held games, rows and bench seeds are all fresh (never in training or the v5d tables).
* Prior-only play (sims=1/1) is the net's own pick; the nets were not benchmarked with search.

## 8. Reproduce

```
cd /root/TI4-Bot-Dev/<worktree>   # branch mcts-budget-targets-1 (needs the mcts_reanalyse bin: cargo build --release -p ti4-mcts --features tools --bin mcts_reanalyse)
bash tools/mcts/budget/pipeline.sh     # tables, 30 held games, part (a), generation 1x/2x/4x (+750 more 1x), training, held eval, 640-seed benches   (about 5 h at 4 threads)
bash tools/mcts/budget/phase3.sh       # remaining h2h, replicates' h2h, TI4_MAX_NODES deep reference   (stages are resumable; markers in /root/deploytmp/budget-targets/done)
# analyses: analyze_targets.py (a), held_rows.py + seed_summary.py (held), bench_diff.py / h2h_stat.py (benches), cost.py
```
