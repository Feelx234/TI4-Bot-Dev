# int-31: speed integration + rule bot v10 as the research default (2026-11-17, branch `core-mcts-int-31`)

User decisions (Felix 2026-11-17): (3) merge the speed work into the diversity line; (5) rule bot v10 is the default of the
harness, the generators and the benches; (7) `Config.pool` default `attn` -> `mean`. Stage 1 of a release (stage 2, the alpha
deploy, is separate). Nothing pushed, nothing deployed; the live generator (`bin-int`) untouched. Work files `/root/deploytmp/int31/`
(`run.sh`, `cmp.py`, `tests.sh`, table files, `runs/`, `pgo/`); the target dir `/root/deploytmp/int31-target` is deleted.

## Answer first

* **Merged without a conflict or hand edit**; versions 1-9 play exactly as before (v9 byte-identical to the speed-int build on 20
  tables, and to the rule-bot-v10 lane's v9 games on 12), and v10 on the merged (faster) build gives the v10 lane's games (12 of 12).
* **Defaults:** the research binaries (`ti4-mcts`, `ti4-mcts-lab`) play rule bot **v10 when no `--bot-version` is given**; the
  forward-looking scripts (generator, v5d loop, S2 re-baseline, PGO build) use 10. The shipped version (`tuning::BOT_VERSION` = 6,
  `MAX_BOT_VERSION` = 6: alpha server, browser/offline) is unchanged. `Config.pool` defaults to `mean`.
* **Generator binary** `/root/deploytmp/diversity/bin-int2/` (`mcts_tables`, `replay_extract`; PGO + x86-64-v3, profile refreshed
  on the merged search at v10): identical games to the plain merged build; **3.10 s per game vs 3.12 s for `bin-int`** at v9 (same
  speed), 3.20 s per game at v10.

## 1. Merge

`core-mcts-int-31` = `core-mcts-diversity-1` (`8df658160`) + :

| step | what |
|---|---|
| commit | the live edit of `gen_v5d.py` from the diversity-1 worktree (BIN -> `bin-int`, disk guard 45 -> 30 GB), taken over unchanged |
| `--no-ff` merge | `core-mcts-speed-int-1` (`eb6e53b0a` = core-speed-1 + rulebot-speed-1 + speed-fma-1; `docs/MCTS_SPEED_INT.md`) |
| `--no-ff` merge | `core-mcts-rb-v10-1` (`e0747a11a`: v10 = v9 + items 1, 2, 5; rb-tokens-1 + study-objectives-1 pieces; `docs/MCTS_RB_V10.md`) |
| commit | v10 research default, `Config.pool` mean, scripts, this file |

All three branches start at `8df658160`; git merged them without a conflict. The only file both lines touch is
`crates/ti4-rule-bot/src/lib.rs` (speed: per-decision memos of `movable_for`, `activation_value`, the agenda table; v10: the
reserve/close-first/Marvel paths). The memos are scoped to one decision and read only the view, the seat, the system and the
tuning, so the v10 knobs (part of the tuning, fixed within a decision) cannot make them stale. The v10 identity below (rule-bot lane
build without the memos vs the merged build with them) checks this.

## 2. Identity and checks

Runs: S2 flags (`TI4_MCTS_CARD_SET=te TI4_REACH_CACHE=1`, `--no-support-trade --rule-leadership-multi --game-timeout 1200
--max-decisions 15000`), W5f 64/16 net seat (`lead=product,hgate=1,reach=1`, own split on) vs 3 rule bots, nice 10. `cmp.py`: result
lines field by field except timing, answer-log lines byte for byte, shard files by sha256 (the shard dir's `-w<worker>` suffix is
ignored: with 2 workers the worker that plays a table varies between runs).

| A | B | tables | result |
|---|---|---|---|
| `bin-int` (speed-int PGO) `--bot-version 9` | merged plain build `--bot-version 9` | 20 (`rulebotspeed/t20.jsonl`, record features 5 + answer log) | 20 results, 20 answer logs (102,205 B, = the speed-int doc), 400 shards: **IDENTICAL** |
| merged plain `--bot-version 9` | `bin-int2` (merged PGO) `--bot-version 9`, 2 rounds | same 20 | **IDENTICAL** both rounds |
| merged plain `--bot-version 10` | `bin-int2` `--bot-version 10` | same 20 | 20 results, 20 answer logs (126,519 B), 400 shards: **IDENTICAL** |
| rule-bot v10 lane, `ref-48-2000` (v9, its own build, no speed work) | merged plain `--bot-version 9` (no record) | the first 12 of `rbv10/ref-48-2000` | 12 results, 12 answer logs: **IDENTICAL** (v9 replay identity) |
| rule-bot v10 lane, `v10a-960` (`--bot-version 9 --bot-set` items 1,2,5) | merged plain `--bot-version 10` | the first 12 of `v10a-960` | **IDENTICAL** except `rule_bot_version` (9 vs 10) |
| merged plain, 1 table, **no `--bot-version`** | merged plain `--bot-version 10` | `b960-w5f-0` | IDENTICAL; log "rule bot version 10" |

(With `--record` the result lines' `hgate` counters and `records` differ from a run without it: the recorded positions add net calls.
The 12-game comparisons are therefore made without recording, like the lane's own runs.)

v10 sanity: 40 tables (`t40.jsonl`, seeds 1,000,100..139, the net seat on place i % 4), plus the 12 + 20 above: **0 errors, 0
unfinished**; every result line carries `rule_bot_version` (10 resp. 9).

Seconds (CPU) per game, 20 tables, 1 worker each, side by side, box loaded (u256 generation + other lanes):

| | `bin-int` (v9) | `bin-int2` (v9) | `bin-int2` (v10) | merged plain (v9 / v10) |
|---|---:|---:|---:|---:|
| round 1 | 3.15 | 3.14 | 3.20 | 3.72 / 3.71 |
| round 2 | 3.10 | 3.06 | | |

`bin-int2` = `bin-int` in speed (the merge adds no cost at v9); v10 costs about +2 % per game here (the v10 lane measured 6.0 vs
6.4 s, i.e. no slowdown, on 960 games: noise either way at 20 games).

Tests (targeted, no heavy gate; `tests.sh`, default build): see section 5.

## 3. What changed in the defaults

**Rule bot version.**
* `ti4_mcts::seats::DEFAULT_BOT_VERSION = 10`. `bot_version_from_args` (ti4-mcts) and `ti4_mcts_lab::bot_version_from_args` set it
  when the arguments have no `--bot-version` and nothing set a version before (`random_audit` keeps its 7). So `mcts_tables`,
  `mcts_selfplay`, `mcts_greedy_data`, the oracles, `playlog`, `forkeval`, `mcts_eval`, `mcts_dataset`, `mcts_shards`, `mcts_census`,
  ... play v10 without the flag. Before, "no flag" meant the thread's shipped tuning (version 6). `--bot-version 6` gives that back.
  `tools/mcts/selfplay_loop.py --bot-version 0` ("the shipped one") now means v10 for the same reason (it passes no flag).
* Library callers that never parse arguments (unit tests, `ti4-engine-search/tests/lab.rs`) are unchanged: version 0 = the thread's
  tuning.
* Not touched: `ti4_rule_bot::tuning::BOT_VERSION` / `MAX_BOT_VERSION` (6), `for_version(1..=9)`, the server, `ti4-wasm`
  (`host_setup` still refuses > 6). The alpha's and the offline bot's behaviour does not change.
* Scripts now at v10: `diversity/gen_v5d.py` (`GEN_BOT_VERSION`, default 10; `GEN_BIN`, default `bin-int2`), `diversity/loop_v5d.py`
  (`LOOP_BOT_VERSION` 10, `LOOP_BIN` `bin-int2`; bench files `-Sv10` so a v10 bench never reuses a v9 `-S` file),
  `diversity/rebaseline_S2.py` (`REB_BOT_VERSION` 10, `REB_BIN` `bin-int2`, files `b960-<name>-S2v10`; the v9 `-S2` files stay),
  `diversity/build_pgov3_int.sh` (`RB` 10, output `bin-int2`; the speed-int build = `OUT=.../bin-int F=/root/deploytmp/speedint/pgo
  T=/root/deploytmp/speedint-target RB=9`).
* Left at their explicit versions (historical recipes whose outputs must stay reproducible): `gen_v5c.py`, `loop_v5k.py`,
  `rebaseline_S/H/L.py`, `build_pgov3.sh`, `rbv10/`, `rbtokens/`, the v7 lanes (distill, te_redo, greedy, features_v3, reach
  `bench_net.sh`, waste, speed_c). `tools/mcts/ownseat/paired.py` is not on this line (only on `core-mcts-ownseat-1`); if it is merged
  later, pass `--bot-version 10` there too. `reserve_trace` keeps its own default 9 (a diagnosis tool, `--bot-version` given).

**`Config.pool`** (`tools/mcts/ti4mcts/model.py`): `attn` -> `mean`. Checked every `Config(` and every `--pool-mode`/training entry in
`tools/mcts`: no recipe relied on the old default. `selfplay_train` / `train_reach` / `time_*` / `greedy_joint` take the config from
the init net's header (`Config.from_dict`, which already defaulted a missing `pool` to mean); `greedy_train` and the tests pass `pool`
explicitly; the train.py recipes in the repo pass `--pool-mode mean` (`features_v3/pipeline_phase1.sh`, `distill/stage5.sh`). The
attention runs of lane selfplay-3 (`/root/deploytmp/attnpool-runs/train.sh`, outside the repo) pass `--pool-mode "$pool"`
explicitly. Only a fresh `python -m ti4mcts.train` without `--pool-mode` changes (it now trains a mean net, format 1): an attention
experiment must say `--pool-mode attn`. `tests/test_trainer.py` asserts the new default; the mean/attn parity test covers both.

`Config.d` (64, heads 4, ff 128) vs the shipped nets (d 48, 3 heads, ff 96): **left as it is.** No recipe depends on the default
width: the d48 recipes pass `--d 48 --heads 3 --ff 96` (phase 1) or `--d` with its own default 48 (`greedy_train`), and every warm
start reads the init net's header. Aligning it would only change a bare `ti4mcts.train` run; do it together with heads/ff if wanted.
`schema.FEATURE_VERSION = 3` is stale (the Rust side writes 5; the loaders slice/zero-fill by `TI4_FEATURE_VERSION`): left, noted.

## 4. Switching the generator to bin-int2 + v10

The running stream (`gen_v5d.py`, pid of 2026-11-17, `bin-int`, `--bot-version 9`) keeps running: the script is already loaded and
its restarts reuse the in-memory `BIN`/flags. The committed script starts `bin-int2` at v10 on its **next launch**. To switch:

1. stop the generator loop (the python process, then its `mcts_tables` child), as the cutover scripts do;
2. relaunch `python3 tools/mcts/diversity/gen_v5d.py` from the diversity-1 worktree (now at this commit). New result lines carry
   `"rule_bot_version": 10`; the v5d stream then mixes v9 and v10 games: split by that field (or start a new stream dir) when the
   data should be one version. To keep the old stream instead: `GEN_BIN=/root/deploytmp/diversity/bin-int/mcts_tables
   GEN_BOT_VERSION=9`.
3. `bin-int2` is identical to the plain merged build at both versions and as fast as `bin-int`; nothing else changes (own split on,
   FMA numerics as `bin-int`).

## 5. Tests

Merged head, default build, nice 10, `-j4` (`/root/deploytmp/int31/tests.sh`):

* `ti4-rule-bot --lib` 223 passed (1 ignored), incl. the 10 `v10_*` tests; `ti4-rule-bot-typed` passed.
* `ti4-mcts --lib` 36 passed (1 ignored); `ti4-mcts-lab --lib` 4 passed.
* `ti4-mcts-net`: lib 2 + parity 6 passed (incl. `the_avx2_kernels_are_bit_identical_to_the_static_ones`); the exhaustive
  `f16_round_slice_is_f16_round_everywhere` in release passed.
* `ti4-engine-core --lib` 506 passed; `ti4-engine --lib -- live::plays live::env render::` 30 passed;
  `cargo check -p ti4-wasm --target wasm32-unknown-unknown` compiles.
* `ti4-engine-search --lib` 15 passed, **2 failed, known and stale on the base too**: `the_quick_game_through_the_api_is_the_product_quick_game`
  and `a_copy_at_every_question_of_the_quick_game_resumes_identically` (`QUICK_FINGERPRINT` `fd54dc6c956758bc`; the merged head gives
  `b24497b0e7e3caf8`, the same value as the speed-int head: left as they are).
* Python (`/root/mcts-venv`, `tools/mcts`): `tests.test_trainer`, `test_v3`, `test_v4`, `test_newkinds` 25 passed (1 skipped),
  `test_loop` 6 passed.

## 6. To re-baseline (v10 is now the reference opponent)

* the b960 references of the net benches against rule bots (`b960-*-S2`, `-S`, `-L`, the takenfix references): run
  `rebaseline_S2.py` (now v10, files `-S2v10`) for w5f/ck9/ck13 and whichever nets are compared next;
* the v5d loop's benches (`loop_v5d.py` writes `-Sv10` files; its earlier `-S` curve is v9) and every open lane's paired reference
  (diversity, own-seat, Leadership, hazutil, MCTS goal bots): reference and arm must share the bot version;
* the recorded net benches (W5f and later) quoted in docs;
* rule-bot data generators (`mcts_dataset`, `mcts_greedy_data`): without a flag they now record v10 answers;
* the expected effect (docs/MCTS_RB_V10.md): net seat win about -0.7 points, margin -0.16 vs v9 (not significant), games -0.1 rounds.
