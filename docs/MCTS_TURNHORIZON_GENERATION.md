# Turn-horizon opponents and a second recorded net in the diversity generation (core-mcts-turnhorizon-generation-1, 2026-11-18)

User decisions (Felix, 2026-11-18):

* "I think we should include a turn horizon model in the diversity generation. This will provide faster and equally strong opponents."
* "We should probably adapt the strong weighted v5-only net into the diversity generation."

This branch prepares both as options of a new table maker. **Nothing is switched yet:** the live generator keeps running
`bin-int2` with the v5d tables. The cut-over commands are in section 5.

## 1. What the turn-horizon seat is, and what it is not

The seat is the arm `turn-horizon-plain-budget-128-32` of `docs/MCTS_TURN_HORIZON_FIRMING.md`. Its exact seat string, taken from
`/root/deploytmp/horizonfirm/bench/t-turn-horizon-plain-budget-128-32-0-960.jsonl`, is:

    mcts:net=/root/deploytmp/reach/nets/reach-w5f/weights.t4w,sims=128/32,m=8,gumbel=0,lead=product,hgate=1,reach=1,fakeopp=1,fakeopp_horizon=turn,fakeopp_blend=0

* `fakeopp_blend=0` also sets `fakeopp_value=net`.
* The fake-opponent menu keeps its calibrated defaults (`FakeCfg::default`, `docs/MCTS_FAKE_OPPONENT_SEARCH.md`).
* The other seats of the firming bench were rule bots v10, played with `--rule-leadership-multi`. In generated tables the seat
  carries `"knobs": "leadership_multi=true"` in its xp, so the rule bot that plays its delegated decisions has the same setting.

What the measurements say:

* **Strength vs rule bots (firming, 960 paired seeds):** level with the normal 128/32 seat at equal seconds: +1.8 ± 1.8 win, and
  -1.9 ± 1.7 vs normal 256/64. It plays at a faster pace: wins by round 5 / 6 are +6 / +7 points, and VP is +0.2 to +0.4 from
  round 2 on.
* **4-net leagues (`docs/MCTS_TURN_HORIZON_RACE.md`, branch core-mcts-turn-horizon-race-1):** equal strength. As the lone seat
  among normal seats it wins 26.8 ± 2.2 %; with two such seats, 25.4 %. But it is **not much faster**: games end only 0.04
  (one seat) or 0.16 (two seats) rounds sooner. It uses about 15 % less search time per game.
* So "faster opponents" holds only mildly for game pace. The real gain is a different style at equal strength and slightly
  lower cost.

**Not recorded by default.** At action-phase roots, the seat's policy targets come from lines played against a RANDOM fake-opponent
model, not against the real table. Its records would teach "best reply to random opponents to my next turn". So:

* the generator binary never records a `fakeopp=1` seat (`seats::fakeopp_recordable`);
* the seat key `fakeopp_record=1` (make_v5e `--th-record 1`, default 0) switches recording on. Its records would hold:
  * the turn-horizon search's improved policy at action-phase roots;
  * the normal search's policy at the other roots;
  * the usual TD(lambda) / outcome value targets from the real game.

  They would be fit only for an experiment that keeps them apart (by seed, via the result line's `th_seat`).
* A result line with a fakeopp seat in a recording run carries `recorded_seats` (the seats that wrote records, from the binary).
  Every other line is unchanged.

## 2. Binary

* **Code:** `crates/ti4-mcts/src/fakeopp.rs` (key `fakeopp_record`), `seats.rs` (`fakeopp_recordable` in `build_seat`), and
  `bin/mcts_tables.rs` (`recorded_seats`).
  * Test: `cargo test -p ti4-mcts --lib -- turnhorizon_record_tests halving_tests` (3 pass).
* **Build:** `/root/deploytmp/diversity/bin-th/mcts_tables` and `replay_extract`.
  * This branch, i.e. diversity-1 + the fake-opponent / turn-halving / firming line (a fast-forward), plus the commits above.
  * PGO + x86-64-v3, reusing the int-31 profile `/root/deploytmp/int31/pgo/merged.profdata` (`-C profile-use`, -j3 nice 5);
    the build directory `/root/deploytmp/th-target` was deleted afterwards.
* **Identity vs bin-int2:** 20 tables of the live `v5d/tables.jsonl` (no fakeopp key; all types, dv and dvu ids) were played with
  the generator's flags by both binaries (`tools/mcts/turnhorizongen/ident_pick.py`, `run_like_generator.sh`, `ident_compare.py`).
  * 20/20 result lines are identical on every field but timings (seconds, cpu_s, speed, the greedy and goal secs);
  * 20/20 answer-log lines are identical;
  * 20/20 shard directories are byte-identical.

## 3. make_v5e.py

`tools/mcts/diversity/make_v5e.py OUT N FIRST_SEED [options]`. It is the v5d recipe exactly:

* make_tables.py plan with teachers w5f/ck10/ck11 at 0.5 and ck10k22 at 1;
* the adaptive kind schedule on even seeds;
* the u256 budget of core-mcts-v5d-u256-1 (all net seats 256/64).

Check: with `--th-share 0 --alt-share 0 --id-prefix dvu`, seeds 5,059,000+4000 reproduce the live `v5d/new8.jsonl` with 0
differing rows (new fields aside). On top of that recipe come two independent options:

* `--th-share` (default **0.15 of all tables**): in that share, one non-recorded opponent seat becomes the turn-horizon seat.
  * The seat it replaces is a bare `rule` seat or a greedy net seat (hyb = W5f / s2 / g1ply), picked at random among the table's
    candidates.
  * Goal bots and recorded seats are never replaced.
  * Tables without a candidate (allnet self / nets) are not eligible (about 75 % of tables are).
  * `--th-net` (W5f), `--th-sims` (128/32), `--th-record` (0).
* `--alt-share` (default **0.40 of the eligible tables**) with `--alt-net` and `--alt-tag`:
  * A table is eligible when it has a RECORDED seat on the teacher net ck10-k22 (about 32 % of tables).
  * In the chosen tables, every recorded teacher seat (plain or goal-wrapped) plays
    `/root/deploytmp/nextcp-target/nets/strong-weighted-v5-only/weights.t4w` instead, with the same keys (reach=1 etc.).
  * Note: the teacher is only about 21 % of all recorded seats; the rest are the older nets of the recipe (s3, ck10, ck11, W5f,
    gb, d1, te-s3). `--alt-share 1.0` therefore gives about 32 % of tables and about 21 % of recorded seats.
* New per-table fields:
  * `net_tag` (alt tag or teacher name);
  * `alt_seats`;
  * `th_seat` (index or null);
  * `th_replaced` (the cell it replaced);
  * `th_record`;
  * `recorded` (per seat: whether the generator writes records; mirrors `build_seat`).

  The result lines echo them.
* Ids: `dve-<seed>`.

### Composition of 4,000 default tables (seeds 5,064,000+)

* Turn horizon: 600 tables (15.0 %). The seat replaced 468 rule seats and 132 greedy seats.
* Alt net: 514 tables (12.8 % of all, 40 % of the 1,284 eligible).
  * Recorded seats on strong-weighted-v5-only: 8.9 %;
  * on ck10-k22: 13.5 %.
* Mean recorded seats per table: 1.98.

Table types (as v5d), with the turn-horizon and alt-net shares inside each type:

| type | share | with turn-horizon seat | alt net |
|---|---:|---:|---:|
| allnet greedy | 10.5 % | 2.1 % | 1.9 % |
| allnet nets | 16.4 % | 0 | 3.7 % |
| allnet self | 9.3 % | 0 | 0.8 % |
| rule | 7.4 % | 1.4 % | 0 |
| solo | 27.3 % | 5.4 % | 2.2 % |
| twoplus 1rule | 15.1 % | 3.1 % | 2.9 % |
| twoplus 2rule | 14.1 % | 2.9 % | 1.4 % |

## 4. Smoke test

### Setup

* **Tables:** made with `make_v5e.py` at seeds 7,900,000+ and 7,910,000+, outside the stream (`th-gen/mk/`).
* **Binary and flags:** `bin-th`, run like the generator (`run_like_generator.sh`: `--record`, `--answer-log`,
  `MCTS_RECORD_FEATURES=5`, `MCTS_RECORD_KINDS=22`), plus `TI4_MCTS_SPEED=1` for `cpu_s` (instrumentation only). 3 workers, nice 5,
  box load 16-20.
* **Arms:**
  * 40 random turn-horizon tables (from a `--th-share 1` list);
  * their 40 paired controls (the same seeds from a `--th-share 0` list: the replaced seat plays its v5d seat);
  * 20 alt-net tables.
* **Report:** `smoke_report.py` (run it with `/root/mcts-venv/bin/python`).

### Results

| run | games | errors | unfinished | cpu_s / game | end round | records / game |
|---|---:|---:|---:|---:|---:|---:|
| turn-horizon tables | 40 | 0 | 0 | 17.0 ± 1.6 | 6.60 ± 0.14 | 52 |
| paired controls (v5d seats) | 40 | 0 | 0 | 11.9 ± 1.4 | 6.70 ± 0.15 | 53 |
| alt-net tables (strong-weighted-v5-only) | 20 | 0 | 0 | 27.6 ± 2.6 | 6.65 ± 0.24 | 135 |

* **Not recorded: 40/40 checks pass.** On every turn-horizon table:
  * the result line's `recorded_seats` (from the binary) equals the table's predicted `recorded`;
  * the turn-horizon seat is in neither;
  * the shard's `actor` column holds only predicted seats.
* **Seat and cells in the result lines:** every line shows the exact firming seat string. `th_seat` and `th_replaced` were 35 rule
  cells and 5 greedy cells (g1ply 3, hyb 1, s2 1). The fakeopp counters average 162 fake searches per game.
* **Paired, turn-horizon minus control (40 seeds):**
  * cpu_s: +5.1 ± 0.75 per game (+43 % on those tables). The seat mostly replaces a rule bot, which costs almost nothing.
  * End round: -0.10 ± 0.21. The pace difference is not measurable at this size.
  * Win of the replaced seat: +0.55 ± 0.09. VP: +2.85 ± 0.46. The turn-horizon seat is a much stronger opponent than the rule /
    greedy seat it replaces.
* **Cost at the default 15 % share:** about +0.8 worker-s per table on average, about +3 % of the live v5d mean (25.6 s wall per
  game over the last 2,000 dvu games).
* **Alt net:**
  * The net loads and plays in `bin-th` (13-kind net, warm-started from W5f; the recorder still writes the 22-kind layout).
  * Result lines carry `net_tag: strong-weighted-v5-only` and `alt_seats` (1.5 per table).
  * 0 errors.

## 5. Cut-over (prepared, not run)

* The live generator is `python3 tools/mcts/diversity/gen_v5d.py`, run from worktree `.claude/worktrees/diversity-1`, with
  env `GEN_BIN=/root/deploytmp/diversity/bin-int2/mcts_tables GEN_BOT_VERSION=10`.
* It loads `v5d/tables.jsonl` once per start, resumes by table id, and exits when the list is played.
* **Never append fakeopp tables while bin-int2 plays:** at its next restart (worker change, stall) bin-int2 would refuse the
  `fakeopp` key and stop. Tables with the alt net only (no fakeopp key) would play under bin-int2 too.

```bash
D=/root/deploytmp/diversity; V=$D/v5d
W=/root/TI4-Bot-Dev/.claude/worktrees/agent-a636dbcb9d50702fc   # this branch (or a checkout of core-mcts-turnhorizon-generation-1)
# 0. the new tables (pick the options; seeds 5,064,000+ are fresh: the live list ends at 5,062,999)
#    both options:          python3 $W/tools/mcts/diversity/make_v5e.py $V/new9.jsonl 4000 5064000
#    turn horizon only:     python3 $W/tools/mcts/diversity/make_v5e.py $V/new9.jsonl 4000 5064000 --alt-share 0
#    strong net only:       python3 $W/tools/mcts/diversity/make_v5e.py $V/new9.jsonl 4000 5064000 --th-share 0
#    (the composition is printed on stderr and appended to $V/new9.jsonl.plan.txt)
# 1. stop the running generator wrapper and its mcts_tables child (in-flight games are replayed from scratch on resume)
GP=$(ps -eo pid,args | awk '/[t]ools\/mcts\/diversity\/gen_v5d.py/ {print $1; exit}'); CH=$(ps -o pid= --ppid $GP)
echo "wrapper $GP child $CH"; kill $GP $CH
for i in $(seq 1 30); do kill -0 $CH 2>/dev/null || break; sleep 2; done
# 2. append (keeps the unplayed v5d tables in front; backup first)
cp $V/tables.jsonl $V/tables.bak9 && cat $V/new9.jsonl >> $V/tables.jsonl
# 3. restart on the new binary (identical play on old tables: section 2)
cd /root/TI4-Bot-Dev/.claude/worktrees/diversity-1 && GEN_BIN=$D/bin-th/mcts_tables GEN_BOT_VERSION=10 \
  nohup python3 tools/mcts/diversity/gen_v5d.py >> $V/resume10.log 2>&1 &
echo $! > $V/gen.pid
# 4. check after ~10 minutes: new games, no errors, fakeopp lines carry recorded_seats without the turn-horizon seat
python3 - <<'P'
import json
rs = [json.loads(l) for l in open('/root/deploytmp/diversity/v5d/results.jsonl') if '"dve-' in l]
th = [r for r in rs if r.get('th_seat') is not None]
print(len(rs), 'v5e games, errors', sum(1 for r in rs if r.get('error')), 'turn-horizon', len(th),
      'th seat recorded', sum(1 for r in th if r['th_seat'] in (r.get('recorded_seats') or [])),
      'tags', {t: sum(1 for r in rs if r.get('net_tag') == t) for t in {r.get('net_tag') for r in rs}})
P
```

* **Alternative without killing:** wait until the generator prints `done` in `$V/resume9.log` (the list is played out:
  about 3,200 v5d tables were left at 21:10). Then run steps 2-4.
* **Training:**
  * Shards carry no net tag. Separate the two nets' data by seed through the result lines (`net_tag`, `alt_seats`, `teacher`).
  * Turn-horizon tables are recognisable by `th_seat`. Their shards hold only the other seats' records.
  * Add a MANIFEST.json note: from seed 5,064,000 on, make_v5e, bin-th, and the shares used.
* **Rollback:** stop as in step 1, restore `tables.bak9`, and restart with `GEN_BIN=$D/bin-int2/mcts_tables`.

## 6. Files

* `tools/mcts/diversity/make_v5e.py`: the table maker.
* `tools/mcts/turnhorizongen/`:
  * `ident_pick.py`, `run_like_generator.sh`, `ident_compare.py`: the identity check;
  * `smoke_pick.py`, `smoke_report.py`: the smoke test.
* Runs: `/root/deploytmp/diversity/th-gen/`
  * `ident/{new,ref}`, `smoke-th`, `smoke-ctl`, `smoke-alt`;
  * table lists in `mk/`.
