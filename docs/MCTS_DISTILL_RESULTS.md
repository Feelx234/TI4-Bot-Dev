# MCTS distillation from large-search games (lane distill-1)

Branch `core-mcts-distill-1` (from `core-mcts-selfplay-3`, 2c77bd1b4). Not pushed. Stages 1-6 are done; gen-b (teacher net-d1) is running, see the end.

## Setup

* Teacher: net `/root/deploytmp/mcts-selfplay/loop3-mean/gen2/net/weights.t4w` (mean pool, d 48), search 256/64 (full/fast), m = 8, Gumbel 1,
  playout-cap full fraction 0.25, half budget for move/closing, rule bot version 7. The 256/64 net scaled +12.3 points of win share over 64/16
  on 960 paired games (67.7 % against 55.4 %).
* Targets (as in self-play): policy = the Gumbel/sequential-halving improved policy of the full searches, value = TD(0.95) toward the outcome
  (win logits) and the final VP (aux, /10 in the loss).
* Code: `mcts_selfplay --rule3 F --m M` (a share F of the tables has ONE net seat, drawn by the seed, against three rule bots; the rest is 4-net
  self-play; only net seats are recorded), `mcts_tables --record DIR` (shard per game, written before the result line; verified identical
  VP/z/round with and without recording on 6 tables, `tools/mcts/distill/verify.sh`). Built with `-C target-cpu=x86-64-v3`.
* Generation `gen-a`: `tools/mcts/distill/gen.sh a 5000000 3000 5 21600` (5 workers, seeds 5,000,000+, at most 3,000 games / 6 h,
  `--rule3 0.5 --mix 0`), data in `/root/deploytmp/mcts-data/distill/gen-a` with `manifest.json`.
* Scaling-queue data: the queue was restarted (user request) as `tools/mcts/distill/queue2.py` (same rows, resumable, 2 workers) with
  `--record` for the 256/64, 1024/256 and 4096/1024 rows; shards in `/root/deploytmp/mcts-data/distill/scaling/<row>` and
  `scaling/manifest.json` (spec, net, seeds, table file). Rows finished earlier were played without recording; they are deterministic
  from `/root/deploytmp/mcts-scaling/tables/<row>.jsonl` (seed, place, seats) and can be replayed with
  `mcts_tables --tables ... --out NEW.jsonl --record DIR` to add their data (same compute again; not done). Result lines that have a `records`
  field are the recorded ones. Row `mean-r256-m16` was resumed at 259 / 480 tables: only the later tables are recorded.
* Pipeline (`tools/mcts/distill/pipeline.sh`, detached; log `/root/deploytmp/distill/pipeline.log`): wait for the generation, then
  `selfplay_train` (init = starting net, all shards but 6 held, lr 3e-4, 6 passes, imitation v7 shares 0.10 on search kinds and 0.05 on
  move/closing as a regulariser, mean pool kept, weights format unchanged), `rescore_nets.py` on the 6 held shards, then paired benches of the new
  net (64/16 and 256/64, m 8, Gumbel 0, 960 seeds 1,000,000-1,000,959 with the same places as the starting-net rows `mean-d64-m8` / `mean-d256-m8`
  in `/root/deploytmp/mcts-scaling/results`), then `analyze_d.py` (writes `/root/deploytmp/distill/distill1-bench.json`, `bench-summary.txt`):
  win share with Wilson interval, paired share difference with SE, paired VP difference with SE, P(improve) (VP higher, ties split) with a
  bootstrap interval, minimum detectable effect (2.8 SE), for the first 480 and all 960 seeds. Choice fine-tune (not retrain): the data
  (~0.3 M records) is small next to the 1.96 M imitation records, and the target is a search improvement over this very net.

## Throughput

Generation `gen-a` finished on 2026-11-10 at 00:03 Berlin: **3,000 games in 17,528 s (4.9 h), about 616 games/hour** on 5 workers (the scaling queue used 2
more cores; 1,400-1,420 simulations/s per worker), 318,203 records (106 per game; the 4-net self-play tables give about 4x the records of the one-seat
tables).

## Results: the first distilled net (`net-d1`)

* **Data.** gen-a 318 k records (3,000 games; 5 shards, 7,059 records, held out) + the scaling queue's recorded shards at that moment; 1,866 training
  shards in the snapshot (`train-all`). Fine-tune from the start net, 8,868 steps of batch 256 (2.27 M samples: 0.99 M self-play, 0.17 M imitation
  records of v7; 378 k "new" records x 6 passes), 680 s on 6 threads. Imitation shares 0.10 (search kinds) and 0.05 (move / closing), lr 3e-4.
* **Training curve** (trainer's own held shard, 1 shard of gen-a): policy CE against the search target 1.108 -> 1.010, value CE against the TD target
  1.011 -> 0.995, value CE against the outcome 0.536 -> 0.451; mean training loss 2.150 (policy 1.153, value 0.994).
* **Rescore on the 5 held gen-a shards (7,059 records, common set)**:

| net | policy CE vs search | top-1 vs search | value CE vs TD | value CE vs outcome | imitation top-1 (search / keep kinds) |
|---|---:|---:|---:|---:|---:|
| start | 1.264 | 45.1 % | 1.122 | 1.129 | 69.3 / 79.2 % |
| distilled-1 | **1.210** | **48.4 %** | **1.112** | **1.083** | 71.5 / 80.5 % |

  The imitation agreement did not fall (it rose 2 points), so the 0.10 / 0.05 imitation shares were a sufficient regulariser here.
* **Paired bench**, rule bot v7, net seat against 3 rule bots, m 8, Gumbel 0, the same seeds and places as the starting net's rows
  (`bench-summary.txt`; MDE = 2.8 SE of the paired share difference):

| budget | games | start win share (Wilson) | distilled-1 win share (Wilson) | paired share diff | paired VP diff | P(improve) [bootstrap 95 %] | MDE (80 %) |
|---|---:|---|---|---:|---:|---|---:|
| 64/16 | 480 | 56.2 % (51.8-60.6) | **66.5 % (62.1-70.5)** | +10.2 +- 3.0 | +0.42 +- 0.11 | 55.4 % [52.1, 58.6] | 8.4 |
| 64/16 | 960 | 55.4 % (52.3-58.5) | **67.2 % (64.2-70.1)** | **+11.8 +- 2.1** | +0.46 +- 0.08 | 55.9 % [53.5, 58.2] | 5.9 |
| 256/64 | 480 | 69.4 % (65.1-73.3) | 74.8 % (70.7-78.5) | +5.4 +- 2.7 | +0.25 +- 0.09 | 52.9 % [50.0, 55.8] | 7.7 |
| 256/64 | 960 | 67.7 % (64.7-70.6) | **75.5 % (72.7-78.1)** | **+7.8 +- 2.0** | +0.32 +- 0.07 | 54.6 % [52.5, 56.7] | 5.5 |

  The distilled net adds about +12 points at 64/16 and +8 points at 256/64 (both beyond the MDE; both with a positive VP difference of 3 to 6 SE).
  Strikingly, the distilled net at 64/16 (67.2 %) is as strong as the start net at 256/64 (67.7 %), i.e. the distillation is worth about a 4x search
  budget. A 256/64 game costs 3.5x the time of a 64/16 one, so at fixed time the distilled net is the better choice at every budget measured.

## Larger nets (stage 5; user request 2026-11-09)

`tools/mcts/distill/stage5.sh`, appended to `pipeline.sh` (runs after the small net's stages; each step skips when its output exists).

* Sizes (parameters counted on the real schema, mean pool): current d48 / 3 heads / ff 96 = 118,023. **big2** = d80, 4 heads, ff 160 = 241,289 (2.04x).
  **big4** = d96, 4 heads, ff 192, 3 system + 2 joint blocks = 470,921 (3.99x). The Rust forward pass reads every width, head count and block
  count from the weights header; parity (`cargo test --release -p ti4-mcts-net --test parity`) on a freshly exported d96/3+2 net (random
  weights, 50 records): max abs difference 3.4e-7 (< 1e-4). The same test runs on the real big2 / big4 fixtures in stage 5b
  (`/root/deploytmp/distill/parity-big.log`). Nothing needs adding to the loader.
* Recipe: from scratch (a different shape cannot be warm-started): imitation on the v7 data (`train.py --stream`, 4 epochs, lr 1e-3, batch 256, same
  held shards), then `selfplay_train` on the SAME snapshot of the distillation data as the small distilled net (`train-all` / `held` are not
  rebuilt, so the comparison is fair), same flags (lr 3e-4, 6 passes, imitation 0.10 / 0.05). Both nets train in parallel at 3 threads each.
* Deviation: the scaling queue will run for days, so stage 5 does not wait for it; it starts when the small net's pipeline ends and uses the 6
  cores the generation frees. Scaling shards recorded after the snapshot are not in the big nets' data.
* Measurements: forward time per record (`mcts_net_bench`, general and value-only) in `/root/deploytmp/distill/netbench-{start,distill1,big2,big4}.txt`;
  search speed (sims/s, s/game) from the bench rows by `analyze_big.py`.
* Benches (960 seeds, paired, 64/16 and 256/64, m 8, Gumbel 0, rule bot v7): each big net against (a) the distilled small net at the same sims, (b) the
  distilled small net at equal wall time (sims x game-seconds ratio measured at the same sims, `ratio.py`), (c) the starting net. Output
  `/root/deploytmp/distill/big-summary.txt`, `big-bench.json` (win share with Wilson interval, paired share and VP differences with SE, P(improve)
  with bootstrap interval, minimum detectable effect, first 480 and all 960 seeds).

### Results

Sizes: big2 = d80, 4 heads, ff 160 (241 k parameters, 2.04x); big4 = d96, 4 heads, ff 192, 3 system + 2 joint blocks (471 k, 3.99x). Mean pool, weights
format 1, nothing needed in the Rust loader. Parity against PyTorch on the real trained nets (200 records): **big2 8.1e-6, big4 8.0e-6** (< 1e-4).

* **Training (from scratch).** Imitation on v7, 4 epochs, 3 threads each, in parallel: big2 6,102 s, big4 10,936 s (run-v3 d48: 5 epochs, 1 thread).
  Held-out imitation top-1 by epoch (6 held v7 shards): big2 75.1 / 78.8 / 81.4 / 82.0 %, big4 73.7 / 76.9 / 78.8 / 79.7 % (run-v3 d48, 5 epochs: 81.9 %);
  value CE at the last epoch 1.060 (big2) and 1.063 (big4) against 1.054 for d48. The bigger nets do not fit the imitation data better in 4 epochs
  (big4 is slower to converge: its value CE was 3.07 / 2.46 / 1.22 / 1.06 per epoch). Then the same fine-tune as the small net on the same snapshot: big2 1,184 s, big4 1,917 s.
* **Rescore on the 7,059 held records** (common set): big2 policy CE 1.215 / top-1 48.2 % / value CE vs outcome 1.0845, big4 1.223 / 48.0 % / 1.0814, against
  distilled-1 1.210 / 48.4 % / 1.0831 and the start net 1.264 / 45.1 % / 1.129. The three distilled nets are indistinguishable on the held targets; the larger nets did not
  learn the search targets better. Imitation top-1 (search / keep kinds): big2 71.9 / 82.2 %, big4 70.2 / 80.9 %.
* **Forward time per record** (`mcts_net_bench`, d48 baseline, 200 records, 9.6 options each, x86-64-v3, box loaded): d48 120.6 us, **big2 246.2 us (2.04x)**, **big4 509.8 us (4.23x)**;
  value-only pass the same (the policy head is not the cost). In the search the games take: 64/16 3.0 s (d48), 3.5 s (big2), 4.5 s (big4) per game;
  256/64 10.5 s, 12.2 s, 16.1 s. The search is therefore 1.14x / 1.17x (big2) and 1.49x / 1.54x (big4) slower per game at equal simulations (engine time and the
  rule bots' own time dilute the net cost).
* **Bench against the distilled-1 net**, same 960 paired seeds (the equal-wall rows run the small net at 64/16 x f; f = the measured game-time ratio: big2 1.14 -> 73/18 and
  1.17 -> 300/75; big4 1.49 -> 95/24 and 1.54 -> 394/99). Win share with Wilson interval, paired differences (share in points, VP) +- SE, P(improve) with bootstrap 95 % interval,
  MDE of the share difference (80 % power):

| comparison | n | new share | base share | paired share diff | paired VP diff | P(improve) | MDE |
|---|---:|---|---|---:|---:|---|---:|
| big2 64/16 vs distilled-1 64/16 (equal sims) | 960 | 69.0 % (66.0-71.8) | 67.2 % (64.2-70.1) | +1.8 +- 2.0 | +0.01 +- 0.07 | 50.5 % [48.2, 52.7] | 5.6 |
| big2 64/16 vs distilled-1 73/18 (equal wall) | 960 | 69.0 % (66.0-71.8) | 68.9 % (65.9-71.7) | +0.1 +- 2.0 | +0.01 +- 0.07 | 49.2 % [47.1, 51.5] | 5.6 |
| big2 256/64 vs distilled-1 256/64 (equal sims) | 960 | 75.4 % (72.6-78.0) | 75.5 % (72.7-78.1) | -0.1 +- 1.9 | -0.06 +- 0.06 | 49.8 % [47.9, 51.9] | 5.3 |
| big2 256/64 vs distilled-1 300/75 (equal wall) | 959 | 75.4 % (72.6-78.0) | 73.3 % (70.4-76.0) | +2.1 +- 1.9 | +0.01 +- 0.06 | 50.5 % [48.5, 52.5] | 5.4 |
| big4 64/16 vs distilled-1 64/16 (equal sims) | 960 | 69.9 % (66.9-72.7) | 67.2 % (64.2-70.1) | +2.7 +- 2.0 | +0.09 +- 0.07 | 51.8 % [49.7, 54.0] | 5.6 |
| big4 64/16 vs distilled-1 95/24 (equal wall) | 960 | 69.9 % (66.9-72.7) | 67.3 % (64.3-70.2) | +2.6 +- 2.0 | +0.16 +- 0.07 | 50.9 % [48.8, 53.1] | 5.6 |
| big4 256/64 vs distilled-1 256/64 (equal sims) | 960 | 75.5 % (72.7-78.1) | 75.5 % (72.7-78.1) | +0.0 +- 1.9 | -0.05 +- 0.06 | 49.6 % [47.7, 51.6] | 5.2 |
| big4 256/64 vs distilled-1 394/99 (equal wall) | 960 | 75.5 % (72.7-78.1) | 75.0 % (72.2-77.6) | +0.5 +- 1.9 | -0.02 +- 0.06 | 49.6 % [47.6, 51.6] | 5.4 |

  The first 480 seeds agree (largest deviations: big2 256/64 equal wall +4.6 +- 2.7 on 479 games, big4 64/16 equal sims +2.9 +- 2.8). Against the start net the larger nets give
  big2 +13.5 +- 2.1 (64/16) / +7.7 +- 1.9 (256/64), big4 +14.5 +- 2.1 / +7.8 +- 2.0, i.e. the same gain as the small distilled net (+11.8 / +7.8); none of the
  net-size effects is distinguishable from 0 (all |diff| <= 2.7 points against MDEs of 5.2 to 5.6).

## Recommendation (small distilled net and larger nets)

* **Adopt the distilled net** (`/root/deploytmp/mcts-data/distill/net-d1/weights.t4w`, d48, mean pool, weights format 1): +11.8 points of win share at 64/16 and +7.8 at 256/64 over the
  starting net on 960 paired games, both beyond the minimum detectable effect, VP +0.46 / +0.32, P(improve) 55.9 % / 54.6 % (lower bounds 53.5 / 52.5 %). It costs nothing at run time.
* **Do not adopt the larger nets.** Point estimates at equal simulations are +1.8 / +2.7 (64/16) and -0.1 / 0.0 (256/64), at equal wall time +0.1 / +2.6 (64/16) and +2.1 / +0.5 (256/64): inside the noise
  (MDE about 5.5), they are 1.1-1.5x slower per game, and their held-out policy / value CE is no better. By the standing rule (adopt on a positive point estimate) big4 at 64/16 would
  qualify (+2.7 equal sims, +2.6 / VP +0.16 at equal wall), but the effect at 256/64 is nil, so the evidence says the net capacity is not the limit at this data size (about 0.38 M self-play records);
  revisit with more search data (stage 6) before spending more on size.
* The shared limit is data, not width: the same ~11 points came with 118 k, 241 k and 471 k parameters.



## Stage 6: distillation again on the scaling queue's data (user request 2026-11-10)

`tools/mcts/distill/stage6.sh`, appended to `pipeline.sh` after stage 5. It waits for `queue2.py` (it had already exited when this was written: all rows
done) and then:

1. **Replay (cores are idle once the queue ended).** `replay.py` replays, with recording, every start-net scaling row at 256/64 or more whose games
   were played before recording existed (mean-d256-m8 960, mean-r256-m8 960, mean-d256-m16 480, mean-d256-m32 480, mean-d1024-m8 240, the first 259 of
   mean-r256-m16, plus a dozen probe games), about 3,400 games, same ids / seeds / places, 8 workers. `replay_check.py` reports how many replayed games
   equal the original (vp, z) in `/root/deploytmp/distill/replay-check.txt`. Shards: `scaling/<row>-replay`.
2. **Snapshot** (`build_train6.py`; counts of games, records, held games and records, and the weight of every row in `/root/deploytmp/distill/s6-data.json`):
   `train6` = gen-a (minus the 5 shards held in stage 2) + every scaling shard (one shard per game). Held-out `held6` = those 5 shards + every 20th
   shard of each scaling row with at least 20 shards. Weights: the 1024/256 rows are repeated twice and the 4096/1024 rows four times (their search is the
   strongest teacher; a repeat is a symlink, so the shard is drawn that many times per pass); 256/64 rows and gen-a once. The `attn-d1024-m8` row's teacher
   is the attention net (another net, a strong search of the same family): kept at weight 2. Before the replay the recorded scaling data was about 72 k
   records (1,853 games) against gen-a's 311 k.
3. **Two arms, same recipe as the first distilled net** (lr 3e-4, 6 passes, imitation 0.10 / 0.05, mean pool, 4 threads each): `s6a` = from the first
   distilled net (iteration: a second round of distillation), `s6b` = from the start net on the same data (separates the data effect from the iteration effect).
4. Rescore of start / distilled-1 / s6a / s6b on `held6` (`rescore-s6.json`); paired benches of s6a and s6b on the same 960 seeds at 64/16 and 256/64
   (8 workers) against the first distilled net, the start net, and each other (`analyze_s6.py`: win share with Wilson interval, paired share and VP
   differences with SE, P(improve) with bootstrap interval, minimum detectable effect; first 480 and all 960 seeds): `s6-summary.txt`, `s6-bench.json`.

### Results of stage 6

**Two runs; the first one had a stale snapshot.** The first run (arms `s6a` from net-d1, `s6b` from the start net) was built from a `train6` snapshot that did NOT contain the replayed games:
`s6-data.json` already existed (a test run of `build_train6.py` before the replay), so `stage6.sh` skipped the rebuild. It therefore trained on gen-a + the 1,853 games the queue had recorded
(about 72 k records, weights below) only. This was found at write-up time; the stage was rerun with the replay included (`stage6r.sh`, arms `s6c` from net-d1 and `s6d` from the start net;
`build_train6r.py` = `train6` + the replay shards, the same held shards). Both runs are reported; the rerun is the one that answers the question.

**Data** (games / records, after holding out; weight = times a shard is drawn per pass; teacher = the start net unless noted):

| row | search | weight | games | records | in run 1 | in rerun |
|---|---|---:|---:|---:|---|---|
| gen-a | default 256/64, gumbel 1 | 1 | 2,900 (5 shards held) | 311,144 | yes | yes |
| mean-r256-hnone | round, 256/64, no horizon | 1 | 456 | 17,663 | yes | yes |
| mean-r256-k8 | round, k 8 | 1 | 456 | 17,291 | yes | yes |
| mean-r256-m16 | round, m 16 (second half of its 480 games) | 1 | 210 | 8,141 | yes | yes |
| mean-r1024-m8 | round, 1024/256 | 2 | 228 | 8,873 | yes | yes |
| mean-d1024-m8 / m32 | default 1024/256 | 2 | 114 / 228 | 4,837 / 9,414 | yes | yes |
| attn-d1024-m8 | default 1024/256, teacher = the attention net | 2 | 114 | 4,606 | yes | yes |
| mean-d4096-m8 | default 4096/1024 | 4 | 23 | 948 | yes | yes |
| replay mean-d256-m8 | default 256/64 | 1 | 960 | 38,517 | no | yes |
| replay mean-r256-m8 | round 256/64 | 1 | 960 | 37,014 | no | yes |
| replay mean-d256-m16 / m32 | default 256/64, m 16 / 32 | 1 | 480 / 480 | 19,067 / 19,047 | no | yes |
| replay mean-d1024-m8 | default 1024/256 | 2 | 240 | 10,045 | no | yes |
| replay mean-r256-m16 | round, first 259 games | 1 | 259 | 9,946 | no | yes |

  Held out (`held6`): the 5 gen-a shards (7,059 records) and every 20th shard of each scaling row (about 3,900 records), 10,921 records in all. The replay itself reproduced all 3,379 replayed (plus 8 probe)
  games exactly (vp and z identical, `replay-check.txt`). Run 1 trained on 413,439 "new" records (2.48 M samples, 9,689 steps), the rerun on 557,127 (3.34 M samples, 13,057 steps), lr 3e-4,
  imitation 0.10 / 0.05, 4 threads each, about 15 and 20 minutes.

**Training** (mean loss over the run; policy / value): s6a 2.116 (1.135 / 0.978), s6b 2.141 (1.157 / 0.981), s6c 2.108 (1.136 / 0.969), s6d 2.127 (1.153 / 0.971).

**Rescore on `held6`** (10,921 records, policy CE / top-1 vs search / value CE vs TD / value CE vs outcome / imitation top-1 on search kinds):

| net | policy CE | top-1 | value CE TD | value CE outcome | imit. top-1 search / keep |
|---|---:|---:|---:|---:|---:|
| start | 1.242 | 46.2 % | 1.072 | 1.051 | 69.3 / 79.2 % |
| distilled-1 | 1.176 | 50.3 % | 1.059 | 0.997 | 71.5 / 80.5 % |
| s6a (from d1, run 1) | 1.173 | 49.9 % | 1.062 | 0.997 | 71.8 / 81.2 % |
| s6b (from start, run 1) | 1.184 | 49.5 % | 1.063 | 1.003 | 70.9 / 80.5 % |
| s6c (from d1, rerun) | 1.173 | 50.0 % | 1.064 | 0.993 | 71.8 / 81.7 % |
| s6d (from start, rerun) | 1.184 | 49.3 % | 1.066 | 0.999 | 71.1 / 81.1 % |

  On the held targets all four are the same as distilled-1 within about 0.01 CE; the held set is mostly start-net-taught data (the net-d1 teacher was never used), so it cannot show a difference.

**Benches** (960 paired seeds, rule bot v7, net seat vs 3 rule bots, Gumbel 0, m 8; share difference in points +- SE; VP difference +- SE; P(improve) with bootstrap 95 % interval; MDE at 80 % power
is 5.2-6.3 points; the first 480 seeds agree in sign everywhere). Win shares: start 55.4 % (52.3-58.5) at 64/16 and 67.7 % (64.7-70.6) at 256/64; distilled-1 67.2 % (64.2-70.1) and 75.5 % (72.7-78.1).

| net | budget | win share (Wilson) | vs distilled-1: share / VP / P(improve) | vs start: share / VP / P(improve) |
|---|---|---|---|---|
| s6a (run 1) | 64/16 | 63.6 % (60.6-66.6) | -3.5 +- 2.1 / -0.13 +- 0.07 / 48.2 % [45.8, 50.5] | +8.2 +- 2.2 / +0.33 +- 0.08 / 54.2 % [51.8, 56.7] |
| s6a (run 1) | 256/64 | 73.6 % (70.8-76.3) | -1.9 +- 1.9 / -0.06 +- 0.06 / 48.3 % [46.4, 50.3] | +5.9 +- 2.0 / +0.26 +- 0.07 / 54.1 % [52.0, 56.1] |
| s6b (run 1) | 64/16 | 64.9 % (61.8-67.9) | -2.3 +- 2.0 / -0.07 +- 0.07 / 49.1 % [46.8, 51.4] | +9.5 +- 2.1 / +0.39 +- 0.08 / 55.7 % [53.3, 58.1] |
| s6b (run 1) | 256/64 | 74.5 % (71.6-77.1) | -1.0 +- 1.9 / -0.07 +- 0.06 / 49.4 % [47.4, 51.5] | +6.8 +- 2.0 / +0.25 +- 0.07 / 53.9 % [51.7, 55.9] |
| **s6c (rerun, from d1)** | 64/16 | 61.3 % (58.1-64.3) | **-5.9 +- 2.1** / -0.20 +- 0.07 / 46.5 % [44.2, 48.9] | +5.8 +- 2.2 / +0.26 +- 0.08 / 54.0 % [51.5, 56.4] |
| **s6c (rerun, from d1)** | 256/64 | 70.5 % (67.6-73.3) | **-5.0 +- 1.9** / -0.15 +- 0.06 / 46.7 % [44.7, 48.7] | +2.8 +- 2.0 / +0.17 +- 0.07 / 52.4 % [50.2, 54.5] |
| s6d (rerun, from start) | 64/16 | 63.4 % (60.3-66.4) | -3.8 +- 2.2 / -0.21 +- 0.07 / 47.4 % [45.3, 49.9] | +8.0 +- 2.2 / +0.24 +- 0.08 / 52.6 % [50.0, 54.9] |
| s6d (rerun, from start) | 256/64 | 71.9 % (68.9-74.6) | -3.6 +- 1.9 / -0.19 +- 0.06 / 48.5 % [46.4, 50.4] | +4.2 +- 2.1 / +0.13 +- 0.07 / 52.6 % [50.4, 54.8] |

  Arm comparison (from d1 vs from the start net, same data): run 1 s6a - s6b = -1.2 +- 2.1 (64/16), -0.8 +- 2.0 (256/64); rerun s6c - s6d = -2.2 +- 2.1, -1.4 +- 1.9 (VP +0.02 / +0.04): no difference
  (so starting from the distilled net gave no benefit: the iteration effect is nil, and the data effect is what is left, i.e. negative against net-d1).

**Reading.** More start-net-taught data did not help: every stage-6 net is 1 to 6 points below net-d1 (the rerun with the 3,400 replayed games is the worst, -5.9 / -5.0 for s6c, significant at about 2.5 SE) and
only +3 to +9.5 above the start net. Why, as far as the numbers say: (1) the first distillation already extracted what 3,000 games of the start net's 256/64 search can teach; the second batch has the same
teacher, so it adds samples, not information, and the net-d1 initialisation gets pulled back toward the start net's targets (for the same reason the arm started from d1 ends no better than the one from the start net).
(2) The scaling rows are a heterogeneous mix (round-deep and default searches, m 8 / 16 / 32, 256 to 4096 simulations, a different net for one row) whose targets are not all from the budget the net is later
used at; the replay adds about 144 k weighted records of them (a 35 % larger snapshot, 13 k steps at the same lr: more drift from net-d1; untested, the number of passes was not varied). (3) Quality: those games are
the start net's, a weaker teacher than net-d1 would be; the recorder's value targets are the TD chain over the start net's own root values. The held targets cannot decide this (all the same). Untested; the next
experiment below tests (3).

### Which scaling rows are valid training data, in particular the round-deep rows

All rows that were recorded are valid targets for every decision kind. In round mode only the tree below the root differs: `MctsAgent::search` runs the same root procedure for a major question
(Gumbel top-m + sequential halving over the root's candidates, `improved_policy(logits, completed Q)` over ALL candidates, root value = mean backed-up value of the root), only with round-deep lines
(minor `Move` questions inside a line are answered by the policy's argmax; combat dice sampled; horizon = next round). A real `Move` question (a minor one) is searched by the default search
(half budget, `half_kinds`) as always. `Recorder::note` takes `r.policy` / `r.cands` / `r.root_value` from whichever search ran, so every full search of every tree kind has a per-option search distribution
and a root value, of the same form as in the default search; the TD chain runs over the root values of all searches (full and fast) of the seat. Differences: in the round-deep rows the Q behind the improved
policy comes from lines that run to the end of the round (values at the horizon), and the recorded value is of that tree (a different bias from the default tree); neither row type is weighted by the trainer
beyond the repeat weights above (the trainer has no per-kind or per-row weight for self-play records). No kind is value-only. Not recorded: the 64/16 rows (`mean-r64-m8`, `mean-d64-*`, v3 / attn 256 rows
of other nets) and `mean-d64-full`; of the round rows `mean-r256-m8` (960 games) was only added by the replay (rerun), `mean-r256-m16` (first 259 games) likewise, `mean-r1024-m8`, `mean-r256-hnone`, `mean-r256-k8` and
`mean-r256-m16` (second half) were recorded live. In run 1 the round rows were 1,350 of the 1,853 recorded scaling games (73 %); in the rerun 2,569 of 5,232 (49 %).

## Final recommendation across stages 1-6

* **Adopt net-d1**: `/root/deploytmp/mcts-data/distill/net-d1/weights.t4w` (d48, mean pool, weights format 1; also `model.pt` there). +11.8 points at 64/16 and +7.8 at 256/64 over the start net on 960 paired games
  (beyond the MDE; P(improve) 55.9 % / 54.6 %), no extra run-time cost. No later net improved on it.
* Not adopted (kept for reference): the larger nets `/root/deploytmp/mcts-data/distill/net-big2/weights.t4w`, `net-big4/weights.t4w` (no gain, 1.1-1.5x slower), the stage-6 nets
  `net-s6a`, `net-s6b`, `net-s6c`, `net-s6d` (all 1-6 points below net-d1; they beat the start net by +3 to +9.5). The starting net stays at
  `/root/deploytmp/mcts-selfplay/loop3-mean/gen2/net/weights.t4w`.
* What did not help: width (stage 5) and more of the same start-net-taught data (stage 6). **Next generation**: new data with net-d1 as the TEACHER (the actual iteration step: net-d1's 256/64
  search is a better teacher than the start net's, and the net being trained is then on-policy for its data). Generation `gen-b` (teacher net-d1, round-deep 256/64 since its records are valid targets for all
  decisions, 8 workers, seeds 6,000,000+, then fine-tune from net-d1 on gen-b + gen-a, rescore, the same paired 960-seed benches against net-d1 and the start net) was launched for this; log
  `/root/deploytmp/distill/pipeline_b.log`. A clean test of the teacher effect should keep the amount of data comparable (about 3,000 games).
