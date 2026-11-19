# Next checkpoint: train on the v5d data since W5f, with the strong-data recipe (branch core-mcts-next-checkpoint-1)

Question (Felix 2026-11-18): "Should we not train on the new seeds?" That is, fine-tune W5f on the v5d generation's data (rule bot v10
tables, W5-class nets searched at 256/64) with the recipe the strong-data lane recommended (docs/MCTS_STRONGDATA.md).

Branch: `core-mcts-diversity-1` with `core-mcts-strongdata-1`, `core-mcts-u256gen-1` and `core-mcts-shortgames-1` merged in (all
three are tools only). Scripts: `tools/mcts/nextcp/`. Data, nets and benches: `/root/deploytmp/nextcp-target/`. Nothing was deployed
or pushed.

## Answer first

* **Policy and value heads: yes, the new data helps.** All three fine-tunes beat W5f on the held policy CE against the deep
  references. The v5-only strong-weighted arm is the best of the three: -0.012 on ref4 and -0.017 on strong, and it also improves the
  mixed set and the value head. As prior-only players (sims 1/1) the arms gain +2.7 to +5.2 pp over W5f.
* **The 64/16 player: no.** Nothing beats W5f in the S2 bench (one net seat at 64/16 against 3 rule bots v10), pooled over 2,960
  seeds (1m 0-1999 and 2m 0-959):
  * strong-weighted-with-v3-pool: **-0.2 ± 1.1 pp**, the same pace as W5f;
  * strong-weighted-v5-only: **-1.8 ± 1.1 pp**, and **slower**: VP after rounds 2-5 is -0.09 to -0.21 (3-4 SE), and it wins -2.7 pp
    fewer games by round 6;
  * continued-training-control (1,920 seeds): -1.4 ± 1.4 pp.
* **No positive estimate, so no W6-candidate.** The adopt-on-positive-estimate rule does not apply. W5f stays. The weights are kept,
  and both strong-weighted arms pass the Rust-vs-PyTorch parity check, in case a head-to-head or a deeper-budget read is wanted.
* **v3 pool: keep it.** The two lanes disagreed, and this run supports keeping the pool. Dropping it gives the best held numbers and
  the best prior-only player, but at 64/16 it costs about 1.5 pp and VP tempo against the same recipe with the pool:
  * v5-only minus with-v3-pool, pooled: win about -1.5, VP after round 5 -0.21.
  * The short-games lane's v5-only VP deficit (after round 4: -0.31 to -0.34) shows up here too, at -0.12, on a 13-kind net. So it was
    not only an artefact of that lane's 22-kind expansion.
  * The strong-data lane's B (no-v3, 960 seeds) was -0.7 ± 1.9. That is the same sign, measured with less precision.

## 1. Snapshot and counts

**Snapshot** (`snapshot.py 30376`, taken 2026-11-18 19:29 UTC; `snapshot.json`):
* v5d = the first 30,376 lines of `v5d/tables.jsonl`, all table batches finished before the snapshot. The new8 batch (4,000 dvu
  tables) started at 19:24 UTC and is left out whole.
* Of these, 24,039 games are in no loop reshard (`v5dall-done.json`): 22,829 train and 1,210 held (seed % 20 == 19). They are read in
  place through group shards (20 games each, no copy).
* The other v5-family dirs are unchanged: v5all-train, v5call-train, v5dall-train and u256gen U-train.
* The "v5c tail" (536 games, seeds 4.70M) is feature-version-3 data with no table in the seat map and 0 usable 13-kind targets, so it
  is left out.

**Counts.** Records are 13-kind records with a policy target, held games excluded. The seat map was rebuilt over all table files
(91,607 seeds, 0 unknown). Source: `counts.json`.

| source | games | strong | w5mid | w5low | old256 | old64 | old16 | all |
|---|---|---|---|---|---|---|---|---|
| v5all-train | 19,794 | 47,398 | 72,302 | 17,064 | 844,874 | 896,135 | 356,538 | 2,234,311 |
| v5call-train | 3,577 | 85,928 | 77,343 | 36,258 | 81,393 | 78,956 | 41,386 | 401,264 |
| v5dall-train | 6,242 | 167,527 | 133,175 | 70,211 | 133,110 | 113,725 | 68,435 | 686,183 |
| **v5d snapshot (new)** | 18,719 | **784,050** | 132,453 | 230,462 | 604,532 | 110,525 | 205,873 | 2,067,895 |
| u256gen U-train | 2,500 | 42,957 | 0 | 4,633 | 205,076 | 0 | 30,990 | 283,656 |
| **v5 family** | 50,832 | **1,127,860 (19.9 %)** | 415,273 | 358,628 | 1,868,985 | 1,199,341 | 703,222 | **5,673,309** |

* The strong-data lane had 824,781 strong records; the snapshot adds +303k (+37 %).
* There are no new W5-class 64/16 records: the v10 tables seat W5-class nets at 256/64 (dvu) or 16/4 only.
* The "games" column counts the games that have at least one such record. Rule-only and greedy tables have none.

## 2. Seed ranges: no bench leakage from the v5 family

Raw meta seeds of every training dir were checked with `verify_seeds.py` (output `seeds-train.json`). Bench seed ranges:

* S2 and prior-only: 1,000,000-1,001,999.
* Head-to-head range: 1,100,000-1,100,959.
* The firming lane's fresh set: 2,000,000-2,000,959.

| dir | games | seed range (by million) | in bench ranges | seed % 20 == 19 |
|---|---|---|---|---|
| v5all / v5call / v5dall train | 19,794 / 3,577 / 6,242 | 4.09M-4.71M, 5.00M-5.06M, eval-rot 7.08M-7.13M | 0 | 0 |
| v5d snapshot train | 18,719 | 5,000,009-5,058,997 | 0 | 0 |
| u256gen U-train | 2,500 | 8,600,000-8,602,630 | 0 | 0 |
| v3 pool: gen-a / genb / div | 2,935 / 1,425 / 32,472 | 5.000M-5.003M / 6.000M-6.0015M / 4.0M-7.08M | 0 | (own held dirs) |
| v3 pool: **te-train** | 4,627 | **2,000,000-2,013,998** | **318 games in 2,000,000-2,000,959** | (own held dirs) |
| imitation v7-train | 11,400 | 310,000-321,999 | 0 | |

Caveats. Both involve different games on the same seeds (other seats, older nets, feature v3), and W5f itself was trained on both
dirs, so the comparison with W5f is not biased in its favour. Only the v5-only arm lacks this exposure.

* **te-train and the 2m bench set.** te-train (in the v3 pool of the with-v3 arm and the control) shares 318 seeds with the 2m set.
* **gen-a and the held evals.** gen-a-train shares seeds with 119 of the 997 held v5d games behind the strong and mixed held sets.
  ref4 has no overlap.

## 3. Arms

Every arm uses the W recipe: warm start W5f (`reach-w5f/weights.t4w`, feature version 5, 13-kind layout, wider shards narrowed),
4,000,000 samples (15,625 steps of 256), lr 3e-4, imitation 0.10 / 0.05 (v7), recorded TD(0.95) value targets and seed 0.

* **Strong weighting.** The extra strong visits are symlinked views of the same dirs (`views/strong-extra-{0,1}/`) whose
  `TI4_SD_SELECT` rule keeps only the strong records, so strong = 3x per pass.
* **Runs.** The three arms trained in parallel at 2 threads each (the box was shared with the v5d generation and a horizon lane),
  72-76 min each.

| arm | data per pass | strong share of samples | self-play / imitation samples | passes |
|---|---|---|---|---|
| strong-weighted-with-v3-pool | v3 pool 4.70M + v5 family 5.67M + strong 2 x 1.13M = 12.6M | 27 % | 3.12M / 0.55M | 0.25 |
| strong-weighted-v5-only | v5 family 5.67M + strong 2 x 1.13M = 7.9M | 43 % | 3.05M / 0.54M | 0.39 |
| continued-training-control | v3 pool + v5 family x1 (no weighting) = 10.4M | 11 % | 3.22M / 0.57M | 0.31 |

## 4. Results

**Held** (`held.json`): the strong-data lane's sets and code, with its W5f / A / B rows for reference. Each cell is policy CE /
top-1; value CE / BSS are on the mixed set.

| net | ref4 (8,580) | strong (30,306) | mixed (107,434) | value CE / BSS |
|---|---|---|---|---|
| W5f | 1.1046 / 56.8 % | 1.0915 / 54.4 % | 1.1002 / 54.2 % | 0.924 / 0.325 |
| strong-weighted-with-v3-pool | 1.0974 / 56.9 % | 1.0806 / 54.8 % | 1.0957 / 54.4 % | 0.924 / 0.325 |
| **strong-weighted-v5-only** | **1.0929 / 57.2 %** | **1.0749 / 55.0 %** | **1.0938 / 54.4 %** | **0.918 / 0.333** |
| continued-training-control | 1.1020 / 56.7 % | 1.0864 / 54.6 % | 1.0967 / 54.4 % | 0.924 / 0.325 |
| (strong-data A strong-only / B no-v3) | 1.0880 / 1.0968 | 1.0702 / 1.0807 | 1.1011 / 1.0938 | 0.917 / 0.919 |

* **By kind (strong set, CE vs W5f, v5-only / with-v3 / control):**

  | kind | v5-only | with-v3 | control |
  |---|---|---|---|
  | activate | -0.064 | -0.037 | -0.019 |
  | research | -0.046 | -0.036 | -0.011 |
  | construct | -0.029 | -0.021 | -0.014 |
  | draft | -0.021 | -0.013 | -0.006 |
  | menu | -0.013 | -0.010 | -0.005 |

  Closing and score are flat.
* **Decomposition:**
  * the strong weighting is about -0.005 on the deep references (with-v3 minus control);
  * dropping the v3 pool is another -0.005, plus a better value head (v5-only minus with-v3);
  * continued training alone is about -0.003 to -0.005.

**Prior-only** (net seat sims=1/1, 480 seeds 1m, paired vs W5f 65.6 %):

| arm | win | VP | margin |
|---|---|---|---|
| v5-only | **+5.2 ± 2.8** | +0.31 | +0.54 |
| with-v3 | +4.0 ± 2.7 | +0.14 | +0.42 |
| control | +2.7 ± 2.7 | +0.18 | +0.40 |

The ranking follows the held CE, as in the strong-data lane.

**S2 bench** (net seat 64/16 against 3 rule bots v10). Setup:
* **Binary and flags:** the firming lane's binary (`horizonfirm/bin_tables`, sha1 ce79344c, own-seat split on; the copy was deleted
  at cleanup) with its flags (`--bot-version 10 --no-support-trade --rule-leadership-multi --game-timeout 7200`, te cards, reach
  cache, `TI4_MCTS_SPEED=1`).
* **Seeds:** place (i/24)%4. W5f on 2m is that lane's stored `normal-search-budget-64-16`: same tables (checked), same binary and
  flags.
* **Determinism:** 174 games that ran twice by mistake gave identical results, so the stored reference is valid regardless of load.
* **Errors:** 0 errors in any arm.

| seeds | W5f win | with-v3 - W5f | v5-only - W5f | control - W5f |
|---|---|---|---|---|
| 1m 0-959 | 76.8 % | -3.4 ± 1.9 | -1.7 ± 1.9 | -3.8 ± 1.9 |
| 1m 0-1999 | 75.8 % | -1.9 ± 1.3 | -2.6 ± 1.3 | |
| 2m 0-959 | 73.8 % | +3.0 ± 1.9 | -0.1 ± 1.9 | +0.9 ± 2.0 |
| **pooled 2,960** (control: 1,920) | | **-0.2 ± 1.1** | **-1.8 ± 1.1** | -1.4 ± 1.4 |

Pace, pooled over 2,960 seeds (control over 1,920), paired vs W5f:

| arm | won by R5 / R6 / R7 (pp) | VP after R2 / R3 / R4 / R5 | final VP | margin | end round |
|---|---|---|---|---|---|
| with-v3 | +0.7 / +1.1 / -1.3 | +0.01 / +0.02 / +0.03 / -0.00 | -0.01 | +0.02 | -0.02 |
| v5-only | -1.2 / -2.7 / -3.6 | **-0.09 / -0.12 / -0.12 / -0.21** | -0.05 | -0.19 ± 0.07 | +0.06 ± 0.02 |
| control | -0.8 / -0.0 / -1.2 | +0.02 / +0.01 / +0.01 / +0.01 | -0.03 | -0.05 | -0.01 |

SEs: win by round ±0.6-1.2; VP after R2-R5 ±0.02-0.05.

Seconds per game (game-thread CPU): 3.5-3.6 s at 64/16 for every net (W5f 3.63 on 1m, 3.47 on 2m in the other lane's run), and about
0.65 s prior-only. Same architecture, so no cost difference; the ±0.15 s differences track box load.

**Parity** (Rust forward pass vs PyTorch; `reach/make_parity.py` fixtures, 200 records of a v5-held shard, `cargo test -p
ti4-mcts-net --test parity`, tolerance 1e-4): v5-only max abs difference 1.5e-5, with-v3 2.3e-5. Both pass.

## 5. Verdict

* **The new seeds make a better prior, not a better 64/16 player.** This repeats the strong-data lane: deep-reference CE and the
  prior-only player improve with the strong data (here with 37 % more of it), but against v10 rule bots at 64/16 the search hides the
  gain. The best arm (with v3 pool) is W5f's equal at -0.2 ± 1.1 pp on 2,960 seeds, with no tempo change.
* **v3 pool.** v5-only is the best prior but the slower player: it is behind W5f in VP from round 2 on, wins less by round 6, and its
  games are longer. The short-games lane saw the same tempo loss. For a 64/16 production net, keep the v3 pool (or another source of
  the older, broader play) until a v5-only net shows its prior gain in play.
* **No W6-candidate.** The rule was to prepare one only on a positive estimate, and there is none. Options if the user wants to
  pursue the prior gain:
  * a 960-game head-to-head of v5-only or with-v3 against W5f (the strong-data lane's A won 54.6 ± 2.3 % of its seats there);
  * a bench at the budgets the alpha actually plays (adaptive 1k menu);
  * more strong records before another fine-tune (the strong-data lane's threshold was about 2M).

Files (kept, small): nets `nets/<arm>/{weights.t4w,model.pt,train.json}`, specs `nets/<arm>.spec.json`, benches `bench/`, held
`held.json`, counts `counts.json`, seeds `seeds-train.json`, snapshot `snapshot.json` + `snapshot-train-seeds.json`, seat map
`seatmap.npz`, parity fixtures `parity-*`. Build dir deleted.

Commands:
* `snapshot.py 30376`
* `TI4_SEATMAP=... ../strongdata/count.py`
* `verify_seeds.py`
* `run_train.sh` (THREADS, ARMS)
* `eval_queue.sh` (ARMS, SKIP_W5F, QTAG for parallel queues)
* `extend_2000.sh`
* `summarize.py s2 1m 2000 W5f ...`
* `pooled.py 2000 ...`
