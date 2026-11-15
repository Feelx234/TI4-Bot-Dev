# MCTS speed, lane B: the net inference (2026-11-15)

Scope: `crates/ti4-mcts-net` (forward pass) and its use in `crates/ti4-mcts` (`NetEvaluator`). Agent A owns engine, harness,
encoder, allocation and the f16 rounding of the net input; agent C owns the search algorithm and the build flags.

Measured on cores 14,15 of the loaded 16-core box (`taskset`), CPU time (`/proc/self/schedstat`, `perf stat`), generator build
flags (`-C target-cpu=x86-64-v3`, profile `gate`). Wall and CPU time of one run vary by about +-5 % under the load, so the
deterministic numbers are instruction counts, and cycles are the honest cost.

## Profile

* One forward pass of ck9 (d=48, 3 heads, 2 system blocks + 1 joint block, feature v3) on 2,000 real positions (the generator
  shards `diversity/gen/shards`): **150-175 us CPU per record, median of 3 runs 163 us** (about 2.4 M instructions, 650 k cycles,
  **IPC 3.7**). The reach net `reach-w4b` (feature v4) costs the same (160-165 us).
* Inside the forward pass (instructions / cycles): gemm 44-54 % (6x16 FMA tiles, already the register-blocked kernel), `Net::run`
  (input rows, bias build, heads) 9-11 %, attention scores and `exp_shifted` 8 + 8 %, sparse `axpy` (input rows) 6 %, LayerNorm 4-7 %.
  The code already compacts empty system/objective slots, skips zero inputs, splits the policy head, and reuses scratch buffers.
* **Share of a whole game** (perf, `b960-ck9` tables, 1 net seat 64/16 + 3 rule seats): the forward pass is **11.5 % of the CPU
  samples on 10 tables (11.7 % on 3)**: gemm 6.0, `run` 1.5, attend 1.1, axpy 1.0, exp 0.9, norm 0.9. On generator-style all-net
  tables (`dv-` ids, three tables, mixed 16/4..256/64 budgets) it is 10.0 %. A 64/16 game takes about 7 CPU seconds and makes about
  5,500 forward passes (one per node expansion: every simulation that reaches a new node, not several per leaf).
* Reconciliation with agent A's 27 %: not reproduced. The per-record cost is the same for v3 and v4 nets and the pass count per
  game is the same in a reach-mode game (`reach=1`: 3,548 and 4,903 passes on two tables). Possible reasons for the difference
  are a different table mix (more net seats per game, larger budgets) or sample attribution (inlining into callers). Whatever the
  true share `f`, a forward-pass speed-up `s` is worth `f * s` of the whole run.
* `npy::f16_round` (the net input rounding in `NetEvaluator`) is 2.3 % of game CPU; its exact fast path is left to agent A
  (`/root/deploytmp/speedb-f16.patch`: zero pass-through plus a bit-trick for the normal half range; verified identical to the
  reference over all 2^32 floats).

## Changes (all bit-exact, default on)

1. **Output cache in `NetEvaluator::evaluate`.** The forward pass is a pure function of the encoded record, and 23-27 % of the
   records of a game repeat an earlier one (measured with a hash of the whole record: 1,119 / 4,872, 1,579 / 5,734, 1,280 / 5,977
   on three games; in `reach=1` games 24-26 %). A hit returns a clone of the stored `Out`, so the floats are the very ones a new
   pass produces. The key is a 128-bit multiply-rotate hash of what the pass reads (filled system and objective rows, seats,
   globals, ids, adjacency, options, mask); the cache holds 16,384 entries per evaluator and is cleared when full. `TI4_NET_CACHE=0`
   turns it off, `TI4_NET_CACHE_STATS=1` prints passes/hits at the end of a game. `passes` now counts real forward passes only.
   Instruction count of ten 64/16 games: 495.0 G -> 472.4 G (-4.6 %); cycles 245.2 G -> 241.9 G and 247.3 G -> 245.1 G (-1.3 %;
   the forward pass runs at IPC 3.7, so the instructions it removes are cheap ones). The hit rate is a property of the search: the
   same position is evaluated again from another path, or in a later decision of the same game.
2. **Tail rows of `gemm`** use a tile of exactly the remaining 1-5 rows instead of the one-row tile (two accumulators, latency
   bound). Bit-identical (every output is the same chain of fused multiply-adds). Effect: -0.5 % instructions, not measurable in
   time. Kept because it is simpler (one generic function instead of a special kernel).
3. `mcts_net_bench` reads gz shards and directories of shards (`--max`, strided), reports CPU time, and has `--dump F` / `--ref F`
   (max abs diff, differing bit patterns, changed top-1 against a dump). `plain_shard::read` reads `.npy.gz`.
4. Test fix: `the_net_evaluator_maps_logits...` built its reference with `Encoder::default()` (feature v5 today) against the v2/v3 tiny
   fixture and panicked in the forward pass; it now uses the net's feature version. It also checks the cache (second call: hit,
   identical bits).

## Exactness

* Forward pass vs its previous version: 2,000 records of ck9, **0 differing output bits**, max abs diff 0, 0 changed top-1
  (`mcts_net_bench --ref`).
* Rust vs PyTorch parity tests (`ti4-mcts-net` `tests/parity.rs`, 5 tests): pass in the default build and the x86-64-v3 build.
* Games: 10 `b960-ck9` tables x 3 runs of the old and the new binary: identical result lines (vp, z, round, counts, acts_total).
  Also 20 tables (md5 of the sorted result lines equal) and two `reach=1` tables against the live reach binary: identical vp/round/counts.

## Tried or measured, not adopted

* `-C target-cpu=znver4` (AVX-512 available; LLVM still uses 256-bit vectors): same bits, instructions -17 % on the pure forward
  bench (35.9 G -> 29.8 G), CPU time about -5 % (146-155 vs 160-165 us). For agent C (build flags); bit-exact.
* Quantisation (f16/bf16/int8 weights): not done. The pass is compute-bound at IPC 3.7 with the weights (about 70 KB per block) in L2;
  f16 storage would add conversions and no bandwidth saving, and int8 needs an integer kernel and a measured strength check for at most
  a fraction of an 11 % share. Not worth the risk to the f32 targets.
* Batching several leaves: the search needs the result of simulation n to choose the path of n+1, so a batch without virtual loss
  changes the results; with it too (different visit counts). The kernel already reuses each weight tile across all tokens of a record
  (30-50 rows), which is what batching would add. Reported, not done.
* Faster `exp` / fewer softmax elements: the polynomial is at 2e-7 relative error; lowering the degree leaves the 1e-6 budget.

## Where the remaining time is

The forward pass is about a tenth of a game and runs near the pipeline limit. The larger levers are outside it: the encode of
every expansion (about as expensive as the forward pass), the engine's forked-position work, and the 24 % repeated records (a
position-level cache in front of the encoder would also save the encode, which is agent A's or C's area).
