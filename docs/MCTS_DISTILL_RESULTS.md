# MCTS distillation from large-search games (lane distill-1): WIP

Branch `core-mcts-distill-1` (from `core-mcts-selfplay-3`, 2c77bd1b4). Not pushed. Status written 2026-11-09 19:30 Berlin: generation is running,
training and benches are queued in a detached pipeline. **The results section below is empty until the pipeline finishes.**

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

## Throughput (so far)

At 896 s: 150 games, 15.8 k records (105 records per game), 5 workers, 1,400 simulations/s per worker: about 600 games/hour. 3,000 games
would take about 5 h.

## Results

TODO (fill from `/root/deploytmp/distill/{train-d1.log,rescore.json,bench-summary.txt,distill1-bench.json}`): data size, training curves,
held-out rescore, bench table, recommendation.

## Larger nets (stage 5, queued; user request 2026-11-09)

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

Results: TODO when the stage has run.


## Stage 6: distillation again on the scaling queue's data (queued; user request 2026-11-10)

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
