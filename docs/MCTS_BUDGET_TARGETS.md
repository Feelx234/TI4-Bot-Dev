# Does a larger search budget give better training data? (branch mcts-budget-targets-1)

Question (2026-11-26): every warm / scratch net plateaus at about +12 pp prior-only win vs W5f (about 26-27 % league win). Would data generated with more
simulations per move (policy and value targets) lift the plateau? Run 2026-11-26 22:30 - 2026-11-27 07:15 Berlin, at most 4 threads, next to the live
generator. Scratch data in `/root/deploytmp/budget-targets/`; scripts in `tools/mcts/budget/` (`pipeline.sh`, `phase3.sh`, `controls.sh`, `rerun_held8192.sh`; analyses
`analyze_targets.py`, `held_rows.py`, `paired_held.py`, `seed_summary.py`, `bench_diff.py`, `h2h_stat.py`, `cost.py`); result files in `docs/mcts_budget_data/`.

## Summary (read this first)

1. **No budget above ~1024 sims is usable today, and the 2048-node tree cap was invisible until now.** `Config::max_nodes = 2048` (`crates/ti4-mcts/src/search.rs`) stops
   tree growth; no seat key sets it. Seconds per search: 0.124 / 0.24 / 0.44 / 0.66 / 0.72 s at 256 / 512 / 1024 / 2048 / 4096 sims (flat from 2048), 3.7 s at 8192 once the cap
   is lifted (`TI4_MAX_NODES=20000`, new env var, default unchanged). Capped searches are not just "the same as 2048": against an uncapped 8192 reference the capped
   4096/1024 search agrees LESS (53 %) than a 256/64 search (58 %), worst on secondary (43 % vs 80 %). Earlier "deep" runs (1024/256 relabels, the +0.4 point of the scaling lane) sat
   at the edge of the cap.
2. **256 -> 1024 sims improves a single search's target by +3 pp argmax agreement with the uncapped reference (58.1 -> 61.0 %; ceiling = the reference's own 64.5 %) and 3 pp of TV,**
   concentrated in draft (59 -> 76 %, ceiling 80 %) and menu+activate (+3 pp). Move, closing (noise-bound), secondary and the root value (s.d. 0.8-1 pp at every budget) gain nothing.
   Cost x3.5. Averaging 4 searches at 256/64 (other root determinisations; same cost as one 1024/256) is at least as good: argmax agreement 62.1 % vs 61.0 %, TV to the reference 0.367 vs 0.391.
3. **Training on it: no measurable gain per record, a worse value head at 4x, and nothing per compute.** Warm start from W5f on 250 games, identical recipe, 3 training seeds,
   held-out policy CE against the uncapped reference (1x-N = 1.1569): 2x -0.0002 +- 0.0125, 4x -0.0069 +- 0.0133 (value CE +0.0066 +- 0.0030, worse); the same compute spent on games
   (1,000 games at 1x, cost 17.5 ks vs 16.8 ks for 4x-250) gives -0.0120 +- 0.0095 and value CE -0.0036 +- 0.0010 (better). Only draft shows a pattern (4x -0.126 +- 0.075, 2x -0.089 +- 0.093 on 80 rows).
4. **Strength does not follow the budget.** Prior-only, 3,840 fresh seeds each: vs three rule bots v10 every arm is within +-2.2 pp of W5f (64.6 %). Head to head vs W5f (two seats each) the arms land at
   40.6-49.5 % (1x 49.5, 2x 40.6, 4x 45.0, 1x-500 games 46.5, 1x-1,000 games 47.0) and the training-seed replicates reproduce each arm to 1 pp, so it is a property of the data set; but three
   different samples of 250 games at the SAME budget (1x) give 49.5 / 46.4 / 43.9: data-sampling noise is ~3 pp s.d., the same size as the whole spread. No ordering by budget.
5. **Recommendation: do not raise the budget of the training-data generator** (keep 256/64 and the adaptive schedule; menu/activate at 1024/256 stays the ceiling, never go to 2048+ without raising
   `max_nodes`). Per unit of compute, more games and several determinisations beat deeper single searches. The one cheap exception worth a real test is the draft kind. Details in section 6.

## 1. What was already known (read-only survey, before the run)

* **Play strength vs sims** (docs/MCTS_SCALING_RESULTS.md, docs/MCTS_ALPHA.md): 64/16 -> 256/64 is the big step; 1024/256 added only ~+0.4 points of win share in the scaling data.
* **Round-deep search vs uniform u256** (docs/MCTS_ROUND_SEARCH_VS_U256.md, four seats of W5f at one table, 960 games): vs 64/16, u256 +10.5 +- 2.2 win points at 3.3x CPU, round-constant-128 +12.2 +- 2.2 at 4.3x,
  round-constant-40 +3.5 +- 2.0 at 1.4x; u256 - rndc128 = -1.7 +- 2.5. Strength rises at the low end of the budget range and flattens above 256.
* **Agreement with a 1024/256 reference** (docs/mcts_speed_c/stab48-ref1024.md, 10,309 positions): argmax agreement with the 1024 choice: prior 57 %, 16/4 56 %, 64/16 60 %, 256/64 71 %; regret (win-share points x100)
  0.62 / 0.66 / 0.49 / 0.25. Median reference Q gap 0.6 pp: most positions are near ties.
* **Reanalyse lane** (docs/MCTS_REANALYSE.md, -2, -3): two searches of one position (same net and budget, other seed) agree on the argmax only 62.7 % (256/64) and 58.9 % (1024 vs 1024); relabelling 861 games with
  W5f 256/64 moved held CE toward the reference (-0.015) but not strength (paired -1.5 +- 3.6); averaged soft targets on split rows: CE -0.006, bench -1.7 +- 3.7. Then: "deep single searches are not the lever;
  determinisation noise dominates."
* **Not measured before:** (i) target quality against a reference with several determinisations averaged, per budget; (ii) a training test where the generation budget is the only difference, on equal records AND on equal
  compute, with training-seed replicates and a data-sampling control; (iii) that the tree cap makes budgets above ~1024 meaningless or worse.

## 2. Design

**Fresh seeds only** (none in the v5d tables or earlier benches; `loop_v5d.py`'s rotating eval uses 7,000,000+10,000k, so this study starts at 7,500,000): training games 7,500,000+ (1,000; `seed % 20 == 19` skipped), held games
7,600,000+ (30), prior-only rule-bot bench 7,700,000+ (3,840), head to head 7,800,000+ (3,840). **Fixed named opponent set:** two W5f seats (`mcts:net=reach-w5f,...,hgate=1,reach=1`, the generator's plain seat key `gumbel=1,full=0.25,waste=both,
wpen=0.02,wmove=1`) at places p, p+2 against two `rulebot-v10` seats, te cards, no Support trades, bot version 10 with leadership multi, generator binary `bin-speed/mcts_tables`. Games are recorded as v5 features, 13 kinds
(W5f's layout) with the answer log: `source` = the arm directory and result ids `bt-<arm>-<seed>` (`/root/deploytmp/budget-targets/gen/{1x,2x,4x}/{shards,answers.jsonl,results.jsonl}`), same format as the generator's, so they can enter
training later.

**(a) Target quality on fixed positions.** 960 rows (stratified: menu 200, activate 120, draft 80, secondary 120, closing 120, move 120, other kinds 200) of the 30 held games, searched again with `mcts_reanalyse` (`--rows`, one search
per run, salts 1-4 = 4 root determinisations / Gumbel draws) at 256/64, 512/128, 1024/256, 2048/512, 4096/1024 (full = fast x 4, Move/Closing halved as in play) with the default cap, and two searches at 8192/2048 with
`TI4_MAX_NODES=20000` as the **reference** (mean policy and root value). Metrics: argmax agreement of one search with the reference argmax; reference mass on the option one search picks; pairwise agreement of the repeats; TV of one
search / of the mean of the 4 repeats to the reference; root-value s.d. and bias. Ceiling: the reference's own leave-one-out (each of its 2 searches against the other).
(First analysis used the capped 4096/1024 x 4 as reference; its numbers are in `analysis.txt`. It was replaced when the cap was found; see section 3.)

**(b) Paired training test.** Arms, same recipe (warm start from W5f, lr 3e-4, imitation 0.10/0.05 of the v7 data, 300,000 samples = 1,171 steps, 3 threads, `train_budget.sh` = `train_arm.sh` of the reanalyse lane) and three training seeds
0/1/2: `1x-N` (250 games at 256/64), `2x-N` (the same 250 seeds at 512/128), `4x-N` (1024/256), `1x-2N` (500 games at 256/64), `1x-4N` (1,000 games at 256/64); 4x-N vs 1x-4N and 2x-N vs 1x-2N are equal compute (table in 4). Control:
two more 250-game samples at 1x (games 251-500, 501-750) trained and played the same way. Measures: held-out policy CE / top-1 / probability on the reference argmax against the reference targets (the 960 rows above; the held games are
not in any training set) and value CE of the win head against the TD target on all 2,806 held rows, with 95 % cluster-bootstrap intervals over the 30 held games; prior-only strength (sims=1/1 = the net's own pick) in two benches: vs three
rule bots v10 (3,840 seeds, place (i/24)%4) and head to head vs W5f (two seats of the arm, two of W5f, places alternate).

## 3. Results (a): target quality

960 rows, one search per repeat (4 repeats per budget), reference = 2 searches at 8192/2048 sims, 20,000-node cap. SE of "agree" about 0.012. "mass" = reference mass on the option a search picks; "self" = pairwise argmax agreement of
the repeats; TV1 / TV4 = TV of one search / of the mean of the 4 repeats to the reference; v sd = s.d. of the root value (win share) over the repeats; v bias = mean(budget) - mean(reference); seconds per search on the loaded box.

| budget | s/search | agree | mass | self | TV1 | TV4 | agree(mean of 4) | v sd | v bias | v mae(mean of 4) |
|---|---|---|---|---|---|---|---|---|---|---|
| 256/64 | 0.124 | 0.581 | 0.571 | 0.676 | 0.422 | 0.367 | 0.621 | 0.008 | +0.004 | 0.016 |
| 512/128 | 0.240 | 0.602 | 0.593 | 0.673 | 0.400 | 0.342 | 0.648 | 0.009 | +0.003 | 0.013 |
| 1024/256 | 0.437 | 0.610 | 0.603 | 0.644 | 0.391 | 0.324 | 0.666 | 0.009 | +0.002 | 0.011 |
| 2048/512 (hits the cap) | 0.660 | 0.614 | 0.605 | 0.612 | 0.392 | 0.317 | 0.672 | 0.010 | +0.001 | 0.010 |
| 4096/1024 (capped at 2048 nodes) | 0.724 | **0.534** | 0.526 | 0.586 | 0.471 | 0.395 | 0.576 | 0.011 | +0.001 | 0.010 |
| 8192/2048 (uncapped; ceiling = leave-one-out of the reference's 2 searches) | 3.7 | 0.645 | 0.643 | 0.645 | 0.357 | - | - | 0.009 | - | - |

By group (agree, 256 / 512 / 1024 / 2048 / 4096 capped; ceiling): menu+activate .51 / .54 / .54 / .55 / .50 (.57); **draft .59 / .67 / .76 / .76 / .68 (.80)**; move .72 / .72 / .73 / .74 / .72 (.76); closing .40 / .40 / .40 / .43 / .47 (.42);
secondary .80 / .81 / .80 / .73 / **.43** (.85). 80-200 rows per group, SE 0.02-0.05.

Reading. (1) The cap: from 2048 sims on the search stops growing, costs flat, and what it returns is worse for some decisions (capped 4096: secondary 43 % against 80 % at 256; overall below 256). (2) Below the cap, more sims help
with diminishing returns: +2.1 pp agreement per doubling from 256 to 512, +0.8 to 1024, +0.4 to 2048, ceiling 64.5; time x1.9 per doubling. The gain is draft (+17 pp by 1024), then menu+activate (+3 pp); move, secondary, closing see
nothing within noise (closing is at its noise ceiling already: 0.42). (3) Self-agreement FALLS with budget (0.68 -> 0.61): deeper searches commit less hard, their improved policy is more spread. (4) Value is not the problem: the
root value is stable to ~1 pp at every budget, bias against the reference 0.4 pp at 256 and 0.2 pp at 1024. (5) Repeats vs depth at equal cost: the mean of 4 searches at 256/64 (4 x 0.124 = 0.50 s) agrees with the reference on the argmax 62.1 %
(one 1024/256 search at 0.44 s: 61.0 %) and has TV 0.367 (one 1024/256: TV1 0.391); the mean of 4 at 1024/256 reaches 66.6 % (above the 64.5 % single-search ceiling, as expected of an average). Caveat: a mean is smoother than one search,
which favours it on TV; the argmax comparison is a tie within +-1.5 pp.
(The first analysis, against a capped 4096 x 4 reference, showed the opposite for secondary ("stable bias", 44 % agreement at every budget): that was the capped reference's fault, not a property of the decision.)

## 4. Results (b): paired training test

Cost to generate (worker-seconds on the 4-worker box at load ~19, `results.jsonl`, `cost.py`): 17.7 s/game at 1x (0.186 s per recorded row), 35.5 s at 2x (0.369), 67.3 s at 4x (0.688): x1, x2.0, x3.7 per record; ~95 rows per game at every budget
(one record per full search of the two W5f seats). 250 games: 4.4 / 8.9 / 16.8 ks; 1,000 games at 1x: 17.5 ks (= the 4x arm); 500 games at 1x: 8.8 ks (= the 2x arm).

Held-out numbers against the uncapped reference, mean of three training seeds (training-seed s.d. of the mean CE 0.0004-0.0016); differences are seed-averaged and paired to `1x-N`, intervals 95 % cluster bootstrap over the 30 held games:

| arm | games x budget | compute (ks) | policy CE | dCE vs 1x-N | dTop1 pp | dP(ref argmax) pp | value CE | dValue CE |
|---|---|---|---|---|---|---|---|---|
| W5f (init) | - | - | 1.1657 | +0.0088 +- 0.0155 | -0.3 +- 1.8 | -1.62 +- 0.49 | 0.8657 | +0.0020 +- 0.0011 |
| 1x-N | 250 x 256/64 | 4.4 | 1.1569 | - | - | - | 0.8637 | - |
| 2x-N | 250 x 512/128 | 8.9 | 1.1567 | -0.0002 +- 0.0125 | +0.1 +- 1.5 | +0.04 +- 0.55 | 0.8640 | +0.0003 +- 0.0021 |
| 4x-N | 250 x 1024/256 | 16.8 | 1.1500 | -0.0069 +- 0.0133 | +0.4 +- 1.7 | -0.29 +- 0.52 | 0.8703 | **+0.0066 +- 0.0030** |
| 1x-2N | 500 x 256/64 | 8.8 | 1.1457 | -0.0112 +- 0.0073 | +0.5 +- 1.3 | -0.19 +- 0.23 | 0.8615 | -0.0022 +- 0.0010 |
| 1x-4N | 1000 x 256/64 | 17.5 | 1.1449 | -0.0120 +- 0.0095 | +0.4 +- 1.5 | -0.46 +- 0.35 | 0.8602 | **-0.0036 +- 0.0010** |

By kind (`seed_summary_uncapped_reference.txt`): draft (80 rows) dCE 4x -0.126 +- 0.075, 2x -0.089 +- 0.093, 1x-2N -0.016 +- 0.021, 1x-4N -0.017 +- 0.027; menu+activate 4x +0.018 +- 0.031, 2x +0.017 +- 0.022, 1x-4N -0.014 +- 0.021; secondary, closing, move: all
within +-0.03 of zero. Against the capped 4096 x 4 reference of the first analysis the 4x gain looked like -0.022 +- 0.014; it shrinks to -0.007 with the uncapped reference (part of it was agreement with capped searches).

Prior-only strength, fresh seeds (seed-0 nets 3,840 games; replicates s1 1,920 games on the first 1,920 of the same seeds; +-1.6 / +-2.2 pp at 95 %):

| net | vs 3 rule bots v10: win % (3,840) | paired vs W5f | head to head vs W5f: win share of the 2 net seats, seed 0 | seed 1 | VP diff (seed 0) |
|---|---|---|---|---|---|
| W5f | 64.6 | - | 50 by construction | - | - |
| 1x-N | 62.5 | -2.2 +- 2.1 | 49.6 | 49.3 | +0.06 +- 0.09 |
| 2x-N | 64.5 | -0.2 +- 2.0 | 40.7 | 40.3 | -0.75 +- 0.09 |
| 4x-N | 64.0 | -0.7 +- 2.0 | 45.3 | 44.4 | -0.44 +- 0.09 |
| 1x-2N | 63.3 | -1.4 +- 2.0 | 46.5 | 46.6 | -0.22 +- 0.09 |
| 1x-4N | 65.5 | +0.9 +- 2.0 | 46.7 | 47.6 | -0.29 +- 0.09 |
| control 1x-N-b (games 251-500 at 1x) | - | - | 46.4 (1,920) | - | -0.28 +- 0.13 |
| control 1x-N-c (games 501-750 at 1x) | - | - | 43.9 (1,920) | - | -0.39 +- 0.13 |

Reading. The held CE differences between arms are within +-0.012 of each other (and of the 0.01 gap between the 1x-N fine-tune and W5f): nothing separates a net trained on 4x targets from one trained on 1x targets, and the equal-compute alternative
(more games) is at least as good on the policy and clearly better on the value head. In play the arms are indistinguishable vs rule bots; head to head every fine-tune is at or below W5f (a warm start on a few hundred games drifts, as in the
reanalyse-lane arms), the training seed changes nothing (replicates within 1 pp), the data set changes it by up to 9 pp, and the data-sampling control says why: three equal-budget samples of 250 games land at 49.5 / 46.4 / 43.9 (s.d. ~2.8 pp).
2x-N (40.6) is the low outlier of all eight nets, about 2 s.d. under the mean of the three 1x samples (46.6), with no explanation in budget terms (4x, which saw even deeper targets, is at 45.0). Not read as a budget effect.

## 5. Cost per record and per unit of gain

* One record costs 0.186 / 0.369 / 0.688 worker-s at 256 / 512 / 1024 sims (x1 / x2.0 / x3.7); a re-search of a recorded row (reanalyse) costs 0.124 / 0.24 / 0.44 s per search, and 3.7 s at 8192 uncapped.
* Gain per doubling of sims, single search, 256 -> 1024: +2-3 pp argmax agreement with the deep reference in total, TV -0.03, value unchanged; the part of it that survives in a trained net on equal records is
  indistinguishable from zero (4x: -0.007 +- 0.013 CE, value worse). At equal compute the games-instead arm is better or equal everywhere (1x-4N: -0.012 CE, value -0.0036).
* Only draft is a candidate for "more sims pay": agreement +17 pp and training CE -0.09 to -0.13 (2x, 4x; +-0.08), draft rows are ~6-7 % of all records so 4x on draft alone costs ~+20 % per game.

## 6. Recommendation

1. **Do not raise the budget of the training-data generator.** Keep 256/64 (plus the adaptive schedule). 2x budget costs 2x per record and trained nets are indistinguishable from 1x; 4x costs 3.7x, shows no policy gain per
   record that survives the correct reference, a worse value head, and loses to the same compute spent on more games. Never use sims > ~1024 without raising `max_nodes`: capped 2048/4096 searches are worse than 256/64 on secondary and overall.
   The alpha's menu/activate @1024/256 is at the useful edge and fine.
2. **Draft is the one place to test further:** at 4x single-search agreement +17 pp and CE -0.126 +- 0.075 (80 rows, not significant). Plan: generator seats at 1024/256 on the draft kind only (kb rule), then repeat the section-4
   comparison restricted to draft rows with 300+ games; the cost is ~+20 % per game.
3. **If target noise is the problem, buy determinisations, not depth.** Four 256/64 searches with other roots, averaged, give the same argmax agreement and a lower TV than one 1024/256 search at the same cost (section 3);
   it is the lever the reanalyse lane named and the generator has never done it (soft targets from K=4 roots on split rows). A test at equal cost belongs next: K=4 x 256/64 vs 1 x 1024/256 vs 4x games, same recipe and controls as section 4.
4. **The plateau is not a budget problem.** All arms sit within 0.012 CE of each other, and head-to-head strength varies by +-3 pp with the 250 games a net happens to be fine-tuned on; any future comparison of data variants
   at this scale needs several independent data samples per arm (not just training seeds) or at least 3,840 + games and the sampling control above.

## 7. Caveats

* Short fine-tunes (250-1,000 games, 300k samples) from W5f, not a full-scale loop with ~10k games; an effect that only appears when the net's capacity is used up is not excluded.
* One net (W5f), one seat key, one map; opponents are two rule bots and the other W5f seat.
* The reference is the same net's deep search: "closer to the reference" is self-consistency, not strength; strength is measured only by prior-only benches (no search at play time).
* Held CE: 960 rows of 30 games, +-0.012 on arm differences. The data-sample control has 3 samples at 1x only (no second sample for 2x/4x), so "2x-N is a low outlier" cannot be separated from "2x data are worse".
* The tree cap was found late: the (b) generation budgets (256 / 512 / 1024) are all below it, the reference of (a) was rerun uncapped (2 searches only), the held CE was recomputed against it; the first (capped 4096 x 4) analysis is kept in `docs/mcts_budget_data/analysis.txt`.
* `TI4_MAX_NODES` is a read-at-startup env var in `Config::default` (added in `search.rs`); unset = 2048 = unchanged behaviour of every binary; memory at 20,000 nodes was ~1.1 GB per worker (4 workers).

## 8. Reproduce

```
# worktree on branch mcts-budget-targets-1 (needs mcts_reanalyse: cargo build --release -p ti4-mcts --features tools --bin mcts_reanalyse; copy to /root/deploytmp/budget-targets/mcts_reanalyse)
bash tools/mcts/budget/pipeline.sh    # tables, 30 held games, part (a) at 256..4096, generation 1x/2x/4x/+750x, training, held eval, 640-seed benches (~5 h at 4 threads)
bash tools/mcts/budget/phase3.sh      # remaining head-to-head, seed-1 head-to-head, TI4_MAX_NODES build and the 8192/2048 uncapped reference (2 salts), data-sampling controls (controls.sh)
bash tools/mcts/budget/rerun_held8192.sh   # held-out rows against the uncapped reference; then PFX=rows8192-s python tools/mcts/budget/seed_summary.py EVALDIR tab/rows.txt
# (phase2.sh = the first version of what phase3.sh finished: heldrows, seed replicates, 3,840-seed rule-bot benches, 3,840 head-to-head)
```
Stages are resumable (markers in `/root/deploytmp/budget-targets/done`). To rerun only the target-quality part: `sample_rows.py` -> `mcts_reanalyse --rows ... --salt k` per budget -> `analyze_targets.py ROOT out.json 8192 256 512 1024 2048 4096 8192`.
