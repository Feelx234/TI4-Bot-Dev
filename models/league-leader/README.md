# League leader model: warm-start-20261217-1200

Snapshot taken 2026-12-19 23:07 (Berlin) from the net pool status (`diversity/nets/netpool-status.json`).

- File: `weights.t4w` (507,644 bytes), sha256 `ef9c150acac78a753bdb929b393281fa5b7cbd1205e02bf30e2cf9d1a17e6645`
- Source path: `/root/deploytmp/diversity/nets/warm-start-20261217-1200/weights.t4w`
- Why it is the leader: highest `strength` (0.413) and highest win probability among all nets in the league
  (win 30.9 % +- 1.4, 1,328 seat games, LCB 29.5 %; last 24 h: 29.8 %, 446 seat games; mean VP 7.75; 0 errors).
  Group "top". Rating kind: opponent-fit, prior sd 0.25.
  This is also what `tools/mcts/generation_improvement/teacher_bench/mk_tables.py leader()` resolves.
- Alternative reading: the scheduler's warm-start init rule (`tools/mcts/schedtrain/sched.py`, `resolve_warm_init`) only considers
  `scratch-*` nets, and with hysteresis its current init is `scratch-20261204` (league win 23.76 % +- 0.36, 19,694 seat games).
  That net is not included here.

## Architecture
Format-1 `.t4w`, feature version 5: d=48, 3 heads, ff=96, 2 system blocks, 1 joint block, fac_dim 8, obj_dim 16, kind_dim 16,
head_hidden 64, mean pool with 3 queries, no gain/time/mile heads. About 127k f32-equivalent values (file size / 4).

## Training (run `warm-start-20261217-1200`, scheduled-training lane warm-start)
- Started 2026-12-17 12:00 Berlin, finished 13:50 (wall 110 min).
- Init: `scratch-20261204` (warm init kept by hysteresis; league leader at the time `scratch-20261214` 23.8 % was not > 1 combined SE above).
- Data: pool-window self-play snapshot, 28,788 games, 5,662,007 records (all strong), turn-horizon seats excluded;
  plus imitation data (v7).
- Budget: 4,000,000 samples, 15,625 steps, lr 3e-4; seen 3,672,265 self-play and 193,321 imitation records.
- Final train loss 2.1882 (policy 1.0767, value 1.1085).

## Held-set results (from the run report; deltas vs W5f)
| held set | policy CE | top-1 | value CE | BSS | d CE | d top-1 | d value CE | d BSS |
|---|---|---|---|---|---|---|---|---|
| ref4 | 1.1055 | 0.5688 | 0.9903 | 0.275 | +0.0008 | +0.0009 | +0.0070 | -0.0116 |
| strong | 1.0991 | 0.5369 | 0.887 | 0.2465 | +0.0076 | -0.0070 | +0.0049 | -0.0242 |
| mixed | 1.1398 | 0.5256 | 0.925 | 0.3153 | +0.0396 | -0.0161 | +0.0007 | -0.0100 |

Prior-only (sims 1/1, 480 fresh seeds 6218000-6218479, 3 rule bots v10, paired vs W5f 66.67 %): win 82.71 %,
d win +16.04 +- 2.69 pp, d VP +0.546, d margin +1.400.

No with-search benchmark of this specific net is recorded in the training-improvement LOG.md / bench RESULTS.md.
