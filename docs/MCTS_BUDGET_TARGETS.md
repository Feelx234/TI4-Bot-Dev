# Does a larger search budget give better training data? (branch mcts-budget-targets-1)

Question (2026-11-26): every warm / scratch net plateaus at about +12 pp prior-only win vs W5f (about 26-27 % league win). Would data generated with more
simulations per move (policy and value targets) lift the plateau? Work dir `/root/deploytmp/budget-targets/` (scratch, deleted at the end); scripts in
`tools/mcts/budget/` (`pipeline.sh` runs everything, `analyze_targets.py` is part (a)).

## 1. What was already known (read-only survey)

* **Play strength vs sims** (docs/MCTS_SCALING_RESULTS.md, docs/MCTS_ALPHA.md): 64/16 -> 256/64 is the big step; 1024/256 added only ~+0.4 points of win share
  in the scaling data. The alpha's "strong" level stays at 256/64.
* **Round-deep search vs uniform u256** (docs/MCTS_ROUND_SEARCH_VS_U256.md, four seats of W5f at one table, 960 games): vs 64/16 baseline u256 +10.5 +- 2.2 win
  points at 3.3x CPU, round-constant-128 +12.2 +- 2.2 at 4.3x, round-constant-40 +3.5 +- 2.0 at 1.4x; u256 - rndc128 = -1.7 +- 2.5 (equal strength at 1.32x CPU).
  Play strength still rises with budget at the low end (40 -> 128 -> 256 equivalents), flattens above.
* **Agreement with a 1024/256 reference** (docs/mcts_speed_c/stab48-ref1024.md, 10,309 positions): argmax agreement with the 1024 choice, all kinds:
  prior 57 %, 16/4 56 %, 64/16 60 %, 256/64 71 %; mean regret (win-share points x100) 0.62 / 0.66 / 0.49 / 0.25. Median Q gap of the reference is only 0.6 pp:
  most positions are near ties. Menu 64 %, activate 64 %, closing 61 %, move 80 %, secondary 85 % at 256/64.
* **Reanalyse lane** (docs/MCTS_REANALYSE.md, -2, -3): two searches of the same position, same net, same budget, other seed, agree on the argmax only 62.7 %
  (256/64) and 58.9 % (1024 vs 1024, 6 games): a 4x deeper search was NOT more self-consistent. Relabelling 861 games with W5f 256/64 moved held CE toward the
  low-noise reference (-0.015) but not strength (paired -1.5 +- 3.6 vs the original targets); averaged soft targets on split rows: CE -0.006, bench -1.7 +- 3.7.
  Explanation then: one root determinisation + Gumbel draws + near ties dominate, simulations in one world do not converge. Cost of a relabel: 7-11 core-h per
  1,000 games at 256/64, ~70 at 1024/256 (old build).
* **Budget oracle study** (docs/MCTS_BUDGET_STUDY.md) is about money levels in production / Leadership, not search budget: not relevant here.
* Not measured before: (i) target quality against a reference far above 1024 with several determinisations averaged, i.e. does the *expected* target move with
  budget, separately from the per-search noise; (ii) a training test where the only difference is the generation budget, and per unit of compute.

(RESULTS BELOW FILLED IN BY THE RUN)
