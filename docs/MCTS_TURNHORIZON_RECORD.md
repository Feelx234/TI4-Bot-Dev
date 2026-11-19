# Recording the turn-horizon seats of the v5d stream, marked for exclusion (core-mcts-turnhorizon-record-1, 2026-11-19)

User decision (Felix, 2026-11-19): "Record fully. But mark so it can be excluded later."

Base: `docs/MCTS_TURNHORIZON_GENERATION.md` (branch core-mcts-turnhorizon-generation-1). There, 15 % of the make_v5e tables carry a
turn-horizon opponent seat (`fakeopp=1`, W5f 128/32) that the generator did not record.

## 1. What changed

* **No new binary.** The record switch is the seat key `fakeopp_record=1`, which the live binary `bin-th/mcts_tables` already reads
  (`crates/ti4-mcts/src/fakeopp.rs`, `seats::fakeopp_recordable`). It is per seat, in the table line.
* **Unplayed tables:** `tools/mcts/diversity/th_record_switch.py TABLES OUT --done RESULTS` rewrites every turn-horizon table whose id
  is not in RESULTS. It changes only the record flag:
  * the seat string gets `,fakeopp_record=1` (what `make_v5e.py --th-record 1` writes);
  * `th_record` and `recorded[th_seat]` become true;
  * a new marker `th_recorded: true` is added.

  Ids, seeds and every other field stay the same (asserted per line). Every other line is written byte-identical.
* **New lists:** `make_v5e.py` writes `th_recorded` on every line (true only with a turn-horizon seat and `--th-record 1`).
* **Result lines** echo the table fields, so a recorded game carries:
  * `th_seat`, `th_replaced`, `th_record: true`, `th_recorded: true`;
  * the binary's `recorded_seats`, which includes `th_seat`.

  Games played before the switch (about 1,650 `dve-` games) have no `th_recorded` field, and their `recorded_seats` lacks the seat.

## 2. What the turn-horizon seat's records contain

These are normal recorder rows (`selfplay::Recorder`, as for any plain search seat), with `meta.actor` = the turn-horizon seat.

* **Policy target `pi`:**
  * At action-phase roots: the visit distribution (`gumbel=0`) of the fake-opponent turn-horizon search. Its lines are played against
    a RANDOM fake-opponent model, and its leaves are the horizon value of the net at the end of the seat's next turn, not a rollout of
    the real game.
  * At every other root: the normal search's policy.
  * Fast searches (32 sims) are value-only rows, as usual.
* **Value targets:**
  * `zo` and `vp` are the real game outcome.
  * `z` is TD(lambda = 0.95) over the seat's own search root values. At action-phase roots, those root values come from the fake tree.
    So `z` of these rows is partly bootstrapped from fake-opponent search values, not only from the real outcome.
* **Contamination risk:** "best reply to random opponents up to my next turn" policy targets, plus a slightly fake-biased `z`. The
  other seats of the same game are unaffected: their own searches are normal. The turn-horizon seat is only their opponent.

## 3. Excluding them later (any stage)

The shards already carry a per-record seat tag: `meta.actor`, the absolute seat that wrote the record. With the game seed (`meta.seed`),
the pair (seed, actor) identifies the turn-horizon seat's records exactly. No new shard column is needed.

```bash
# 1. the list (re-run before every training run; idempotent, atomic write)
python3 tools/mcts/diversity/th_exclude.py      # -> /root/deploytmp/diversity/v5d/th_recorded_games.txt  ("SEED SEAT ID" per line)
# 2. any trainer / loader run with the env drops exactly those seats' records (other seats of the same games stay)
TI4_SD_EXCLUDE=/root/deploytmp/diversity/v5d/th_recorded_games.txt /root/mcts-venv/bin/python tools/mcts/reach/train_reach.py ...
```

* `th_exclude.py` lists a game when its `th_seat` is in the binary's `recorded_seats`. It cross-checks against `th_recorded` and counts
  mismatches. Games with an error wrote no shard and are skipped.
  * `--all-th` lists every turn-horizon game. That is harmless: unrecorded seats have no rows.
  * Several files can be given as `TI4_SD_EXCLUDE=a.txt:b.txt`.
* **The hook:** `tools/mcts/ti4mcts/thexclude.py`, called at the end of `data.Shard.__init__` after the arrays are read. Every loader
  goes through `Shard`, so the exclusion holds at every stage:
  * per-game generator shards;
  * resharded train / held shards (`features_v3/reshard.py` concatenates and keeps `meta`);
  * `replay_extract` output (it carries `meta` over unchanged);
  * group shards of the strong-data lane (`sdselect.load_group` builds each source as a `Shard`).
* **Merging with the sdselect `data.py`** (branch core-mcts-next-checkpoint-1, where `Shard.__init__` is split into `_load()`): put
  the two hook lines at the end of `_load()`. They then run before `sdselect.apply` and for every group source.
* The dropped rows take their options along. `opt_off` is rebuilt, and other per-record arrays (`zo`, `tl`) are cut too.
* **Seed-level alternative** (whole games): the ids in the list, or `th_recorded` / `th_seat` in the result lines.
* **Test:** `/root/mcts-venv/bin/python -m unittest tools/mcts/tests/test_thexclude.py` (4 tests):
  * only the listed (seed, seat) records are dropped, with options intact and batches building;
  * no env, or no match, keeps everything;
  * the list builder;
  * the switch changes only the record flag.

* **Strong-data selection (sdselect):** `seatmap.describe` gives the seat (W5f at `sims=128/32`, a level that is not in its `LVL`
  table) budget level 0, so its records fall into class `unknown`. A rule with an explicit `keep` list of classes therefore already
  drops them. A rule with `keep: "all"` keeps them, so use `TI4_SD_EXCLUDE` there.
* **The hook is on this branch only.** The production loop imports `tools/mcts` from worktree diversity-1, so a training run that
  should exclude needs this branch's `ti4mcts/thexclude.py` and the `data.py` hook in the code it runs.

## 4. Verification (20 live tables, out of the stream)

* **Tables:** 20 random unplayed turn-horizon tables of the live `v5d/tables.jsonl`, switched with `th_record_switch.switch`, ids
  `thr-`, under `/root/deploytmp/diversity/th-gen/record-smoke/`.
* **Unrecorded copies:** the same 20 tables played unswitched (`ctl/`, ids `thn-`).
* **Run:** both with `run_like_generator.sh` on `bin-th` (2 workers, nice 10).

| check | result |
|---|---|
| errors | 0 / 20 (both runs) |
| result lines | `th_recorded: true`; `recorded_seats` = predicted `recorded`, with the turn-horizon seat in it (20/20, `record_check.py`) |
| shard `actor` column | only the predicted seats; the turn-horizon seat present in every game |
| turn-horizon records | 892 in total, **44.6 per game** (21-70). All 892 carry a policy target (128-sim and 64-sim root rows; tree kinds across action and other phases) |
| other seats | 34.9 records per seat and game |
| play, recorded vs not | identical: 20/20 games with the same end VP and round |
| cost (cpu_s per game) | 19.7 recorded vs 20.2 not recorded (-0.57 ± 0.25, noise). Recording costs nothing measurable; the seat's search is the same |
| records per game | +44.6 ± 2.2 |
| loaders, without env | raw per-game shards, `reshard_v5.py` output, `replay_extract --features 5 --check` output (382 files equal, no drift), and a `group.json` shard read with the sdselect `data.py` of core-mcts-next-checkpoint-1 (plus the hook): 2,062 rows at every stage, 892 of them turn-horizon rows; batches build |
| loaders, `TI4_SD_EXCLUDE` set | 1,170 rows at every stage, 0 turn-horizon rows |

## 5. Cut-over (run 2026-11-19 07:41 Berlin)

* **Command:** `tools/mcts/turnhorizongen/cutover_record.sh PID...`.
  * It kills the given generator PIDs (wrapper + mcts_tables child, verified with `ps` first) and checks that no generator process is
    left.
  * It backs up `tables.jsonl` to `tables.bak13`, then runs `th_record_switch.py` with `--done results.jsonl` (ids in `th_switched13.txt`)
    and checks the line count.
  * It restarts `gen_v5d.py` from diversity-1 on the same binary `bin-th`, writing to `resume14.log`.
  * Run it detached (`nohup ... &`), not behind a pipe: the shell waits on the restarted generator.
* **Switched:** 1,332 unplayed turn-horizon tables. 1,668 turn-horizon tables were already played (or in results); they stay
  unrecorded and unchanged.
  * Tables that were in flight at the stop were not in results, so they were switched and are replayed from scratch.
* **Check at +11 minutes:**
  * one wrapper and one child on `bin-th`;
  * 213 new games, 0 errors;
  * all 30 turn-horizon games are switched ids, with `th_recorded: true` and the seat in `recorded_seats`;
  * their shards hold the seat's rows (30-42 per game).

  `th_exclude.py` then listed 34 recorded games, with 0 flag mismatches.
* **Rollback:**
  1. Stop the wrapper and child by exact PIDs.
  2. `cp v5d/tables.bak13 v5d/tables.jsonl`.
  3. Restart with the same command.

  Games already played as recorded stay in results and shards; `th_exclude.py` lists them.
