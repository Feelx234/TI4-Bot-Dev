# u256 generation test: better games vs more games

Branch `core-mcts-u256gen-1` (off `core-mcts-diversity-1`), not pushed. Question (user 2026-11-16): does training data generated with a
deeper search (uniform `sims=256/64`, the sweep's u256 arm, +12.7 win over 64/16 as a player at ~2.3x CPU) give a better net than the same
NUMBER of ordinary 64/16 games? Earlier deep-target tests only relabelled existing games (reanalyse-1/-3: null); here the games themselves
are played deeper.

Scripts: `tools/mcts/u256gen/` (`make_u256.py`, `gen_u256.py`, `train_u256.py`, `bench_u256.py`). Data: `/root/deploytmp/u256gen/`.

## Design

**Why the control is v5b, not v5d/v5c.** The arm nets warm-start from W5f, a 13-kind net. v5d (22 kinds, teacher ck10-k22/ck13) and v5c
(21 kinds, teacher ck10-k21) have a different kind layout and a different teacher; the only 13-kind, feature-v5 64/16 data with W5f as
teacher is the v5b stream after the W5f switch (2026-11-15 16:54 UTC, tables `teacher=w5f`, rule bot version 8, leaders on, adaptive half
on even seeds). Its table generator is the same diversity mix (goal / greedy / rule / waste seats, exploration profiles, seat rotation) as
v5d's, with the 13-kind cells.

**Matched tables.** `make_u256.py 2500` picks 2,500 of the 5,162 finished, non-held-out (seed % 20 != 19) W5f-era v5b games at random
(RNG seed 0): these ARE arm C's games. Arm U replays the same 2,500 table rows (same seats, places, xp profiles, cells, sched tag) with a
new seed (8,600,000+, no seed % 20 == 19) and every net seat that searched at `sims=64/16` (any net of the mix, with or without the
adaptive `kb=` keys) raised to `sims=256/64` without `kb=`; seats already at 256/64 or 16/4 and the rule seats are unchanged. 3,510 seats
raised; 626 tables (rule tables, tables whose net seats are all 16/4 or 256/64) have no raised seat and play the identical recipe. So the
table mix is identical by construction; the only differences are the budgets of the 64/16 seats and the seeds.

**Generation (stage G).** `gen_u256.py 6`: fixed binary `/root/deploytmp/diversity/bin/mcts_tables` (own-seat split OFF, as v5d; no
rebuild), `--bot-version 8` (= the control games), te card set, `MCTS_RECORD_FEATURES=5`, default 13-kind layout (shard schema identical
to v5b's), reach cache, Support trades off, v5d watchdog (`--game-timeout 1200 --max-decisions 15000`, stall -> drop + restart),
6 workers nice 10, shards + answer log in `/root/deploytmp/u256gen/`, hourly `progress.txt`. Difference to the control's build: the
fixed binary carries the taken-fix (v9 reaction-slot memories; the v8 rule bot is not affected) and PGO; games otherwise follow the same code.

**Training (stage T).** `train_u256.py prep` reshards both arms (held-out rule seed % 20 == 19: none here), then `train_u256.py U|C`:
the loop's `train_reach.py W` step with the arm's games as the newest generation: warm start W5f, feature version 5, base = the old v3
generations (gen-a, genb, te, div; x1 per pass), the arm's records x`repeat` (v5 share 0.3 as the loop; the SAME repeat for both arms),
4,000,000 samples, lr 3e-4, imitation 0.10 / 0.05, recorded TD(0.95) value targets, seed 0, 3 threads each. Arm C masks the minor-kind
policy loss of its adaptive-half games (TI4_ADAPT_SEEDS, as the loop); arm U has no adaptive game.

**Bench (stage B).** `bench_u256.py U|C`: the 960 S2 tables of `b960-w5f-S2` (seeds 1,000,000-1,000,959, same places, one net seat at
64/16 vs three v9 rule bots, own-seat split OFF), only the net path replaced; paired by seed against each other and against the stored
`b960-w5f-S2` (76.1 / 9.27).

## Results

Stage G (2026-11-16 22:00 - 2026-11-17 01:37 UTC): 2,500 / 2,500 games, 0 errors, 0 hung, 31.1 worker-s per game vs 21.7 for the same
control templates (x1.44; less than the sweep's x2.3 because many seats were already 256/64 or 16/4 or rule), 21.6 core-h, 113 records
per game (control 114), 485 MB.

Stage T: U 283,656 / C 284,391 records, repeat x7 (share 0.30), 15,625 steps each, about 36 min at 3 threads. Held-out (loop sets):
policy CE vs search U 1.1040 / C 1.1037 (W5f 1.1038), value CE vs outcome U 0.9883 / C 0.9879: no held-out difference.

Stage B (960 S2 seeds, 64/16 net seat, split off, all 960 finished per arm, paired):

| net | win % | VP | margin |
|---|---|---|---|
| U (u256 games) | 77.5 | 9.28 | +1.77 |
| C (64/16 games) | 74.6 | 9.24 | +1.64 |
| W5f | 76.1 | 9.27 | +1.67 |

| paired | win (pp) | VP | margin |
|---|---|---|---|
| U - C | +2.92 +- 1.87 | +0.04 +- 0.07 | +0.13 +- 0.13 |
| U - W5f | +1.35 +- 1.83 | +0.01 +- 0.07 | +0.09 +- 0.13 |
| C - W5f | -1.56 +- 1.88 | -0.03 +- 0.07 | -0.03 +- 0.13 |

Reading: at equal games the u256 data comes out ahead of 64/16 data (+2.9 pp, 1.6 SE: positive estimate, not significant); neither
fine-tune is distinguishable from W5f on its own. The extra cost is x1.44 CPU per game on this mix.
