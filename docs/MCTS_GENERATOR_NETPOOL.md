# Four-net pool tables for the data generator (branch core-mcts-generator-netpool-1, off core-mcts-generator-warm-nets-1)

User decision 2026-11-21: switch generation to four-net tables only. Every seat is a net drawn at random, with replacement, from a pool of the latest 4 warm
starts, the latest 2 scratch nets and the top 3; run at 256/64 like W5f on the u256 tables. The top 3 are refreshed daily at 11:00 Berlin from the win
probability on the generated tables. Nothing here touches the live generator, `v5d/tables.jsonl` or `results.jsonl`; the swap-in is manual.

## Tools

* `tools/mcts/diversity/netpool_manifest.py` resolves the pool into `/root/deploytmp/diversity/nets/netpool.json` and makes stable weight copies
  `/root/deploytmp/diversity/nets/<name>/weights.t4w` (507 KB each; never a scheduled-training path). Warm group = latest 4 `warm-start-YYYYMMDD-HHMM` runs whose
  `run.out` ends with `ok in N min` (a run still evaluating or benching is skipped: today 20261121-0600), scratch group = latest 2 finished `scratch-YYYYMMDD`,
  top group = kept from the existing manifest, default (no manifest) = the three best of the 4-net bench: warm-start-20261120-1200, warm-start-20261120-1800, W5f
  (`/root/deploytmp/reach/nets/reach-w5f/weights.t4w`, already stable). Nets that leave every group stay in the manifest with `groups: []` (retired, not drawn).
* `tools/mcts/diversity/make_netpool.py OUT.jsonl N FIRST_SEED|--after TABLES.jsonl [--manifest M] [--id-prefix dvn] [--uniform]` writes the tables.
* `tools/mcts/diversity/update_netpool.py [--tick]` the daily top-3 refresh (below).
* `tools/mcts/diversity/netpool_tick.py [--dry-run]` the hourly league tick: newest net enters, monitoring, kick rule, small-batch top-up (section "Hourly tick").

## Table design

* All four seats are `mcts:net=<path>,sims=256/64,m=8,gumbel=1,full=0.25,lead=product,waste=both,wpen=0.02,wmove=1,hgate=1,reach=1`, the live W5f seat of the u256 stream;
  as in that recipe, EVEN seeds use the adaptive schedule (`,kb=menu+activate+jolnar_hero@256/64,kb=<11 minor kinds>@16/4`), odd seeds plain 256/64
  (`sched` field). `--uniform` = all kinds at 256/64 on every seed (not measured; costlier). No rule, greedy, goal or turn-horizon seats, no alt-share.
* Draw: one list of SLOTS = one slot per (net, group) membership (so a net in two groups, e.g. warm-1200 = warm + top, is drawn twice as often), each seat uniform over
  the slots, independent, with replacement (20 of 24 test games had a repeated net). The draw of table SEED depends only on the seed and the slots. Place 0, factions by
  seed as in the other tables; all seats are iid from the same pool, so no net/seat correlation. Current default slots (8, scratch-20261120 is not finished, see below):
  warm-1200 x2, warm-1800 x2, warm-0600, warm-0000(1121), scratch-20261119, W5f, i.e. 25 / 25 / 12.5 / 12.5 / 12.5 / 12.5 % of the seats (4,000-table check: 25.0 / 24.9 /
  12.2 / 12.8 / 12.4 / 12.8 %).
* Default for "the top 3" = bench ranking (my assumption, user did not name them). Row fields: the usual table fields plus `source=netpool-4net`, `type=allnet`,
  `sub=netpool`, `types` (net per place), `netpool_groups`, `recorded=[true x4]`, `th_seat=null`. Ids `dvn-<seed>`; seeds continue at 5,156,000 (`--after` takes the highest seed of a
  table file + 1). The binary copies the row into the result line, so `source`/`types`/`z` are in `results.jsonl`.

## Test (24 tables, seeds 5156000-5156023, real binary `diversity/bin-speed/mcts_tables`, 2 workers, nice 10, temp dir `/root/deploytmp/diversity/netpool-test/`)

Command (as the live generator, env TI4_MCTS_CARD_SET=te MCTS_RECORD_FEATURES=5 MCTS_RECORD_KINDS=22 TI4_REACH_CACHE=1):
`nice -n 10 mcts_tables --tables tables.jsonl --out results.jsonl --workers 2 --bot-version 10 --no-support-trade --game-timeout 1200 --max-decisions 15000 --starts-log starts.log --record shards --answer-log answers.jsonl`.

* 24/24 finished, 0 errors, one winner each (z sums to 1), result seats/types equal the table; all 4 seats recorded (every game has records of all 4 actors, 4,817 records, 6.3 MB shards).
* Nets as specified: 25 / 25 / 14 / 13 / 10 / 9 seats of 96; repeated nets in 20 of 24 games.
* Cost: 538 s wall for 24 games = 44.8 worker-wall-s per game (the box was at load 20 on 16 cores, niced, so this is inflated); CPU 895 s = 37.3 CPU-s per game. Adaptive (even) games 37.8 s
  wall, base (odd) 50.8 s. Projected on 12 workers: about 1,160 games/h (CPU) to 975 games/h (wall), say 1,000-1,150 games/h, against 2,000-2,300 for the mixed tables. Seat-games recorded per hour
  are about the same: the live mix records 2.09 seats per table (about 4,500 seat-games/h), pool tables record 4 (about 4,000-4,600 seat-games/h), and all of them are strong 256/64 net seats.
* Classification (scheduled-training-1 `seatmap.describe` / `classify.label`, real shard metas): W5f and the warm nets are class 1 strong (3,655 strong + 550 w5low for the 16/4 kinds of
  adaptive seats); `scratch-20261119` is class 2 old (old256/old16) because its stable path `/diversity/nets/scratch-...` matches no STRONG_NETS entry.

## Daily top-3 update (11:00 Berlin)

`update_netpool.py` reads the result lines (default `v5d/results.jsonl`, `--results` repeatable) with `source == netpool-4net`, finished, no error, dedup by id. Win probability of a net = mean over its
seat-games of `z[place]` (1 for the winner, ties split; parity = 25 %), a net in two seats of a game counts once per seat; SE = sd / sqrt(n) over seat-games. Window: ALL pool games (default;
`--last-games N` = sliding window by seed). Choice: at about 1,000 games = 4,000 seat-games per hour the daily decision has tens of thousands of seat-games, and old games keep their
information; the caveat is that a net's opponents are the pool mix at the time it played. A net is rankable with >= 300 seat-games (`--min-games`); with fewer than 3 rankable nets the top group
is unchanged (default top kept; the first days). Otherwise the best 3 rankable nets (retired nets rank from their past games) become `top`. It prints the ranking table, writes
`netpool-history/ranking-YYYYMMDD-HHMM.json` next to the manifest and rewrites the manifest atomically (tmp + rename), then runs `netpool_manifest.py` (newest finished warms/scratch, copies, keeps the top).
Tested on the 24 test games with a temp manifest and `--min-games 8`: top changed, W5f retired, manifest/history written, `--tick` outside 11:00 exits silently.

Cron (the scheduler's cron runs hourly at :00 UTC and checks the Berlin hour itself; same pattern, DST safe, once per day because a dated history file blocks a second run):

    0 * * * * /usr/bin/python3 /root/TI4-Bot-Dev/.claude/worktrees/netpool-1/tools/mcts/diversity/update_netpool.py --tick >> /root/deploytmp/diversity/nets/netpool-update.log 2>&1

(use the path of wherever the branch is merged). A refreshed manifest only affects tables generated afterwards.

## Refill in batches

    D=/root/deploytmp/diversity; W=<worktree>
    python3 $W/tools/mcts/diversity/netpool_manifest.py                      # newest finished warm/scratch, top kept
    python3 $W/tools/mcts/diversity/make_netpool.py $D/netpool.new.jsonl 12000 --after $D/v5d/tables.jsonl
    # first time only: drop the ~3,000 old-style unplayed tables: replace_tail.py TABLES RESULTS NEW OLD_NEW --out ...  (then restart the generator as for any refill)

The queue is fixed at the refill, so the latency of a top change is the length of the queue. At about 1,100 games/h: 4,000 tables = 3.6 h, 12,000 = 11 h. Recommendation: 12,000 tables per refill, refilled right
after the 11:00 job (about 11:15) and again about 23:00, so each day's top takes effect within about 11-12 h; 4,000 per refill if refills are cheap (each one restarts the generator, resume by id).

## What scheduled training needs

* `tools/mcts/strongdata/seatmap.py` and `classify.py` (branch scheduled-training-1; not in this branch): `STRONG_NETS` already has `/diversity/nets/warm-start-`, `/reach/nets/reach-w5f/`; ADD `"/diversity/nets/scratch-"`
  to both, else scratch pool nets are class 2 old and are not counted as strong. Nothing else: the seat map is built from `v5d/tables.jsonl` by seed, records are per actor, the held split `seed % 20 == 19`
  is by seed (pool seeds are ordinary seeds), th_exclude only looks at `th_seat` (null).
* A scratch net is a ck9-layout net of the same weights size (netbench doc), so `hgate=1,reach=1` is right.

## Issues

* `scratch-20261120` is at step 300,438 of 343,750 (about 2.8 h left at 4 steps/s, i.e. about 10:00 Berlin, not 07:00); not finished, so the scratch group has one net now. Re-run `netpool_manifest.py` after it finishes
  (its `run.out` then ends with `ok in`); until then the scratch group is one slot (scratch-20261119).
* 20261121-0600 warm start is still in its bench stage, excluded; it enters at the next manifest run.
* Disk: 29 GB free on /, the generator wrapper stops below 30; recording is on for all 4 seats (about 0.26 MB per game).

## Hourly tick (branch core-mcts-netpool-league-tick-1)

User decision 2026-11-21: the newest net enters the league at once, performance is monitored every hour, a net with catastrophic performance is kicked.
`tools/mcts/diversity/netpool_tick.py` does this (not installed by me; `--dry-run` prints every action and writes nothing). Cron (hourly at :07, after the :00 jobs; no `nice`, the relaunch sets nice 10 itself):

    7 * * * * cd /root/TI4-Bot-Dev/.claude/worktrees/netpool-1 && /usr/bin/python3 tools/mcts/diversity/netpool_tick.py >> /root/deploytmp/diversity/nets/netpool-tick.log 2>&1 # ti4-netpool-hourly-tick

Order: ENTER, MONITOR, KICK, TOP-UP, at most one generator restart per tick. A run takes about 2 s without a restart (one scan of results.jsonl), about 2-3 min with one. A flock keeps ticks from overlapping.

1. **ENTER.** Runs `netpool_manifest.py --dry-run --print-json`; if the pool slots differ from the live manifest (a newly finished warm/scratch net, a rotation), runs the real `netpool_manifest.py` (stable weight copy, top group and
   kicked list kept, atomic write). "Finished" = `run.out` ends with `ok in N min` OR `runs.jsonl` has `status ok` for the run (and the weights exist), so a net enters within an hour of finishing. The daily 11:00
   `update_netpool.py --tick` stays separate and unchanged in behaviour (its manifest refresh now also honours the kicked list; the tick sees its top change as a pool change at :07 and replaces the tail).
2. **MONITOR.** Pool games = `source netpool-4net`, finished, no error, dedup by id. Per net: seat-games, win probability +- SE (all games and last 24 h), mean VP, errors/timeouts and rate over the tables containing the net, number of queued
   unplayed tables and seats containing it; the newest net is marked `>>`. Appended to `nets/netpool-monitor.log`, written to `nets/netpool-status.json`. result lines have no time stamp, so the 24 h window uses byte offsets of the tick's own marks
   (`nets/netpool-tick-state.json`): the 24 h columns are n/a on the first tick and cover the history since the first tick (flagged PARTIAL) until 24 h of marks exist.
3. **KICK.** Only nets with groups, only with >= 300 seat-games: win probability < 15 % AND 95 % upper bound (p + 1.96 SE) < 20 % (fair = 25 %), OR >= 10 error/timeout tables and an error rate over the tables with the net >= 5x the rate of the pool tables
   WITHOUT it (baseline floor: one error per pool game count; the plain "pool average" cannot reach 5x for a net that sits in a large share of tables, since the pool average includes its own errors, so the rest of the pool is the control). A kicked net:
   `groups []`, `retired`, `kicked true`, and `manifest["kicked"][name] = {date, reason, numbers, queued_unplayed_tables}`; weights stay on disk; `netpool_manifest.py` and `update_netpool.py` never put it back (a kick leaves a gap, no older net is
   back-filled). Loud `!!! ALERT !!!` in the log and appended to `nets/netpool-ALERT.txt`. Never kicks below 3 distinct pool nets (alert only). W5f is retired (not selected into the top 3), not kicked, and not re-added by anything here.
   Queued tables of a kicked net remain in `tables.jsonl` until the top-up of the same tick replaces the whole unplayed tail (the alert states how many contained it).
4. **TOP-UP.** unplayed = table ids without a result line (as the binary's resume). Distance = total variation between the seat shares of the unplayed tail and the current slots.
   * distance >= 0.05 (new net entered, kick, top change: the tail is mostly old-pool): REPLACE = drop every unplayed table, append `--replace-batch` fresh tables (2,000, never below 1,500, so a replace never leaves fewer than 1,500 unplayed);
   * else unplayed < 3,000 (about 2.5 h of work at 1,100-1,300 games/h with 14 workers): APPEND 2,000 tables, the unplayed tail stays;
   * else nothing: no restart.
   Tables come from `make_netpool.py --after tables.jsonl` (new seeds only, nothing played is ever reused), the dropped ones are only descriptors (nothing is lost but a possibly half-played in-flight game; about 12 are killed at a restart).
   Restart procedure (live tables only; any other `--tables` skips process steps): make the batch first, then kill ONLY the python `gen_v5d.py` pid (found by `ps`), `pkill -TERM -f '^<bin> --tables <tables>'`, wait until none is left (600 s, else abort with an alert and tables
   untouched), run `replace_tail.py` on the FINAL results.jsonl (so games finished while stopping count as played), verify (ids unique, played count unchanged), hard-link backup `v5d/tables.bak-tick-<time>` (old inode kept under that name, the previous tick's backup is deleted),
   atomic rename of the new file, relaunch with the old wrapper's cwd and `GEN_BIN`/`GEN_BOT_VERSION` as `nohup nice -n 10 python3 tools/mcts/diversity/gen_v5d.py >> v5d/resume<NN+1>.log`, check after 90 s that wrapper and binary run. If the wrapper is not running
   see the next paragraph. Refuses to rewrite when free disk minus the tables size would approach the generator's 30 GB floor.

**Generator down (fix 2026-11-21).** The wrapper exits with "done" when it runs out of tables; `gen_v5d.py` is then simply not in `ps`. At the start of every live tick a missing wrapper raises a loud `GENERATOR IS DOWN` alert
(log, `netpool-ALERT.txt`, `netpool-status.json` -> `generator.down_at_tick`, with the last time a wrapper was seen) and, after any append/replace, the tick STARTS it (same relaunch as above: cwd `/root/wt/core-mcts-hung-games-1`, `GEN_BIN=.../bin-speed/mcts_tables`,
`GEN_BOT_VERSION=10`, `nohup nice -n 10`, next `resumeNN.log`) when unplayed > 0, and verifies after 90 s that wrapper and binary run (alert if not). It does not start when `v5d/DISK_LOW` exists, when an mcts_tables binary runs without a wrapper, or when nothing is unplayed
(alert in each case). Margins were raised after the 20:0x outage: 3,000 / 2,000 instead of 1,500 / 1,000.

Options (all defaults as above): `--min-unplayed --batch --replace-batch --tv --kick-min-games --kick-winprob --kick-upper --kick-err-factor --kick-min-errors --min-pool-nets --no-enter --no-kick --no-topup --no-monitor-write --launch-wait --gen-cwd`. Env `NETPOOL_TICK_V` / `NETPOOL_TICK_WRAPPER` are test hooks (a simulated generator in a temp dir).

Tests (2026-11-21, nothing live touched): `--dry-run` against the live files (8,065 pool games, 3,936 unplayed, tail TV 0.010: no action, no restart; with `--min-unplayed 5000` it lists the full stop/replace/relaunch plan with the real wrapper pid, binary pid, cwd, resume30.log);
temp-dir simulation (3,000 real result lines + their tables + an old-pool tail drawn without the newest net, scaled thresholds): ENTER of the newest net with manifest rewrite, REPLACE (3,000 played kept, 300 unplayed dropped, 120 new, backup has the old 3,300 lines), APPEND, nothing-to-do on the third run,
win-probability kick and error-rate kick (14 injected timeouts) with the kicked entry, ALERT file and no re-entry through `netpool_manifest.py`. The kill/relaunch steps were exercised on a FAKE generator (temp dir, fake wrapper + fake binary argv, live generator untouched): down wrapper + unplayed 0 -> alert, append, start, verified; running wrapper + old-pool tail -> stop, replace (1,500 floor), relaunch as resume3.log.
