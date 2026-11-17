# MCTS speed integration (2026-11-17, branch `core-mcts-speed-int-1` off `core-mcts-diversity-1` `8df658160`)

Three exact speed lanes merged into one line and checked together. Nothing pushed, nothing deployed, the live generator binary
(`/root/deploytmp/diversity/bin/mcts_tables`) untouched. Work files: `/root/deploytmp/speedint/` (`build.sh`, `run.sh`, `ab.sh`,
`cmp.py`, `stats.py`, `tests*.sh`, logs, `runs/`, `pgo/merged.profdata`); the target dir is deleted.

## Answer first

* **Identical games.** 20 tables (W5f `sims=64/16` against 3 rule bots v9, S2 flags, 5 per seat) give the same result lines, answer
  logs and all 400 shard files on the branch point, on the merged head (plain build) and on the merged PGO build.
* **Combined saving, plain x86-64-v3 release build, same 20 tables:** instructions 664.4 -> 498.7 G per 20 games (**-24.9 %**),
  cycles **-22.8 %**, CPU per game **4.59 -> 3.53 s (-23.1 %)**, simulations per second of search time **1,243 -> 1,588 (+27.7 %)**
  (3 rounds, the two binaries side by side on two cores, rounds -22.4 / -24.3 / -22.5 % CPU).
* **PGO generator:** the new PGO binary (`/root/deploytmp/diversity/bin-int/mcts_tables`, profile refreshed on the merged search) against the
  live PGO binary on the same 20 tables (own split off, see section 3): **3.49 -> 2.72 s per game (-22.1 %)**, instructions -22.6 %,
  cycles -21.7 %, simulations per second 1,556 -> 1,981 (+27.4 %). With the own split on (the line's default) the new PGO binary takes
  2.81 s per game against 3.40 s for the plain merged build.

## 1. Merge

`core-mcts-speed-int-1` = `core-mcts-diversity-1` (`8df658160`, own_split default ON) + three `--no-ff` merges, in this order:

| branch | head | what | doc |
|---|---|---|---|
| `core-mcts-core-speed-1` | `084e73795` | core/engine: shared containers, `Env` memo, play facts only when read | `docs/MCTS_CORE_SPEED.md` |
| `core-mcts-rulebot-speed-1` | `7f9dbe44a` + `d90de9d81` | rule bot: per-decision memos (`movable_for`, `activation_value`, agenda table), `SeenView` model, `keep` early return, tech prep facts once | `docs/MCTS_RULEBOT_SPEED.md` |
| `core-mcts-speed-fma-1` | `903667596` | net: F16C rounding loop, system-block cache, run-time AVX2 dispatch, `TI4_NET_FMA` flag; `ti4-mcts-net` lint table with `unsafe_code = "deny"` | `docs/MCTS_SPEED_FMA.md` |

All three branch off `8df658160` and touch disjoint files: no conflict, no hand edit. Added: `tools/mcts/diversity/build_pgov3_int.sh`
(the PGO recipe of `build_pgov3.sh` for this tree; output `/root/deploytmp/diversity/bin-int/`) and this file.

## 2. Identity

Tables: `/root/deploytmp/rulebotspeed/t20.jsonl` (`b960-w5f-0..19`, seeds 1,000,000..19, the net seat on each place 5 times). Run
(`speedint/run.sh`): 1 worker pinned to one core, nice 10, `TI4_MCTS_CARD_SET=te TI4_REACH_CACHE=1 MCTS_RECORD_FEATURES=5`,
`--bot-version 9 --no-support-trade --game-timeout 1200 --max-decisions 15000 --rule-leadership-multi --record --answer-log`.
`cmp.py`: every result-line field except timing (`cpu_s`, `seconds`, `speed`, and `evals_rep` which only exists with
`TI4_MCTS_SPEED=1`), answer-log lines byte for byte, shard files by sha256.

| A | B | result |
|---|---|---|
| branch point, plain (`8df658160`, x86-64-v3 release, built from `git archive`) | merged head, plain | 20 lines, 20 answer logs (102,205 B), 400 shards: IDENTICAL |
| same, with `TI4_MCTS_SPEED=1`, 3 rounds each | | IDENTICAL every round (and base round 1 = round 2) |
| merged head, plain | merged PGO (`bin-int/mcts_tables`) | IDENTICAL |
| live PGO binary (`diversity/bin/mcts_tables`, takenfix, no own split), tables with xp `own_split: false` | merged PGO, same tables | IDENTICAL (ignoring the new `own_split` field), 3 rounds |
| same live PGO binary | merged plain build, same tables | IDENTICAL |

The `/root/deploytmp/corespeed/bin/mcts_tables.base` binary was not used: it carries the core lane's profiling patch (kind markers). The live
PGO binary predates `8df658160` (own split default ON), so on the plain tables it plays other games; with the split switched off per
table it plays exactly the merged line's games, which makes it a fair speed reference.

Tests (targeted; no heavy gate), merged head, default (baseline) build:

* `ti4-engine-core --lib` 506 passed; `ti4-engine --lib -- live::plays live::env render::` 30 passed.
* `ti4-engine-search --lib` 15 passed, 2 failed: the known stale `QUICK_FINGERPRINT` (`fd54dc6c956758bc`) in
  `the_quick_game_through_the_api_is_the_product_quick_game` and `a_copy_at_every_question_of_the_quick_game_resumes_identically`.
  The merged head gives `b24497b0e7e3caf8`, the fingerprint both sides of the core lane gave: one more identity check.
* `ti4-mcts-net` (lib 2 + parity 6 passed, incl. `the_avx2_kernels_are_bit_identical_to_the_static_ones`), and the exhaustive
  `f16_round_slice_is_f16_round_everywhere` in release: passed.
* `ti4-mcts --lib` 36 passed (1 ignored); `ti4-rule-bot --lib` `agenda_vote` 20, `backward::` 70, `rift::` 6 passed;
  `ti4-rule-bot-typed` passed; `cargo check -p ti4-wasm --target wasm32-unknown-unknown` compiles.

## 3. Combined saving

Plain builds (both `cargo build --release -p ti4-mcts --bin mcts_tables`, `RUSTFLAGS=-C target-cpu=x86-64-v3`, no PGO), 20 tables,
own split on, `TI4_MCTS_SPEED=1`, base and merged side by side on cores 8/9 (swapped per round), box at load 4-11:

| | branch point | merged | change |
|---|---:|---:|---:|
| instructions per 20 games (counters off / on) | 664.4 / 693.8 G | 498.7 / 528.2 G | -24.9 / -23.9 % |
| cycles, mean of 3 rounds | 317.3 G | 245.0 G | -22.8 % |
| CPU s per game, rounds | 4.64 / 4.52 / 4.62 | 3.60 / 3.42 / 3.58 | -23.1 % |
| search wall per simulation | 810 / 764 / 844 us | 653 / 587 / 654 us | -21 % |
| simulations per second of search time | 1,243 | 1,588 | +27.7 % |

98,408 simulations on both sides. The lanes alone measured -2.5 % (core), -9.1 % (rule bot) and -7.3 % (net) instructions; together
-24.9 % in this build (the core lane measured on a frame-pointer build, which hides part of its saving).

PGO generator binaries, same 20 tables with xp `own_split: false` (so the live binary plays the same games; 90,672 simulations), side by
side, 3 rounds:

| | live PGO (`diversity/bin/mcts_tables`) | merged PGO (`diversity/bin-int/mcts_tables`) | change |
|---|---:|---:|---:|
| instructions per 20 games | 566.4 G | 438.6 G | -22.6 % |
| cycles, mean | 240.9 G | 188.5 G | -21.7 % |
| **seconds (CPU) per game**, rounds | 3.55 / 3.42 / 3.50 | 2.78 / 2.79 / 2.59 | **-22.1 %** |
| simulations per second of search time | 1,556 | 1,981 | +27.4 % |

PGO profile: the 6 training tables of `diversity/pgo/train.jsonl` (ck9 64/16, 2 workers) played by the instrumented merged build
(42 s), `merged.profdata` kept in `/root/deploytmp/speedint/pgo/`.

## 4. Switching

**Generator.** `bin-int/mcts_tables` and `bin-int/replay_extract` are ready. Switch the way the cutover scripts do
(`/root/deploytmp/diversity/cutover_takenfix.sh`): stop the generation loop, keep the old binary (`cp bin/mcts_tables
bin/mcts_tables.pre_speedint`), copy `bin-int/*` into `bin/` (copy to `.new` and `mv`), restart the loop. Two things change besides speed:

* the binary carries `8df658160`: **own split ON by default** for every MCTS seat, which the live (takenfix) binary did not have. Tables
  that must replay the old behaviour need `split=off` in the seat spec or xp `"own_split": false`; result lines gain `own_split`.
* numerics: none. The x86-64-v3 build fuses multiply-adds by default (as before); the recorded `pi` is bit-identical to the old
  generator on the same games. `TI4_NET_FMA=0` would switch to the server's separate numerics (+10 % forward pass);
  `TI4_NET_SYS_CACHE=0` turns the system-block cache off (exact either way).

To rebuild: `tools/mcts/diversity/build_pgov3_int.sh` from this tree (target `/root/deploytmp/speedint-target`, delete afterwards).

**Alpha server** (not deployed). Built the usual way (`deploy.sh`, plain `cargo build --release`, baseline x86-64): AVX2 kernels are picked
at run time when the CPU has AVX2 + FMA, with the **separate** (non-fused) numerics by default, so the server stays bit-identical to
today's server and to the offline wasm. Keep it that way: do not set `TI4_NET_FMA=1` and do not build with `--features ti4-mcts-net/fma`
unless matching the generator's numbers matters more than matching the wasm (play quality is the same either way, docs/MCTS_SPEED_FMA.md
section 2). `TI4_NET_SIMD=0` disables the run-time dispatch. The server also inherits the core and rule-bot savings (exact).
