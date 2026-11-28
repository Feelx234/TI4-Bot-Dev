# Fresh-seed bench for the scheduled training (branch core-mcts-sched-fresh-seed-bench-1, 2026-11-20)

User rule (2026-11-20): "We bench on unknown seeds against a fixed set of opponents. And the bench results enter the training data. As we did here" (the 4-net bench in `/root/deploytmp/netbench-v5`, seeds 5,300,000+). Code: `tools/mcts/schedtrain/sched.py` (plus `strongdata/seatmap.py`, `classify.py`). Nothing is pushed or deployed.

## Design

**Seed blocks.** Every run (warm-start or scratch) allocates one block of 2,000 seeds at its start from a locked persistent counter (`benchdata/counter.json`): block k = 6,000,000 + 2,000 k. 6,000,000+ cannot collide with v5d (ends about 5.2M), the net bench (5,300,000-5,302,015) or the league seeds. The block is never reused, even by a failed run. Inside the block the stages use disjoint seeds, because the seat map and the held rule are keyed by seed: prior-only [0, 480), 64/16 screen [480, 1440), four-net table [1440, 1440+n). The block name, seed layout and tag go into `runs.jsonl` (`bench_block`, `bench_seeds`, `eval.bench_block/bench_base`) and the report.

**Per run or per day: per run.** The W5f reference needs the same seeds as the candidate. A per-day block would put several different nets on the same seed in the recorded data, but the seat map, the seed dedup and the held rule are all keyed by seed (one game per seed). A block per run keeps one game per (stage, seed), so W5f is replayed on each run's own seeds (the reference is a game of W5f against the three rule bots; it does not depend on the candidate, only on the seeds).

**Fixed opponents.**
* Prior-only (sims 1/1) and the 64/16 screen: W5f and the candidate, each in one seat against the same three rule bots v10 (fixed set, unchanged flags, binary `scheduled-training/bin/mcts_tables`).
* Optional four-net table (64/16 stage only, default 240 games at the 12:00 Berlin warm-start run, `--four-net N` to force or `--four-net 0` to switch off): one game per seed with all four nets, one seat each, permutation i % 24 (every net in every seat equally often), as the netbench. The fixed named set is: `W5f`, `candidate` (this run's net), `previous-warm-start` (the last finished warm-start run's net) and `latest-scratch` (the last finished scratch net). The report gives win % and VP per name. It is skipped (reason in the report) when a member does not exist.

**Recording.** Every bench stage is played with `--record` (v5 generator format: `MCTS_RECORD_FEATURES=5`, `MCTS_RECORD_KINDS=22`, `TI4_REACH_CACHE=1`) into `/root/deploytmp/scheduled-training/benchdata/sched-bench-block-<base>-<run>/<stage>/` with `tables.jsonl`, `results.jsonl`, `shards/`, `starts.log`, `stage.json` and `block.json` (status running, then finished/incomplete). Stages: `prior-w5f`, `prior-net`, `screen-w5f`, `screen-net`, `four-net`. Every table row and result line carries `source=sched-bench-<run>-<stage>` (e.g. `sched-bench-warm-start-20261121-0000-screen-net`).

**Training use.** The snapshot adds one group dir `benchsnap-train` to the sources (like the v5d snapshot dir; weight x1 like generator games, in the strong-weighted warm-start recipe too; the scratch lane keeps strong records only, so it gets none of them as 64/16 records are not strong):
* finished blocks only: a run's own block is never in its own snapshot (it does not exist as finished at snapshot time, and is skipped by name); a block that is still running (the 22 h scratch run) is not used by anyone until it finishes;
* only `screen-w5f`, `screen-net`, `four-net` stages. The prior-only stages (sims 1/1) are recorded but not trained on: their policy target is the net's own prior (self-distillation), not search. Switch: `BENCH_TRAIN_STAGES` in sched.py;
* games deduped per stage by seed, error and unfinished games left out, held-out rule unchanged: seed % 20 == 19 are never trained on (also in bench blocks, also for netbench-v5);
* `/root/deploytmp/netbench-v5` (2,016 games) is added as one more stage;
* the old fixed bench seeds 1,000,000-2,000,959 stay excluded from the v5d snapshot exactly as before; turn-horizon exclusion is unchanged;
* `--no-bench-data` switches all bench data off for a run.
Teacher classes: the seat map reads every stage's `tables.jsonl` (and netbench-v5's). `STRONG_NETS` (seatmap.py and classify.py) now also contains `/scheduled-training/warm-start-`, `/netbench-v5/nets/w5f` and `/netbench-v5/nets/warm-start-`, so scheduled warm-start nets and W5f count as W5-class (64/16 bench records are class `w5mid`; "strong" needs 256/64 so no bench record is strong). A scheduled scratch net is a different architecture and stays class "old" (`old64`). Known limit: W5f and the candidate share seeds in the paired stages, and the seat map keeps one description per seed (first table file wins), so the W5f game's class label can be taken from the candidate's table. It only affects the class counts, not what is trained on (warm-start takes all classes x1).

**Share of the training mix.** Not 960+480 games per run but, when the 64/16 screen runs (it has run every time so far): 2 x 960 screen games per run (+240 four-net at 12:00), about 9,800 games/day with 4 warm-start + 1 scratch run, against v5d generator data of roughly 40,000 train games on 2026-11-20 and about 73,000 v5 family games (a few thousand per day). Per game bench data are cheaper in records: only the net seat is a recorded seat (the rule seats record nothing). After 10 days that is about 98,000 bench games, so bench data are a large and growing share (comparable to the generator data within a week). Weight is left at x1 as asked, but this is large: watch the share in `counts.json` (`benchsnap` vs `v5dsnap`) and decide on a cap or `--no-bench-data` early. The data are on rule-bot opponents at 64/16 only (a single mix of the net against rule bots), not the diverse generator mix.

## New run flow

1. allocate block (counter), 2. snapshot (v5d + frozen v5 family + finished bench blocks + netbench-v5), count, train, 3. held eval, 4. prior-only on fresh seeds: W5f then net, same seeds, recorded, paired, 5. only when the held CE beats W5f (unchanged trigger): 64/16 screen W5f then net on fresh seeds, recorded, paired, then the optional four-net table, 6. block marked finished, answer logs deleted, prior-only shards older than 2 days pruned. Failed runs mark their block `incomplete` (not used).

## Cost (added per run)

Per-game CPU seconds from the stored W5f bench: prior-only 0.65 s, 64/16 3.5 s.
* W5f replay, prior-only 480 games: about 5 CPU-min, about 3 min wall at 2 workers.
* W5f replay, 64/16 960 games: about 56 CPU-min, about 28 min wall at 2 workers (1 h at 1 worker for scratch).
* Four-net table, 240 games with four searching seats: about 56 CPU-min, about 28 min wall at 2 workers, once a day.
* So a warm-start run goes from about 75-85 min to about 110 min (12:00 run about 140 min), well inside the 6 h period; the scratch run adds about 1 h to a 19 h run. CPU load stays at the existing 2 eval threads. Recording adds a little I/O.

## Disk

Netbench measured 0.26 MB per recorded game (414k records / 2,016 games = 532 MB); the smoke games were shorter (0.15 MB).
* Per run (all stages): prior-only 960 games = 250 MB, screen 1,920 games = 500 MB, four-net 240 = 60 MB. Per day (5 runs, 12:00 four-net once): prior 1.25 GB, screen 2.5 GB, four-net 0.06 GB.
* Retention implemented: answer logs are deleted when the block finishes (about 10 KB/game); prior-only shards (never trained on) are deleted 2 days after the block finished, so they cost at most about 2.5 GB at any time; results, tables, 64/16 and four-net shards stay (about 2.55 GB/day kept, so 36 GB free is about 14 days of bench data on top of the generator's own growth).
* Guard: a stage is played unrecorded (logged) when less than 33 GB is free (launches are already skipped below 32 GB). With 35 GB free now this will switch recording off within about a day unless space is freed. Options for the coordinator: move old blocks (or the old v5 family data) elsewhere, delete the frozen datasets that are no longer used, or drop `--four-net`/the W5f s2 shards from recording.

## Coordinator steps

Roll out (between runs, never while a run is starting; check `sched.py status` shows both lanes idle and it is not within a few minutes of 00/06/12/18 Berlin or 12:00 for scratch; the scratch lane runs about 19 h, so it is usually running: the fast-forward only changes files, and a running `sched.py run` has already loaded the old code, but its later stage code is already in memory, so it keeps the old behaviour until it ends):
```
cd /root/TI4-Bot-Dev/.claude/worktrees/scheduled-training-1
git status --short                       # must be clean
git rev-parse HEAD > /root/deploytmp/scheduled-training/pre-fresh-seed-bench.sha     # rollback point
git merge --ff-only core-mcts-sched-fresh-seed-bench-1
cd tools/mcts && /root/mcts-venv/bin/python -m py_compile schedtrain/sched.py
```
No cron change (the cron line runs this worktree's sched.py). The first run with the new code creates `benchdata/`. Old runs and the old `bench/` folder are left alone and no longer used (can be deleted later). Check the first run's `report.md` (fresh-seed block line, prior-only on fresh seeds) and `runs.jsonl` (`bench_block`).

Roll back: `cd /root/TI4-Bot-Dev/.claude/worktrees/scheduled-training-1 && git reset --hard $(cat /root/deploytmp/scheduled-training/pre-fresh-seed-bench.sha)` (nothing else is modified in this worktree by the roll-out). `benchdata/` can stay; it is only read by the new code. Disable the bench data only: pass `--no-bench-data` (launch, or in the cron line) to keep the new benches but not train on them.

## Smoke evidence (smoke root `/root/deploytmp/sched-smoke-fresh-seed-bench`, `SCHED_ROOT`)
* `smoke-fresh-1` (warm-start, 8 seeds per stage, `--four-net 4`, `SCHED_SMOKE_S2=1`): report with fresh-block line, prior-only, 64/16 and four-net lines; block `sched-bench-block-6000000-smoke-fresh-1` with the five stages, shards, `tables.jsonl`, `source=sched-bench-smoke-fresh-1-screen-net` etc.
* `smoke-fresh-2` (scratch, started after): snapshot has `bench_data` 1 block, 20 games (screen-net 8, screen-w5f 8, four-net 4) in the `benchsnap-train` dir; counts show its records (652 w5mid / 979 old64 in the smoke, whose net paths are outside `/scheduled-training/`).
* Class check on real paths: `warm-start-20261120-1800` net, `netbench-v5/nets/w5f.t4w`, netbench warm-start nets and `reach-w5f` give class W5 (nc 1); `scratch-20261119` gives old (nc 2).

**Update 2026-11-21:** the 64/16 screen is removed from new runs (prior-only only); seeds [480,1440) of each block are reserved/unused; the four-net table runs only with `--four-net N` (default 0). Earlier blocks' screen stages remain recorded and trained on.
