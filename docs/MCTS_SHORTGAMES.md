# Short games only: does a net trained on games that ended by round 6 play faster?

Branch `core-mcts-shortgames-1` (off `core-mcts-diversity-1`), not pushed. Question (user 2026-11-17): train a net only on the games that
ended in round 6 or earlier. Background (docs/STUDY_DRAG.md, STUDY_VP_PACE.md on `study-drag-1`): only ~38-44 % of the bench games end by
round 6, the net seat wins 84 % of those vs ~71 % of the longer ones, long games come from the net's slow rounds 2-5 (less offence, Imperial
leaks) and from slow rule bots; human games end in round 5-6.

**Expectation, stated before the test:** no tempo gain (the short games are short mostly because of the table, the opponents and the dice,
not because the net seat chose faster moves, and the policy targets are the same search's targets either way); a weaker late game (the
round 7-9 positions are not trained at all); a value head that becomes overconfident (a selection on "the game ends soon" teaches that
leads convert quickly).

Scripts: `tools/mcts/shortgames/` (`stats.py`, `prep.py`, `train_sg.py`, `held_split.py`, `bench_sg.py`); loader filter
`TI4_KEEP_SEEDS` in `ti4mcts/selfplay_train.py` (`keep_rows`: whole games kept by seed; unset = unchanged). Data / nets / bench:
`/root/deploytmp/shortgames-target/`.

## Design

v5-family data only (v5, v5b, v5c, v5d incl. the dvu- u256 games, the recorded eval-rot sets). The v3 pool has no end round, so it is
dropped in every arm. 42,176 training games: 28.7 % ended by round 6. That is the share of the training mix; the 38-44 % is the bench share.
Arms (seed lists, `prep.py census`):

| arm | games | records | rec/game | record share r1-3 / r4-5 / r6 / r7-9 |
|---|---|---|---|---|
| S (end round <= 6) | 12,099 | 1,060,655 | 87.7 | 49.3 / 38.3 / 12.5 / 0 % |
| C1 (random, same records) | 9,126 | 1,060,672 | 116.2 | 40.1 / 31.5 / 14.2 / 14.3 % |
| C2 (all) | 42,176 | 4,888,873 | 115.9 | 40.1 / 31.4 / 14.2 / 14.4 % |

Training (`train_sg.py`): warm start W5f expanded to 22 kinds (`TI4_TARGET_KINDS=22` as loop5d), 15,625 steps for every arm, lr 3e-4,
imitation 0.10 / 0.05, adaptive-half masking, seed 0. Each step is one batch. The filtered arms make more partial batches, so at equal steps S and C1
saw 2.73 M self-play samples each (2.6 passes) and C2 saw 3.22 M (0.66 pass). S and C1 are matched; C2 is not, exactly.

## Results

Held-out (all 2,1xx held v5-family games, 251,641 records; `held_split.py`, `held_split.json`), W5f -> S:

| bucket | policy CE | value CE | BSS | overconfidence |
|---|---|---|---|---|
| rounds 1-3 | 0.955 -> 0.938 | 1.170 -> 1.162 | 0.124 -> 0.130 | -0.052 -> -0.037 |
| rounds 4-5 | 1.195 -> 1.181 | 0.871 -> 0.869 | 0.337 -> 0.338 | -0.033 -> -0.005 |
| round 6 | 1.246 -> 1.239 | 0.702 -> 0.700 | 0.463 -> 0.464 | -0.019 -> +0.020 |
| rounds 7+ | 1.271 -> 1.266 | 0.733 -> 0.751 | 0.437 -> 0.425 | +0.008 -> +0.053 |
| long games | 1.126 -> 1.113 | 1.017 -> 1.024 | 0.232 -> 0.228 | -0.003 -> +0.026 |
| short games | 1.084 -> 1.070 | 0.723 -> 0.694 | 0.453 -> 0.474 | -0.132 -> -0.114 |

Controls, held-out (policy CE / value CE / BSS / overconfidence): C1 at round 7+ 1.261 / 0.727 / 0.441 / +0.005, C2 1.258 / 0.729 / 0.439 / +0.004;
long games C1 1.113 / 1.015 / 0.234 / -0.002. The policy-CE gain is the fine-tune effect: C1 equals S in rounds 1-6. Only S's value head turns
overconfident (+0.053 at round 7+ vs +0.005 for C1) and loses BSS late (0.425 vs 0.441).

Bench (`bench_sg.py`): 960 S2 seeds, one net seat at 64/16 vs three v9 rule bots, fixed binary with the split off (= the b960-w5f-S2
reference's binary). All arms finished all 960 games; 959 seeds are paired across the four (one reference seed missing).

| metric | S | C1 | C2 | W5f |
|---|---|---|---|---|
| win % | 70.5 | 71.5 | 73.4 | 76.1 |
| won by round 5 / 6 / 7 % | 3.3 / 26.5 / 55.7 | 3.4 / 26.9 / 57.6 | 5.0 / 28.6 / 58.5 | 5.4 / 31.7 / 61.8 |
| games ended by round 5 / 6 / 7 % | 4.3 / 32.3 / 74.0 | 4.1 / 33.9 / 75.8 | 5.5 / 36.2 / 76.5 | 6.6 / 37.8 / 78.1 |
| win within games ended <= 6 / > 6 % | 81.9 / 65.0 | 79.4 / 67.5 | 79.0 / 70.3 | 84.0 / 71.4 |
| mean end round | 6.95 | 6.91 | 6.87 | 6.82 |
| net VP after round 2 / 3 / 4 / 5 | 0.80 / 2.18 / 3.69 / 5.79 | 0.85 / 2.23 / 3.78 / 5.88 | 0.90 / 2.27 / 3.81 / 5.88 | 1.08 / 2.52 / 4.12 / 6.17 |
| VP / margin | 9.14 / +1.22 | 9.14 / +1.30 | 9.15 / +1.43 | 9.27 / +1.67 |

| paired | win (pp) | won by 6 (pp) | ended by 6 (pp) | VP after r4 | margin |
|---|---|---|---|---|---|
| S - C1 | -1.04 +- 2.02 | -0.42 +- 1.91 | -1.56 +- 2.03 | -0.09 +- 0.06 | -0.08 +- 0.14 |
| S - W5f | -5.63 +- 1.90 | -5.21 +- 1.89 | -5.42 +- 2.00 | -0.43 +- 0.07 | -0.45 +- 0.13 |
| C1 - W5f | -4.59 +- 1.94 | -4.80 +- 1.89 | -3.86 +- 2.03 | -0.34 +- 0.07 | -0.37 +- 0.14 |
| C2 - W5f | -2.71 +- 1.89 | -3.13 +- 1.94 | -1.56 +- 2.04 | -0.31 +- 0.07 | -0.24 +- 0.13 |
| S - C2 | -2.92 +- 1.92 | -2.09 +- 1.91 | -3.86 +- 1.97 | -0.13 +- 0.07 | -0.21 +- 0.13 |

Seconds per game (5.5-6.7) are not comparable: the arms ran at different box loads. The 2,000-seed stage was not run: the user gave the
box to a new lane and asked for the wind-down. All arms are worse than W5f, and S is not better than its control.

## Verdict

The expectation holds, with one correction. There is no tempo gain: S wins fewer games by round 6 than W5f (-5.2 +- 1.9 pp) and than its
same-size random control (-0.4 +- 1.9), scores slower in rounds 2-5, and its games last longer. Most of S's loss against W5f (-5.6 pp) is
shared by C1 (-4.6 pp) and partly by C2 (-2.7 pp). That shared part is the v5-only recipe without the v3 pool, not the short-game filter;
S - C1 itself is -1.0 +- 2.0 (not significant). The filter's own visible effect is in the value head: only S becomes
overconfident late (+0.053 at round 7+ vs +0.005 for C1) and loses BSS there. Its better short-game value numbers are hindsight selection.
The policy-CE gain is shared with C1, so it comes from fine-tuning. Do not adopt; the v5-only recipe itself also looks worse than W5f.

Cleanup: `/root/deploytmp/shortgames-target/data` and `src-*` deleted. Nets (`nets/S|C1|C2`), bench files and `held_split.json` are kept
(a few MB).
