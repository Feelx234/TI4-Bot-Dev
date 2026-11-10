# MCTS distillation from large-search games (lane distill-1)

Branch `core-mcts-distill-1` (from `core-mcts-selfplay-3`, 2c77bd1b4). Not pushed. Stage 6 (retraining on the scaling data) is still running; its section is TODO.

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

Results: TODO when the stage has run.
