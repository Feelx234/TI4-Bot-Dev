# MCTS data/net round 2: resume

Branch `core-mcts-data-2`, cut from `core-integration-30` (9af209f48). Not pushed. Previous round: `docs/MCTS_PREP2_RESUME.md`.

## 1. Net speed

Measured with `mcts_net_bench` on the 200 v1 fixture records (37 systems, 7 objectives, 10.7 options per record; 49 joint
tokens). The box was shared (load 6-13 on 8 cores: dataset generation, the L8 self-play agent, builds), so the clock ran at
about 3.6 GHz and single numbers move by about 5 %.

| d 64 net (run-v1) | baseline x86-64 build | `-C target-cpu=x86-64-v3` |
|---|---:|---:|
| prep-2 forward pass | 550 us | about 410 us (prep-2: -25 % cycles) |
| this round | **400 us** | **193 us** |
| this round, value-only pass | | 188 us |

| random nets, same records, v3 build | us per record |
|---|---:|
| d 64, 4 heads, ff 128 (run-v1 shape) | 193-200 |
| d 48, 4 heads, ff 96 | 152 |
| d 48, 3 heads, ff 96 | 146 |

What changed (`crates/ti4-mcts-net/src/lib.rs`), all safe code:

* **One matrix kernel** `gemm` for every product: register tiles of 6 rows x 16 columns (AVX; 6 x 8 on the baseline build) held
  in registers over the whole inner dimension; the 6 input rows packed column-major once per row block when the product has 3
  or more column blocks (the dense layers), read in place otherwise (the attention products); a last partial column block
  copied once into a zero-padded block, so every tile is full width.
* **Attention as two products per head**: scores `Q_h K_h^T` (keys transposed once, the 1/sqrt(dh) folded in) and `P V_h` with the
  values read in place from the `qkv` rows (stride 3d), written straight into the head's columns. Before: one axpy call per
  (query, channel), the main cost.
* **FMA** (`f32::mul_add`) only when the build targets FMA (`cfg(target_feature)`; without it `mul_add` is a library call).
* The exp, max, sum and LayerNorm loops written so that they vectorise (selects instead of `f32::max`, the exponent from the
  rounding constant's bits instead of a saturating cast, eight-lane partial sums); the adjacency bias built once as a 0/1 matrix
  and scaled per head; overwritten buffers are no longer zero-filled on every call.
* Profile after the change (v3, d 64): `gemm` 60 % of the cycles at about 11 multiply-adds per cycle (peak 16), exp 8 %,
  LayerNorm 4 %, the rest spread (sparse first layers, transposes, the policy head).

Tried / decided:

* **(a) d 48**: see section 3 for the accuracy; the speed gain is only 25 % (not the 44 % of the multiply-adds) because the
  softmax, LayerNorm and attention costs do not shrink with d.
* **(b) batching**: not done. The per-token layers already reuse each loaded weight row 6 times inside a tile and the weights of
  a block (128 KB at d 64) stream from L2 at about 7 bytes per cycle, far under its bandwidth; stacking the tokens of several
  records would only save the one-row remainder tiles (37 = 6 x 6 + 1). The attention stays per record anyway.
* **(d) value-only pass** (`Net::forward_value`): 3 % cheaper. The value head reads the mean of every token after the last
  block, so only the policy head is skipped. Kept as API, not worth a special leaf path.
* **(e) x86-64-v3**: `tools/mcts/build_bins.sh` builds `mcts_dataset`, `mcts_eval`, `mcts_encode_bench`, `mcts_net_bench`,
  `mcts_bench`, `mcts_ab` with `RUSTFLAGS="-C target-cpu=x86-64-v3"` into their own target dir (`/root/deploytmp/mcts-v3-target`)
  and copies them to `/root/deploytmp/mcts-data/bin-v3`. The flag lives only in that script: not in `Cargo.toml`, not in
  `.cargo/config.toml`, so the server, the wasm and every plain `cargo` build stay baseline. `ti4_mcts_net::simd()` reports what a
  binary was built for (`avx2+fma` / `baseline`); `mcts_net_bench` prints it. The script refuses to run on a CPU without AVX2/FMA.
* Parity (`tests/parity.rs`, < 1e-4): v1 fixtures 6.4e-6 baseline / 7.2e-6 v3, tiny 3e-7, random d 48 fixtures (4 and 3 heads,
  the partial-tile paths) 5e-7. The test also checks that `forward_value` gives exactly `forward`'s value. Weights format stays
  `T4MW` format 1 (the widths are in the header; nothing in the layout changed).

## 2. Data

`mcts_dataset --first 108000 --games 16000 --workers 4 --out /root/deploytmp/mcts-data/v1` (nice 10, 4 of 8 cores), built from
this branch (int-30 engine: prep-2's P3 `TurnGap` gap is fixed there) and kept as `/root/deploytmp/mcts-data/bin/mcts_dataset-i30`.
4,890 s, **16,000 games, 0 errors, 0 round-capped, 1,744,623 records** (109 per game), 6,358 picks put back into the filter;
`v1/summary-108000.json`. The directory now holds **24,000 games, about 2.68 M records, 1.2 GB** (241 shards: 80 of prep-2's run,
161 new). Rule-bot win share in the new games: Sol 41.5 %, Jol-Nar 24.5 %, Letnev 23.8 %, Xxcha 10.2 %.

## 3. Training (run-v2)

`/root/deploytmp/mcts-data/train-v2.sh OUT EPOCHS [width flags]` (a copy in `run-v2/`): streaming trainer, 2 threads each, nice 10,
lr 1e-3 one-cycle, batch 256, both runs in parallel (4 cores). Epochs chosen from the measured throughput so the one-cycle schedule
**finishes** (no cap hit; the 230-minute cap was only a guard). Held-out set fixed by `--held-shards`: run-v1's own 4 held
shards (never trained by run-v1) + 4 new shards (seeds >= 108000): 800 games, 90,955 records, 73,737 with a policy target. run-v1
was re-scored on the same set (`--eval-model`), so the three columns compare like with like.

| held-out (same 8 shards) | run-v1 (d 64, 8 k games, 3.8 epochs) | **run-v2** (d 64, 24 k, 7 epochs) | **run-v2 small** (d 48, 3 heads, ff 96, 5 epochs) |
|---|---:|---:|---:|
| top-1 all (uniform 26.6 %) | 81.6 % | **89.0 %** | 88.4 % |
| draft (13.0 k) | 72.3 | 96.3 | 95.2 |
| menu (11.2 k) | 89.0 | 92.2 | 91.1 |
| closing (50) | 94.0 | 94.0 | 94.0 |
| activate (18.4 k) | 65.5 | 72.8 | 72.5 |
| move (13.7 k) | 89.4 | 93.4 | 92.6 |
| score (14.3 k) | 94.3 | 94.5 | 94.7 |
| imperial (3.1 k) | 96.5 | 97.1 | 97.0 |
| policy CE | 0.534 | 0.332 | 0.354 |
| **value CE** (uniform 1.386, faction prior 1.309) | 1.051 | **0.998** | 0.999 |
| VP MSE | 0.0370 | 0.0348 | 0.0349 |
| value CE round 1 / 3 / 6 / 9 | 1.27 / 1.10 / 0.90 / 1.16 | 1.24 / 1.06 / 0.84 / 1.07 | 1.25 / 1.07 / 0.83 / 1.06 |
| parameters | 170,505 | 170,505 | 115,111 |
| wall | 150 min (cap) | 188 min | 105 min |

Epoch curves (top-1 / value CE): run-v2 80.5/1.038, 85.6/1.060, 87.0/1.036, 87.8/1.030, 88.4/1.022, 88.9/1.013, 89.0/0.998;
small 79.9/1.035, 85.6/1.047, 87.1/1.022, 88.2/1.013, 88.4/0.999. Both still improve slightly in the last epoch (the
anneal); the policy is near the rule bot's own noise floor on most kinds, activate (72.8 %) is the hard one. Value: -0.053 CE
against run-v1, -0.31 against the faction prior. No overfitting (train value loss 0.96, held 1.00).

## 4. Greedy net vs three rule bots (`mcts_eval`, 240 seeds, all 24 seatings, int-30 engine, v3 binaries)

`bin-v3/mcts_eval --agent policy:W --seeds 240 --first 900000 --agreement` (each seed: the all-rule baseline + the agent at each of
the 4 places; 1,200 games, 960 agent games, 0 errors). run-v1 re-run on this engine (prep-2's 22.8 % was on the older engine).

| | run-v1 | run-v2 (d 64) | run-v2 small (d 48) |
|---|---:|---:|---:|
| win share (Wilson 95 %) | 20.3 % (17.8-22.9) | **21.7 % (19.2-24.4)** | 21.6 % (19.1-24.3) |
| paired Δ win share vs the rule bot on the same seat/seed | -4.7 ± 3.4 pts | -3.3 ± 3.4 | -3.4 ± 3.4 |
| paired Δ VP | -0.38 ± 0.17 | -0.31 ± 0.17 | -0.31 ± 0.17 |
| agreement with the rule bot in play | 81.5 % | 89.1 % | 87.8 % |
| forward pass in play (v3, loaded box) | 240 us | 224 us | 172 us |
| encode in play | 191 us | 184 us | 191 us |
| Sol / Letnev / Jol-Nar / Xxcha (rule bot on that seat) | 33.9 / 21.1 / 16.9 / 9.2 (45.8 / 19.6 / 18.5 / 16.0) | 37.7 / 20.8 / 17.1 / 11.2 | 36.0 / 19.8 / 19.9 / 10.8 |

Reading: better imitation moves the greedy net towards the rule bot (+1.4 pts, not significant), it stays a little weaker (the
remaining 11 % disagreements cost more than they gain, mostly as Sol and Xxcha). The greedy policy is only the prior; the value
head (better calibrated) is what the search gains from. SPRT 0.25 vs 0.30: H0 for all three (none is at 30 %).

**Recommendation for L8**: the small net (`run-v2/small-d48/weights.t4w`) as the starting net: same value CE (0.999 vs 0.998),
0.6 pt less top-1, same play strength, 30 % cheaper (141 vs 198 us v3, 246 vs 393 us baseline). Use the d 64 net when the
search budget is set by simulations, not time.

## 5. Manifest (`/root/deploytmp/mcts-data/run-v2`)

| file | bytes | sha256 |
|---|---:|---|
| `weights.t4w` (d 64, 4 heads, ff 128; T4MW format 1) | 686,548 | `b92fd36474ef8974de29d6459c078502b92b584721faa03370f4de28b2730638` |
| `model.pt` | | `cff4cb8fd1fa5a1be60ea5c742e9a20add9487d1634a55d13c4946e53c281e3b` |
| `small-d48/weights.t4w` (d 48, 3 heads, ff 96; format 1) | 464,940 | `2b82c0122a9a9bcea869541e4a7e1badf2c2291dd898a2d47b22b60f80f08932` |
| `small-d48/model.pt` | | `958e9a4e001204553f7035e0a695ddc70cfd125fdea1ca9948e7422d61c35194` |

Also there: `log.jsonl`, `meta.json` (held shards, config, kind weights), `fixtures/` (200 parity records each, parity 1.7e-5 /
1.7e-5, both builds), the three eval JSONs, `train-v2.sh`, `eval-held.sh` (re-score a `model.pt` on the old / new / all held
shards), `summ.py`, `summ_eval.py`. The small run is also at `/root/deploytmp/mcts-data/run-v2-d48`; run-v1's re-score at
`eval-v1-all/`, `eval-v1-new/`. x86-64-v3 binaries: `/root/deploytmp/mcts-data/bin-v3/` (built by `tools/mcts/build_bins.sh` from
commit 898337ed0; the net code there is this branch's).

## Checks

| check | result |
|---|---|
| `cargo test --profile gate -p ti4-mcts-net` (baseline and v3; `TI4_MCTS_FIXTURES` = run-v1, run-v2, small, random d 48) | 3 passed; max diff 1.7e-5 |
| `cargo clippy -p ti4-mcts-net --all-targets` | clean |
| `tools/mcts/tests` (venv) | 11 passed, 1 skipped |
| `clippy_core.sh` | ok, engine warnings 41 (baseline 41) |
| `lint_core.sh` | 578 files, 0 hits |
| `check_layers.py` core / setup / chance / resolver / search / mcts | 0 violations each |
| `check_production_graph.sh` | 0 violations, 0 failed controls (strict) |

No heavy gates. Production and wasm untouched (only `ti4-mcts-net`, `tools/mcts`, docs changed). Target dirs deleted at the end
(`/root/deploytmp/md2-target`, `/root/deploytmp/mcts-v3-target`; `build_bins.sh` recreates the latter).

## Open

* The greedy net is not above the rule bot; that is expected of imitation. Next is the search with this value head (L8).
* Encode (184-191 us in play) is now as large as the forward pass: the route searches of `movable_counts` (prep-2 P2).
* Batching leaf evaluations across games (plan 3.2) is not worth it for the matrix kernel (section 1); it may still pay for
  thread scheduling in L8.
