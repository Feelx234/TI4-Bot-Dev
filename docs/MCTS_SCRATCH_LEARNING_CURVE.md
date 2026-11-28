# Scratch-net learning curve on the strong records

Question (user, 2026-11-18): do we have enough v5d data to train a net from scratch, ideally on the strong records only? Is scratch
data-limited, and where is the learning curve? This lane used one core (single thread, nice 5, sequential arms); the rest of the box went
to v5d generation. The scratch nets are not added to any generator (user: "let's not add any of the scratches").

## Setup

* Recipe = the strong-data lane's F SCRATCH-STRONG (docs/MCTS_STRONGDATA.md). Random init in ck9's architecture (13-kind layout, d 48,
  2+2 blocks, mean pool, 3 heads, ff 96), feature version 5, lr 3e-4, imitation 0.30 search / 0.10 keep, seed 0, batch 256. Data = the
  strong records only (acting seat searched at 256/64 by a W5-class net) of the next-checkpoint snapshot's v5 family (v5all, v5call, v5dall,
  v5dsnap, U), read in place through the group shards.
* Shares are whole games, nested: `frac_unit: "game"` in `ti4mcts/sdselect.py` hashes the seed only (salt 7), so the 25 % games lie inside
  the 50 % games, and those inside all of them. This is the honest analogue of "more games arrive". Counts from
  `tools/mcts/scratchcurve/count_subsets.py`; the trainer's own count of U-train matches.

| arm | strong records | games | samples (steps of 256) | seen self-play / imitation rows | wall (1 thread) |
|---|---|---|---|---|---|
| scratch-strong-25pct | 281,287 | 4,431 | 4M (15,625) | 1.44M / 0.96M | 60 min |
| scratch-strong-50pct | 569,808 | 8,867 | 8M (31,250) | 3.60M / 2.40M | 108 min |
| scratch-strong-100pct | 1,127,860 | 17,685 | 16M (62,500) | 8.18M / 5.45M | 3.4 h |
| F (strong-data lane) | 824,781 | | 16M (62,500) | 8.01M / 5.34M | 2.9 h at 2 threads |

* Same passes in the three arms: about 7.3 self-play passes per record. F made 9.7 passes, so the new arms have 0.75x F's passes
  ("~11" in the strong-data doc counts all samples). The 100 % arm vs F is therefore the same compute with 37 % more data.
* Fix on the way: a group shard whose sources are all selected away now loads as an empty shard instead of raising (the whole-game share
  empties some v5dsnap groups).
* Tools: `tools/mcts/scratchcurve/` (train_arm.py, run_chain.sh, count_subsets.py, summarize.py). Output in
  `/root/deploytmp/scratchcurve-target/` (nets/<arm>/, held.json, counts.json, chain.out).

## Held sets (strongdata held_eval.py: ref4 = 4 x W5f 256/64 relabels, strong = strong-teacher records, mixed = all records of the held v5d games)

| net | ref4 CE / top-1 | strong CE / top-1 | mixed CE / top-1 | strong value CE / BSS | mixed value CE / BSS |
|---|---|---|---|---|---|
| W5f | 1.1046 / 56.8 % | 1.0915 / 54.4 % | 1.1002 / 54.2 % | 0.882 / 0.271 | 0.924 / 0.325 |
| nextcp strong-weighted-v5-only (best warm start) | 1.0929 / 57.2 % | 1.0749 / 54.9 % | 1.0938 / 54.4 % | 0.870 / 0.288 | 0.918 / 0.333 |
| nextcp strong-weighted-with-v3-pool | 1.0974 / 56.9 % | 1.0806 / 54.8 % | 1.0957 / 54.4 % | 0.881 / 0.270 | 0.924 / 0.325 |
| nextcp continued-training-control | 1.1020 / 56.7 % | 1.0864 / 54.6 % | 1.0967 / 54.4 % | 0.883 / 0.270 | 0.924 / 0.325 |
| F scratch strong (825k, 16M) | 1.1484 / 54.6 % | 1.1337 / 52.0 % | 1.1632 / 51.0 % | 0.876 / 0.284 | 0.924 / 0.328 |
| G scratch mixed (825k, 16M) | 1.1547 / 53.8 % | 1.1404 / 52.0 % | 1.1516 / 51.5 % | 0.888 / 0.261 | 0.930 / 0.319 |
| scratch-strong-25pct | 1.2126 / 51.0 % | 1.2028 / 48.9 % | 1.2216 / 48.3 % | 0.901 / 0.261 | 0.945 / 0.313 |
| scratch-strong-50pct | 1.1771 / 53.2 % | 1.1642 / 50.9 % | 1.1881 / 50.1 % | 0.876 / 0.280 | 0.927 / 0.324 |
| scratch-strong-100pct | **1.1416** / 54.5 % | **1.1256** / 52.3 % | 1.1574 / 51.1 % | 0.876 / **0.286** | 0.924 / **0.328** |

## Learning curve (held policy CE vs strong records, samples scaled with records)

| strong records | ref4 | strong | mixed |
|---|---|---|---|
| 281k (25 %) | 1.2126 | 1.2028 | 1.2216 |
| 570k (50 %) | 1.1771 (-0.0355) | 1.1642 (-0.0386) | 1.1881 (-0.0335) |
| 1,128k (100 %) | 1.1416 (-0.0355) | 1.1256 (-0.0386) | 1.1574 (-0.0307) |
| F: 825k, 16M samples (more passes) | 1.1484 | 1.1337 | 1.1632 |
| gap 100 % - W5f | +0.037 | +0.034 | +0.057 |
| gap 100 % - best warm start | +0.049 | +0.051 | +0.064 |

* **Policy is clearly data-limited, and the curve is still straight.** Each doubling of records (with samples doubled too) cuts held CE by
  0.035 / 0.039 / 0.031. The two steps are equal on the deep sets, so there is no bend yet; only mixed flattens a little.
* **Value is not data-limited.** At 50 % the scratch value head already matches F's. At 100 % it beats W5f on value BSS on both strong
  (0.286 vs 0.271) and mixed (0.328 vs 0.325), second only to the best warm start.
* F as a fourth point: at the same 16M samples, 825k -> 1,128k records (+37 %) gained only 0.007 / 0.008 / 0.006. On the
  constant-pass line the 825k point would sit at about 1.158 on ref4; F (1.148) beats it by about 0.009 because it made more passes. So
  the slope above is data AND compute together. At fixed compute, more data alone helps much less. A scratch run on 2x the records needs
  2x the samples (32M, ~7 h at 1 thread, ~3 h at 2-3 threads).

Extrapolation (`summarize.py`). N = strong records at which the scratch CE reaches the target, with samples scaled at the same passes:

| fit | ref4: W5f / best warm | strong: W5f / best warm | mixed: W5f / best warm |
|---|---|---|---|
| log-linear (3 points; local 2-point slope gives the same within 0.1M) | 2.3M / 2.9M | 2.1M / 2.8M | 3.9M / 4.4M |
| power law toward a floor 0.02 below the best warm start (pessimistic bend) | 4.0M / 8.5M | 3.2M / 8.1M | 13.9M / 25.6M |

* Honest uncertainty: three points from one seed, collinear on the deep sets, so the fit cannot tell a straight log line from a bend
  that starts just past 1.1M. Held-set noise is about +-0.005 on ref4 (8,580 records) and smaller on strong / mixed. The deep-set crossing
  with W5f lies at **~2-4M strong records** (roughly 2x-3.5x today's). Catching the best warm start is a moving target, because the warm
  nets get the same new data: 3-8M on the deep sets, and the mixed set needs more (4-25M). At the recent generation rate (>= 235k strong
  records per day, more now) 2.3M is about 5 days away and 4M about 12.
* Policy CE is not play strength. F at +0.044 ref4 CE was -22.5 prior-only and -9.9 S2 vs W5f. The prior-only bench below shows where
  the 100 % arm stands.

## Prior-only bench (sims=1/1, 480 seeds 1,000,000+, paired vs W5f)

The next-checkpoint binary was gone by then, so this branch was built fresh (`cargo build --release -j 1`, nice 10, 10 min;
`/root/deploytmp/scratchcurve-target/build/release/mcts_tables`). nextcp/bench.py takes `BENCH_ROOT` / `BENCH_BIN` and summarize.py takes
`BENCH_DIR`. W5f was re-benched on the new binary: 65.62 % win, the same as the stored next-checkpoint file. 1 worker, about 5 min per net.

| net | win | won by R6 | final VP | margin | end round | paired vs W5f |
|---|---|---|---|---|---|---|
| W5f | 65.6 % | 30.8 % | 8.89 | +0.90 | 6.81 | |
| scratch-strong-100pct | 46.5 % | 12.3 % | 8.15 | -0.66 | 7.12 | **-19.2 +- 2.9** pp |
| F (re-benched here) | 44.8 % | 13.8 % | 8.02 | -0.84 | 7.09 | -20.8 +- 3.0 pp (strong-data lane: -22.5) |

100 % vs F paired: +1.7 +- 3.0 pp, so the 0.007 CE gain does not show in play at 480 seeds. The prior-only gap tracks the CE gap: about
-19 pp at +0.037 ref4 CE, while the warm starts at -0.012 CE were +5 pp. The scratch nets are again slow (won by R6 -18.5 pp, longer
games). Held CE is not within 0.02 of W5f (+0.037), so no S2 bench, as specified.

## scratch-all-weighted (all 5.67M v5 records, strong x3, from scratch): estimate only, not run

* That run is about 7.9M weighted rows at 32M samples (about 4 passes). Strong rows get about 43 % of the self-play samples (about 7M),
  which is roughly the strong exposure of the 100 % arm (8.2M) at twice the compute.
* The earlier scratch-on-all result (S5d, 32M samples) was +0.045 held CE over W5f, and G (mixed, 825k) was behind F on the deep sets.
  The 100 % strong-only arm is already at +0.034 to +0.037 on the deep sets at half that compute. The weak teachers' policy targets are
  what the strong-only recipe avoids.
* Expected: about equal on the deep sets, perhaps 0.01 better on mixed, for 2x compute. **Not the better scratch recipe now.** Strong-only
  with more records (and samples scaled) is the cheaper route. scratch-all-weighted only makes sense if strong generation stalls.
* Not run: ~7 h of the one core.

## Verdict

Not yet. With today's 1.13M strong records a strong-only scratch net is +0.034 to +0.037 held CE behind W5f on the deep references,
+0.05 behind the best warm start. Its value head is already at W5f's level. The learning curve is still log-linear (-0.035 CE per doubling
of records and samples), which puts parity with W5f at about 2-4M strong records (one to two weeks of generation) with 32M+ samples. Parity
with the warm-start nets comes later, since they improve on the same data.
