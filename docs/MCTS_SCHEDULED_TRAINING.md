# Scheduled training on the live v5d data (branch core-mcts-scheduled-training-1, 2026-11-19)

User decision (2026-11-19):
* a **warm-start** retrain from W5f every 6 hours;
* a **scratch** training every day at 12:00 Berlin.

Both run on the v5d generation data, which keeps growing. Nothing is deployed, adopted or pushed. Every evaluation is a screen.

**Update 2026-11-20 (branch `core-mcts-sched-fresh-seed-bench-1`, user rule "bench on unknown seeds against a fixed set of opponents, and the bench results enter the training data"):** the benches below no longer use the fixed seeds 1,000,000+. Every run benches on its own fresh seed block, records every bench game, and later runs train on it. Design, cost, disk and the roll-out steps: `docs/MCTS_FRESH_SEED_BENCH.md`. Where this file still says 1,000,000+ / 480 / 960 fixed seeds, the old behaviour is meant.

Branch: `core-mcts-diversity-1`, with these merged in:
* `core-mcts-turnhorizon-record-1`: the `TI4_SD_EXCLUDE` hook (`ti4mcts/thexclude.py`, called from `data.Shard._load`);
* `core-mcts-next-checkpoint-1` and `core-mcts-scratch-learning-curve-1`: sdselect, group shards, the nextcp tools and the scratch
  recipe.

All three merged cleanly. Code: `tools/mcts/schedtrain/sched.py`, a single file. Output: `/root/deploytmp/scheduled-training/`.

## Schedule

* **Trigger.** cron, one line tagged `# ti4-scheduled-training`, at `0 * * * *` UTC, runs `sched.py tick`. The tick reads the Berlin
  clock (zoneinfo `Europe/Berlin`, so daylight saving time is handled) and launches:
  * `warm-start` at 00, 06, 12 and 18 Berlin;
  * `scratch` at 12 Berlin.
* **No overlap.** Each lane has a pid file `pids/<lane>.json` with the runner PID, checked by `/proc/PID/cmdline`. If the lane is still
  running at its next trigger, the trigger is skipped. The skip is logged in `sched.log` and as a `"status": "skipped"` line in
  `runs.jsonl`. A trigger is also skipped when the disk has less than 32 GB free.
* **Survives the session.** The runner is started with `setsid` (its own session) from cron.
* **Commands:**
  ```
  cd /root/TI4-Bot-Dev/.claude/worktrees/scheduled-training-1/tools/mcts
  /root/mcts-venv/bin/python schedtrain/sched.py status
  /root/mcts-venv/bin/python schedtrain/sched.py stop
  /root/mcts-venv/bin/python schedtrain/sched.py enable
  /root/mcts-venv/bin/python schedtrain/sched.py launch warm-start|scratch [NAME] [--smoke] [--no-th-exclude] [--sources v5d-only] [--samples N]
  ```
  * `stop` removes the cron line and writes `DISABLED`, which the tick also honours. It then sends SIGTERM to the recorded child step
    (trainer, held eval or bench binary) and to the runner. It kills these exact PIDs only, each one after checking its cmdline. The
    runner then writes a `failed` line ("Stopped: SIGTERM").
  * `enable` undoes `stop`.
  * `launch` starts one run by hand.
  * Tested: the stop test killed the 2 PIDs, and the run was recorded as stopped.

## Cores and the generator

| job | threads | nice |
|---|---|---|
| warm-start training | 3 | 10 |
| warm-start eval: held eval / prior bench, after training | 2 | 10 |
| scratch training | 1 | 10 |
| scratch eval | 1 | 10 |

* Training uses at most 4 cores in total.
* **`WORKERS_CAP` lowered from 15 to 12.** The generator (`gen_v5d.py`) restarted itself with 12 workers at 09:54 UTC. Worst case:
  12 generator + 3 + 1 = 16 busy cores on the 16-core box. The load after the change was 13-16.5.

## Data per run (snapshot at start, reproducible)

Files in `<run>/`:
* `snapshot.json`: the counts below;
* `games.json`: the exact train and held `(seed, id, shard dir)` lists;
* `data/v5dsnap-train/g*/group.json`: group shards of 20 games, read in place;
* `seatmap.npz`: the teacher class per seed and seat, rebuilt over all table files;
* `th_recorded_games.txt`: the turn-horizon exclusion list at that moment;
* `select.spec.json` and `train.cmd`: the training command.

**v5d snapshot.** It includes the lines of `v5d/results.jsonl` that are complete at the start. A half-written last line is ignored.
* Left out:
  * games with an error;
  * duplicate result ids: the first line counts, and the replayed game's second shard dir is ignored. There are **9 now** (`dve-5068020`
    … `dve-5075128`), not 4, and each has two shard dirs;
  * the games already resharded into `v5dall-train` (6,335);
  * any seed in the bench ranges 1,000,000-1,999,999 and 2,000,000-2,000,959. There are 0 now; the check is per run.
  * The new fresh bench blocks (6,000,000+) are not in v5d results at all; they enter through `benchdata/` (next paragraph).

**Bench data in the snapshot.** Finished earlier blocks (`screen-net`, `screen-w5f`, `four-net` stages) and `/root/deploytmp/netbench-v5` are added as group dir `benchsnap-train`, deduped per stage, seed % 20 == 19 left out, the current run's own block never included. Prior-only stages are recorded but not trained on. `--no-bench-data` switches this off.
* **Held out:** seed % 20 == 19 (2,140 games now). These are never trained on.
* **Sources** (`--sources`, default `v5family`): the snapshot plus the frozen v5-family dirs of the earlier recipes (`v5all-train`,
  `v5call-train`, `v5dall-train`, u256gen `U-train`). Their counts come from nextcp `counts.json`; nextcp checked them and found no
  bench-seed leakage.
  * `v5d-only` = `v5dall-train` plus the snapshot.
  * The v3 pool is **not** used. Its `te-train` holds 318 games on the 2,000,000-2,000,959 bench seeds.
* **Turn-horizon seats.** By default, `th_exclude.py` is run per run into the run directory, and `TI4_SD_EXCLUDE` is set for the
  trainer. `--no-th-exclude` switches this off. Every run logs the setting (`snapshot.th`, the report and runs.jsonl).

**Full-data dry check, 11:01 Berlin:**
* 40,647 snapshot train games and 3.75M records (13-kind, with a policy target), 1.53M of them strong;
* 558 recorded turn-horizon games, whose 24,422 records are dropped;
* v5 family total: 72,760 games, 7.35M records, **1.87M strong (25.5 %)**;
* snapshot + seat map + exclusion list + count: about 60 s.

## Recipes

**warm-start** (the nextcp strong-weighted recipe, v5 family without the v3 pool):
* init W5f (`/root/deploytmp/reach/nets/reach-w5f/weights.t4w`), feature version 5, 13-kind layout;
* every v5 record x1, plus strong records 2 more times through symlinked views. Strong share per pass is about 43 % now;
* 4,000,000 samples (15,625 steps of 256), lr 3e-4 cosine, imitation 0.10 search / 0.05 keep (v7), seed 0;
* run name `warm-start-YYYYMMDD-HHMM` (Berlin);
* expected wall time about 1 h of training at 3 threads (nextcp: 76 min at 2 threads), then about 15 min of eval.

**scratch** (the S5d / F architecture):
* d 48, 2+2 blocks, mean pool, 3 heads, ff 96: random init in ck9's config. Strong records only, imitation 0.30 / 0.10, 1 thread.
* **Layout: 13 kinds, not 22.** S5d (`reach/nets/reach-s5d`), F and the scratchcurve arms are all 13-kind nets: their t4w headers have
  no `kinds`, so the default 13 applies. The 22-kind recorded shards are narrowed. This keeps the scratch net comparable with W5f on
  the held sets and the bench. A 22-kind scratch net would need 22-kind held views. That is not done.
* Run name `scratch-YYYYMMDD`.
* **Sample budget.** The rate is the one measured by the previous scratch run. Until a run has measured it, the default is a
  conservative 4.0M samples/h; the scratchcurve 100 % arm measured 4.77M/h at 1 thread. The budget is 20 h of training at that
  rate, rounded down to whole millions and capped at 100M. Stated before the first run:
  * **80M samples, about 20 h** at 4.0M/h, or 16.8 h at the measured 4.77M/h.
  * About 43 samples per strong record, roughly 3x the passes of the scratchcurve arms.
  * `--max-minutes` is 21.5 h as a safety stop, so the run plus its eval (about 20 min at 1 thread) ends before the next 12:00
    trigger.
* **Continue or restart.** Day 1 starts from random init. After that, each day continues the previous day's scratch net (`--init`
  its weights, with a new cosine schedule) on the larger snapshot. Reasons:
  * the scratchcurve showed the curve is limited by data and compute together;
  * a restart would throw away a day of the single core.
  * Guard: when a continued run's ref4 held CE is worse than its parent's, the next day restarts from random init.
  * The choice and its reason are in `init_reason` (report and runs.jsonl).

## Evaluation per run (cheap; screens only)

1. **Held error.** Held policy CE / top-1 and value CE / BSS on the deep reference sets ref4, strong and mixed. This is the same code
   (`strongdata/held_eval.py`, now with a per-run spec path) and the same sets as the earlier lanes. Deltas are against W5f's stored
   row: 1.1046 / 1.0915 / 1.1002 policy CE.
2. **Prior-only bench.** Net seat at sims 1/1 against 3 rule bots v10, 480 **fresh** seeds (the run's own block, see the fresh-seed doc), own split on (the binary default),
   paired against W5f (W5f is replayed on the same seeds every run; no stored reference any more). Recorded.
   * The binary is a frozen copy, `scheduled-training/bin/mcts_tables` (sha1 d2394cf1), the scratchcurve build.
   * W5f's 480 games on that binary are stored in `bench/prior-1m-W5f.jsonl` (65.6 %).
   * Warm start runs it at 2 workers, scratch at 1 worker.
3. **64/16 screen: REMOVED 2026-11-21** (user: prior-only only). Seeds [480,1440) of each block stay reserved and unused (block layout unchanged, counters and old blocks valid). Optional 4-net table (240 games, seeds [1440,..)) now runs ONLY with `--four-net N` (default off; no longer tied to any screen; not enabled). Old runs keep their `s2_*` fields and report line; their `screen-*` stages stay in the training snapshot (`BENCH_TRAIN_STAGES`).
   * It runs only when the held policy CE beats W5f by at least 0.010 on both ref4 and strong.
   * It is labelled SCREEN ONLY in the report: held error has not predicted play before. Nothing is adopted.

## Output

* `<run>/report.md`: one file with records used, games, strong share, steps, wall time, the held table and the bench lines;
* `<run>/train.log`, `eval.log`, `run.out`, `net/{weights.t4w, model.pt, train.json}`;
* `/root/deploytmp/scheduled-training/runs.jsonl`: one line per run, including skipped and failed runs;
* `sched.log`, `cron.log`.

**Disk.**
* Bench shards (`benchdata/`): see the disk section of `docs/MCTS_FRESH_SEED_BENCH.md` (about 2.5 GB/day kept).
* The trainer writes no checkpoints (`--ckpt-minutes 0`). Nets are about 1 MB per run.
* Prune after each run: weights and model.pt are deleted except for the last 3 runs per lane, every run that got a 64/16 screen, and
  the scratch parent. Reports, logs and group JSONs stay (a few MB per run).
* The generator stops by itself below 30 GB free, and a trigger is skipped below 32 GB.

## Smoke tests (10:54-11:01 Berlin, 200 games, 20-40k samples, 3 held shards, 8 bench seeds)

* `smoke-warm-start-20261119-1054` and `smoke-scratch-20261119`: snapshot, count, training, held eval, prior bench, report and
  runs.jsonl line, 1.5 min each.
* `smoke-warm-start-s2path` (`SCHED_SMOKE_S2=1`): the 64/16 screen path, including the W5f reference under the lock.
* The second scratch launch while one was running was skipped and logged.
* `smoke-scratch-stoptest2`: `stop` killed the trainer and the runner by PID. The run was logged as stopped, and no processes were
  left.
* Smoke numbers are not meaningful: truncated held sets against W5f's full-set reference, 8 seeds.

## Rollback of the prior-only change

`git -C <scheduler worktree> revert <merge/commit>` (or `git reset --hard 4158e2219` while no run is starting) restores the 64/16 screen and the 12:00 four-net default; no data migration needed, since the block layout never changed. Do it between runs.

## Warm-start init from the league leader (2026-11-21)

Each warm run now starts from the current league leader instead of always W5f (`resolve_warm_init` in `tools/mcts/schedtrain/sched.py`):

* Source: `/root/deploytmp/diversity/nets/netpool-status.json` (hourly netpool tick), weights `diversity/nets/<name>/weights.t4w` (W5f: its reach path).
* Candidates: seat games >= 1000, not kicked; highest win probability. Retired nets still in the status file (W5f, older warm nets) are eligible if they qualify and are the argmax.
* Hysteresis: the previous warm run's init (`init_net` in runs.jsonl) is kept unless the leader beats it by more than 1 combined SE (hypot of both SEs). First time (no previous) = plain argmax.
* Fallback to W5f (reason logged and in report.md): status missing/unreadable, older than 3 h, no qualifying net, or the candidate fails the compatibility check (`init_compat.py`: loads the weights with the trainer's `load_net` on the v5 target schema; also tried for the plain leader if the kept previous one fails).
* runs.jsonl / report.md record init net, league win prob, SE, seat games, previous init, whether hysteresis kept it. The comparison REFERENCE (held CE deltas, prior-only pairing) stays W5f; no held delta vs the init net is printed.
* Training mix and imitation shares unchanged; the scratch lane stays random-init.
* Lineage risk: the leader on 2026-11-21, scratch-20261120 (28.4 % league), is a random-init lineage and its lead is still being verified by another analysis. Warm starts from it drift away from the W5f lineage; if the lead does not hold, later runs follow the new argmax (subject to hysteresis).

## Scratch lane: random init, 160M samples, one run at a time (superseded: two, see the last section); warm lane 2 threads (2026-11-22)

User decisions 2026-11-22 (branch `core-mcts-sched-scratch-random-init-1`):

* **Scratch is a true from-scratch net.** Every scratch run starts from random init (ck9 config, `scratch:` init), 160M samples (`SCRATCH_SAMPLES`; `--samples` overrides per run). At the measured ~3.9M samples/h on 1 thread (scratch-20261119/20/21: 4.44, 4.01, 3.92M/h) that is about 41 h of training. The trainer's safety stop is `--max-minutes` = budget / measured rate x 1.1 (`SCRATCH_SAFETY_FACTOR`), about 45 h; snapshot (~7 min) and eval (~25 min) come on top. The rate is taken from the last finished scratch run (default 3.9M/h before any run). The old continue-the-previous-net behaviour stays available only by hand: `launch scratch --scratch-init continue`.
* **Launch rule (one choice, kept simple).** The tick considers a lane only in its slot hours (first 30 min of the hour; scratch: 12:00 Berlin only). A lane launches iff no run of that lane is alive (pid file + `/proc/<pid>/cmdline`, `launch_blocker`). So with ~41 h runs: the first 12:00 slot after the previous scratch run finished launches, and the 12:00 slots in between are skipped with `SKIP scratch (timer 12:00): <run> still running (pid N); at most one scratch run at a time` in `sched.log` and a `"status": "skipped"` line in `runs.jsonl`. Why not "any hour after the previous run finished": it would flood the log with hourly skips for 41 h, make start times drift, and the user asked for the existing daily 12:00 slot; the price is up to ~6 h of one idle core every second day. A scratch run never blocks the warm lane (separate pid file).
* **Dry run.** `sched.py tick --check [--at "YYYY-MM-DD HH:MM"]` prints, for a Berlin time, what each lane would do given the CURRENT alive state (no launch, no writes). On 2026-11-22 18:00: warm-start LAUNCH; scratch is not a slot hour (scratch-20261122, pid alive, would be SKIPPED anyway).
* **Lineage / league.** Run names stay `scratch-YYYYMMDD` (start date), which is what the netpool manifest matches (finished = run.out `ok in`), so no netpool change. runs.jsonl and report.md record `init_kind` (`random`), `parent` (null) and `lineage` (the random-init root run's name; a continued run inherits its parent's lineage), so the random-init nets form a lineage separate from the continued scratch-20261119..22 chain.
* **Warm lane:** training threads 3 -> 2 (`LANES["warm-start"]["threads"]`, a parameter only; init from the league leader with hysteresis is untouched). Training time per run goes from about 50-57 min (15,625 steps; 3,362 s on the last run at box load ~15) to about 75 min (nextcp measured 76 min at 2 threads); expected wall time about 90-100 min including snapshot and eval, well inside the 6 h cadence.

## Two scratch runs at the same time (2026-11-22, branch `core-mcts-sched-two-scratch-runs-1`)

User decision 2026-11-22: up to two scratch runs may be alive together. The daily 12:00 Berlin slot stays.

* **Rule.** `SCRATCH_MAX_CONCURRENT = 2` in `sched.py`. `launch_blocker("scratch")` skips only when 2 scratch runs are alive, logged as `SKIP scratch (timer 12:00): 2 of 2 scratch runs alive (<run> pid N, <run> pid M); at most 2 scratch runs at a time` (and a `"status": "skipped"` line in `runs.jsonl`). Other lanes (warm-start) stay at one run. The 32 GB free-disk check (`DISK_MIN_GB + 2`) runs on every launch, so each additional scratch run is checked separately.
* **Why two runs cannot collide.**
  * Run name `scratch-YYYYMMDD` is the start date (one tick per slot, so one automatic launch per day); a same-day manual launch gets a `-b` suffix. Output dir, snapshot, `views/`, `net/`, logs and `run.out` are all under `<ROOT>/<run name>/`.
  * Pid file: scratch runs now use `pids/<run name>.json` (before: one shared `pids/scratch.json`, which the second run would have overwritten, hiding the first from `stop` and from the alive check). `lane_runs()` scans all pid files and counts a run as alive only if its runner pid's cmdline is still `sched.py run scratch <name>`. A pre-existing `pids/scratch.json` (run started by the old code) is found the same way, by content. Stale pid files are removed at the next launch. `stop` already iterated over every pid file.
  * Bench seed block: `alloc_block` takes `benchdata/counter.lock` (flock) around the counter read/increment, so two runs always get different blocks. A block of a run that is still alive has status `running` and is never added to another run's training snapshot (only `finished` blocks are).
  * `runs.jsonl` is appended under flock; `sched.log` lines are single appends. Prune keeps the last 3 finished runs per lane by finish order.
  * Netpool manifest: it matches each run by its own `<run name>/run.out` containing `ok in`, so a finished run is picked up independently of the other one still being alive.
* **Rate / safety stop.** `scratch_budget` reads only `status: ok` lines of `runs.jsonl`, which a run writes when it ends, so a run still alive never contributes. It now uses the slower of the last two finished runs (a run that trained next to another scratch run is slower, and too high a rate would cut training short by the safety stop; too low only means a later stop).
* **Lineage.** Random-init runs are their own lineage root (`parent` null, `lineage` = the run's own name), so concurrent runs never share or overwrite lineage fields. Only manual `--scratch-init continue` looks at the last finished run, which is unchanged.
* **`tick --check`** now prints every lane as `alive N of LIMIT allowed: <all alive runs with pids>`, then the decision (`LAUNCH scratch-YYYYMMDD` or `SKIP: 2 of 2 scratch runs alive (...)`); it still writes nothing.
* **Box load.** 16 cores. Planned: scratch 1 training thread each (2 total, nice 10), warm 2 threads (nice 10, 6-hourly, ~90 min), generator 14 workers = up to 18 busy threads on 16 cores, plus eval stages (1 worker per scratch run; the warm eval 2 workers) when they run. Load average was already 17.4 with one scratch + one warm + the generator + a Python job before this change. Everything training-side is nice 10, so the generator and the interactive work keep priority, and the cost is slower scratch/warm steps (the scratch rate may drop below 3.9M/h; 160M samples then needs more than 41 h and the 1.1 safety stop, about 45 h, is the cap). Rule of thumb: if the generator should stay at full speed, lower its workers by 2 while two scratch runs are alive.
* **Calendar.** At about 41-47 h per run, a run started at 12:00 day D is finished around 05:00-11:00 on D+2, i.e. before the D+2 slot or only just: normally 1-2 runs alive and a launch every day. A SKIP (and a one-day gap) only happens if a run takes more than 48 h, which the safety stop makes unlikely (but not impossible: snapshot + eval come on top of the ~45 h cap).

## Two alternating warm lineages (2026-11-25)

Consecutive warm starts alternate on the lineage tag (`lineage` in runs.jsonl and report.md) of the last completed warm run (untagged older runs count as `warm-leader`):
`warm-leader` = the league-leader init rule above (hysteresis memory only from leader runs); `warm-second` = its own chain: first init is the best `scratch-*` net by league
win prob (same floors: >= 1000 seat games, not kicked, status < 3 h), afterwards the previous warm-second run's output; if that run failed / has no weights / is incompatible, back to the
best scratch net (W5f as last resort). League entry, the "latest 4 warm" pool rule and the W5f comparison are unchanged. A failed run does not flip the parity. Dry run:
`python3 tools/mcts/schedtrain/sched.py warm-init`; test: `python3 tools/mcts/tests/test_sched_warm_lineages.py`.
