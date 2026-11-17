# Exact evaluator speed items, the FMA flag and an f16 measurement (2026-11-17, branch `core-mcts-speed-fma-1`)

Follows `docs/NET_REVIEW.md` (branch `net-review-1`), speed ideas 1, 3 and 4. Work files: `/root/deploytmp/speedfma/` (scripts `build.sh`,
`run.sh`, `nb.sh`, `tim.sh`, `cmp.py`; results `nb.txt`, `tim.txt`, `tim-round1.txt`, reference dumps and 20-table recordings in `ref/`).
Nothing deployed, nothing pushed, no training.

## Answer first

* Three exact items are in: the **system-block cache** (review idea 3), a **tight f16 input-rounding loop with F16C** (idea 4) and **run-time AVX2
  dispatch** of `gemm`, `axpy`/`Linear::add_row`, `exp_shifted` and `Norm::row(s)` (idea 1). None changes a bit: every build gives the bits it gave
  before (2,000 held records: 0 differing outputs; 20 recorded tables: identical result lines and 400 identical shard files), for the baseline
  build (the alpha server) and for the `x86-64-v3` build (the generator).
* **Generator** (`x86-64-v3`, 64/16): -7.3 % instructions per game (rounding -3.2 %, cache -4.3 %); in cycles about -2 to -4 % (the box was at
  load 14-16 and per-run cycles move by +-5 %).
* **Alpha server** (baseline build): -21 % instructions and about -13 % cycles per game; the forward pass goes from 280 to 170 us. With
  `TI4_NET_FMA=1` it is 151-159 us (as fast as the generator), at the cost of the FMA numerics.
* **FMA** is a flag now (`TI4_NET_FMA`, cargo feature `fma`). Default: fused where the build was compiled with FMA (the generator, unchanged),
  separate multiply and add everywhere else (the alpha server, unchanged and equal to the wasm). Fused vs separate: 0.18 % of the kept-option
  probabilities change their f16 value, top-1 100 %, max logit difference 1.5e-5; separate costs +10 % on the forward pass (about 1.4 % of a game).
* **f16**: storing the weights as f16 costs nothing measurable in quality (policy CE +0.00003, top-1 99.95 %) but gains nothing in speed: +4 % on
  the forward pass and +3.5 % instructions / +4 % cycles per game (the F16C conversions cost more than the halved 0.5 MB, which sits in L2
  anyway). This CPU (EPYC Genoa) has no `avx512_fp16`, so f16 arithmetic is not possible; only F16C conversion. Below the 5 % bar: no bench was run.

## 1. The items

| item | where | saving (generator, v3) | saving (alpha, baseline) | bits | flag |
|---|---|---:|---:|---|---|
| f16 input rounding: `ti4_mcts_net::round_inputs` / `f16_round_slice`, one loop per block, F16C 8 at a time (a chunk with a NaN takes the scalar path) | `eval.rs`, `greedy.rs` | -3.2 % instructions | -2.6 % instructions | identical (checked over all 2^32 inputs, `f16_round_slice_is_f16_round_everywhere`) | none (always on; scalar path without F16C) |
| system-block cache: key = count, adjacency bits and float bits of the filled system rows (dense), full-key compare on a hash hit, FIFO | `Net::run` step 1, `Scratch` | -4.3 % instructions | -4.9 % instructions | identical (exact key; `the_system_block_cache_is_exact`) | `TI4_NET_SYS_CACHE=N` entries, 0 = off, default 256 (about 9 MB per MCTS seat at most) |
| run-time AVX2 copies of the kernels (`#[target_feature(enable = "avx2,fma")]`, `is_x86_feature_detected!`) | `ti4-mcts-net` | none (the build is AVX2 already) | -14 % instructions, forward 280 -> 170 us | identical to the scalar copy (`the_avx2_kernels_are_bit_identical_to_the_static_ones`) | `TI4_NET_SIMD=0` turns the dispatch off |
| FMA in `gemm` | `ti4-mcts-net` | (on by default: unchanged) | +2.7 % fewer instructions, forward 170 -> 151-159 us, about -3 % cycles | NOT identical (section 2) | `TI4_NET_FMA=1\|0`; cargo feature `ti4-mcts-net/fma` makes 1 the default |

Measured: forward pass `mcts_net_bench`, 2,000 held v5b records (`reach/data/v5b-held`), W5f, 1 core, nice 10, variants interleaved, two rounds:

| build, kernel | us per record |
|---|---:|
| baseline old | 273 / 287 |
| baseline new, `TI4_NET_SIMD=0` | 278 / 290 |
| baseline new, AVX2 run-time, separate | 170 / 170 |
| baseline new, AVX2 run-time, `TI4_NET_FMA=1` | 151 / 159 |
| v3 old (fused) | 150 / 155 |
| v3 new (fused) | 153 / 155 |
| v3 new, `TI4_NET_FMA=0` | 167 / 170 |

Games: the first 20 tables of `ownseat/b960-w5f-off.tables.jsonl` (W5f `sims=64/16` vs 3 rule bots), 1 worker, `perf stat`. Instructions are exact
(every exact variant plays the same games); cycles are the mean of three interleaved rounds on one core, +-5 % noise:

| variant | G instructions | G cycles |
|---|---:|---:|
| v3 old | 776 | 359 |
| v3 new, cache off | 752 | (one round: 378 / 408, contended) |
| v3 new, cache 256 or 1,024 | 720 | 360 (rounds 2-3: 349 against 355) |
| baseline old | 953 | 411 |
| baseline new, no dispatch, cache off | 928 | 391 |
| baseline new, AVX2 dispatch, cache off | 795 | 368 |
| baseline new, default (dispatch + cache) | 756 | 356 |
| baseline new, `TI4_NET_FMA=1`, cache off (round 1 only) | 774 | 350 |

The cache key costs about 12 us per pass that misses (bench of 2,000 distinct records, every pass a miss); in play about half of the passes hit and
save about 56 % of a pass, so the net saving is about 30 us per pass. A sparse key (nonzero entries only) cost 15-25 us per miss (branches) and was
dropped. 256 entries hit as often as 1,024.

Identity checks (`--ref` 0 differing bits of 31,318 outputs; `cmp.py`: 20 result lines and 400 shard files identical):
baseline new vs baseline old; v3 new vs v3 old; baseline new `TI4_NET_FMA=1` vs v3 old (dispatched fused = compiled fused); v3 new
`TI4_NET_FMA=0` vs baseline old; baseline new `TI4_NET_SIMD=0` vs baseline old; the `f16-experiment` build with `TI4_NET_F16` unset vs v3 old.

## 2. FMA numerics

Fused (generator) against separate (alpha server, wasm) on the 2,000 held records: 21,130 of 31,318 outputs (67 %) differ in their bits, 53.7 % of
the logits, max abs difference 1.5e-5; 0.18 % of the 12,402 kept-option probabilities get another f16 value (what a recording stores); top-1 100 %;
policy CE against the recorded targets identical to 5 decimals; actor win probability differs by 4.5e-8 on average (max 4.2e-7). On the 20 tables
the games are identical (every result line), the recorded `pi` differs in 16 of the 20 shards.

So the two numerics are interchangeable for play; they only break bit-identity between the generator and the server/wasm. The defaults keep every
build's numbers as they were. `ti4_mcts_net::kernel()` names what runs (`mcts_net_bench` prints it).

## 3. f16 (cargo feature `ti4-mcts-net/f16-experiment`, bench only, never shipped)

`TI4_NET_F16`: `w` weights rounded to f16 at load (f32 compute); `ws` the same weights stored as f16 and converted by F16C inside `gemm` and
`add_row` (bit-identical to `w`: checked, 0 differing bits); `a16` also every product input rounded to f16 (f16 multiplies with f32 accumulation);
`bf16` weights and product inputs rounded to bf16 (what `vdpbf16ps`, which Genoa has, would compute). Against the f32 reference (fused, v3), 2,000
held v5b records:

| variant | top-1 agreement | policy CE vs pi (ref 1.08723) | KL(ref \|\| this) | kept probabilities with another f16 value | actor win prob diff mean / max | max logit diff |
|---|---:|---:|---:|---:|---:|---:|
| f16 weights (`w` = `ws`) | 99.95 % | +0.00003 | 4.2e-7 | 69 % | 7.7e-5 / 6.7e-4 | 0.025 |
| f16 weights + f16 inputs (`a16`) | 99.95 % | +0.00003 | 4.8e-7 | 72 % | 1.2e-4 / 8.4e-4 | 0.025 |
| bf16 weights + inputs | 99.70 % | -0.00006 | 3.3e-5 | 96 % | 1.2e-3 / 1.6e-2 | 0.16 |

Speed of `ws` (the only variant this CPU can run faster in principle): forward pass 156.5 / 164.8 / 156.0 us against 151.7 / 149.8 / 155.5 for f32
(+4 %); 20 games: 745 against 720 G instructions (+3.5 %), cycles 354 / 344 against 337 / 333 in the two uncontended rounds (+4 %). The weights
(126 k parameters, 0.5 MB) already live in L2; halving them saves no misses, and every weight load gains a `vcvtph2ps`. f16 compute needs
`avx512_fp16` (Sapphire Rapids and later), which `lscpu` does not list here; bf16 compute (`vdpbf16ps`) would need a new kernel layout and its
quality is ten times worse in KL. Quality loss is negligible for f16, but the speed gain is negative, so the 480-seed S2 bench was not run.

## 4. How to use the flags

* Generation (`tools/mcts/build_bins.sh`, `x86-64-v3`): nothing to do. The rounding loop and the cache are on, FMA stays on (the data keeps the
  numerics it had). `TI4_NET_SYS_CACHE=0` turns the cache off; `TI4_NET_FMA=0` would switch the generator to the server's numerics (+10 % forward).
* A baseline build (`cargo build --release`, the alpha server): AVX2 dispatch and the cache are on by default with the old (separate) numerics.
  `TI4_NET_FMA=1` in the server's environment, or `--features ti4-mcts-net/fma` in the build, gives the fused kernel (a further -11 % on the forward
  pass) and the generator's numbers instead of the wasm's.
* The kernels need `unsafe` to call a `#[target_feature]` function: `ti4-mcts-net` therefore carries the workspace lint table itself with
  `unsafe_code = "deny"` (not `forbid`) and allows it per function, each with a SAFETY comment.

## 5. The alpha server (not deployed)

Rebuild the server from this branch with the usual `deploy.sh` (plain `cargo build --release`): it then uses the AVX2 kernel when the alpha's CPU has AVX2 + FMA
(with the other two items: -13 % cycles per game at 64/16 here; the forward pass 280 -> 170 us), the cache (at most 9 MB per MCTS seat) and the
rounding loop, with bit-identical play. Recommended: ship it as is (separate numerics, bit-identical to today and to the offline wasm). Set
`TI4_NET_FMA=1` only if matching the generator's numbers matters more than matching the wasm; play quality is the same either way.
