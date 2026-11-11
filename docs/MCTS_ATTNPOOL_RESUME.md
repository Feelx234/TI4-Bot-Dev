# MCTS attention pooling (lane attnpool-1), resume notes

Branch `core-mcts-attnpool-1`, cut from `core-mcts-selfplay-3` at fe249dee3. Loop 3's commits 15f1ed8da, 6b29e90d4 and
cd68bd449 are merged in, so the branch merges back cleanly. The decision (user, 2026-11-08) was to replace the plain masked-mean
readout with learned attention pooling, and to keep both readouts selectable.

## Design

After the joint block and `ln_out`, `Config.pool` picks the readout:

* **`"mean"`**: the masked mean of the valid tokens, exactly as before. These nets are written as **T4MW format 1**, which
  is unchanged. Old weights have no `pool` field (run-v1, run-v2, loop nets) and load as `mean` in Python
  (`Config.from_dict`, `export.read_weights`) and in Rust.
* **`"attn"`**: learned attention pooling. These nets are written as **T4MW format 2**.
  * Queries: `pool_queries` learned queries (`pool_q [nq, d]`, init N(0, 0.02), so the readout starts close to a mean), plus
    one conditioned query, `pool_cond([actor seat token, global token])`. The global token carries the ask-kind embedding.
  * Keys and values: `pool_kv(tokens)`, with `cfg.heads` heads, over every valid token. The key mask is the same as the joint
    block's: empty system and objective slots are masked, and so are empty seats (including the actor's own).
  * Output: the nq + 1 query outputs are concatenated and fed to `pool_out` (giving size `d`). `h` stays `[pooled, actor seat]`
    (size `2d`), so `v1`, `p1` and the per-option policy gather are unchanged.
  * Extra parameters at d 48 with nq 3: 18,768 (133,879 against 115,111).
* The format must match the pool. Format 1 with `pool = attn`, or format 2 with `pool = mean`, is refused in both
  languages.
* **Default for new nets: `attn`**, the `Config.pool` default. The coordinator relayed that the user wants to test it on
  self-play targets, so it was not flipped to `mean` (see "Validation"). The CLI flag is `--pool-mode mean|attn`, because
  `--pool` is already the streaming shard pool. The other new flag is `--pool-queries N`.
* No code depends on FG, FA or the number of tree kinds. Widths come from the header and dims.

## Files

* `tools/mcts/ti4mcts/model.py`: `Config.pool`, `Config.pool_queries`, `Config.from_dict`, `POOLS`, `Net.readout`.
* `tools/mcts/ti4mcts/reference.py`: a shared `attention()` and `readout()`.
* `tools/mcts/ti4mcts/export.py`: `FORMAT_ATTN = 2`, `format_of`, and reading of formats 1 and 2.
* `tools/mcts/ti4mcts/stream.py`: one line (`Config.from_dict` in `evaluate_saved`).
* `tools/mcts/ti4mcts/train.py`: the `--pool-mode` flag.
* `tools/mcts/make_tiny_fixture.py`: the `--pool-fixtures` mode and the edge-record cutter.
* `tools/mcts/tests/test_trainer.py`: two tests.
* `crates/ti4-mcts-net/src/lib.rs`: `Pool`, `FORMAT_ATTN`, `AttnPool`, and a shared `attend()`. The block attention is
  refactored onto `attend()`; the gemm kernels are untouched and there is still no `unsafe`.
* `crates/ti4-mcts-net/tests/parity.rs`: two tests.
* New fixtures: `crates/ti4-mcts-net/tests/fixtures/{tiny-attn, tiny-mean-edge, tiny-v2-attn, tiny-v2-mean}`. The `tiny`
  fixture is loop 3's and is not touched here.

Files that other agents may also edit: `stream.py`, `train.py` and `test_trainer.py` (loop 3 edits them).

## Parity (< 1e-4, `cargo test -p ti4-mcts-net --test parity`, baseline and x86-64-v3)

The four new fixtures each make every other record an edge case: a single system token, no objectives, two empty seats
(the actor's included), or all three. `tiny-*` are real v1 records; `tiny-v2-*` are synthetic records at the v2 widths
(FG 23, FA 81).

| fixture | max abs diff |
|---|---:|
| tiny (loop 3, v2, mean, format 1) | 3.1e-7 |
| tiny-attn / tiny-mean-edge | 3.0e-7 / 2.7e-7 |
| tiny-v2-attn / tiny-v2-mean | 5.4e-7 / 3.6e-7 |
| run-v2 d64, run-v2-d48 (old format-1 nets) | 1.5e-5 / 1.7e-5 |
| this lane's trained d48 mean / attn (200 held records) | 6.2e-6 / 8.1e-6 |

On the Python side, PyTorch matches the NumPy reference for both readouts on the edge records, and a config without
`pool` loads as mean.

## Speed (`mcts_net_bench`, d 48, 3 heads, ff 96, 200 held records, 50 reps, box loaded by loop 3)

| build | mean | attn | delta |
|---|---:|---:|---:|
| x86-64-v3 (3 interleaved runs) | 128.6 / 131.4 / 129.6 us | 137.9 / 136.5 / 132.1 us | **+4.3 %** |
| baseline (2 runs) | 281 / 280 us | 307 / 298 us | +8.5 % |

Both are inside the +15 % target.

## Validation (imitation, equal reduced budget)

Script: `/root/deploytmp/attnpool-runs/train.sh OUT POOL`.

* Streaming trainer on the first 80 training shards of `/root/deploytmp/mcts-data/v1`: about 8,000 games, about 0.98 M
  records per epoch.
* 4 epochs, one-cycle lr 1e-3, batch 256, 1 thread each, nice 10, seed 0, so both runs see the same data in the same order.
* d 48, 3 heads, ff 96.
* Held-out set: run-v2's 8 held shards (90,955 records).

| held-out | mean | attn |
|---|---:|---:|
| **value CE** (faction prior 1.309) | **1.019** | 1.028 |
| top-1 | **81.5 %** | 79.8 % |
| policy CE | **0.549** | 0.588 |
| VP MSE | **0.0360** | 0.0367 |
| value CE by epoch | 1.112 / 1.089 / 1.050 / 1.019 | 1.184 / 1.177 / 1.056 / 1.028 |
| wall | 45 min | 48 min |

**Honest reading**: on imitation targets at this budget, attention pooling does **not** help. It is 0.009 worse on value CE
and 1.6 points worse on top-1, and it is worse at every epoch. The gap narrows late (0.07, then 0.09, then 0.006, then
0.009), so with full training it may only tie. The value-CE gap is mostly in the late rounds (rounds 7 to 9: +0.04 to
+0.06). This is one seed on a subsample, so a gap of about 0.01 CE is near the noise.

Greedy-net `mcts_eval` against the rule bots was skipped. The policy is worse, so a greedy win share cannot favour attn, and
2 cores were not enough for 480 seeds.

The coordinator relayed that the user wants to test attention pooling on self-play training (search-target policy, TD
value), so `attn` stays the config default. For a pure imitation net, train with `--pool-mode mean`.

Trained nets are in `/root/deploytmp/attnpool-runs/{mean,attn}/` (`weights.t4w`, `model.pt`, `log.jsonl`, `fixtures/`).

## Checks

| check | result |
|---|---|
| `cargo test -p ti4-mcts-net --test parity` (debug, and release with x86-64-v3, `TI4_MCTS_FIXTURES` = the 4 real fixtures) | 5 passed |
| `python -m unittest discover -s tools/mcts/tests` | 21 passed, 1 skipped |
| `cargo clippy -p ti4-mcts-net --all-targets` | 0 warnings |
| `cargo check -p ti4-mcts -p ti4-mcts-lab --all-targets` | ok |
| `clippy_core.sh` | ok, 41 warnings (baseline 41) |
| `lint_core.sh` | 578 files, 0 hits |
| `check_layers.py mcts` | 0 violations |
| `check_production_graph.sh` | 0 violations, 0 failed controls (strict) |

No heavy gates were run.
