# Warm-start nets in the data generator (branch core-mcts-generator-warm-nets-1)

Request: after the 4-net bench (docs/MCTS_NET_BENCH_LATEST.md: warm-start-20261120-1800 +2.6 pp and warm-start-20261120-1200 +4.7 pp over W5f in
net-vs-net play) put the two warm nets into the generator's table mix, as searching seats and as opponent nets. Standing decision: no scratch nets.

## 1. How nets are chosen per seat today

`make_v5e.py` (v5d recipe = `make_tables.py` plan + u256 budget) writes the seat strings. Net choice per seat: the recipe's older checkpoints
(ck1..ck14 at scale 0.5, from `loop5/state.json`), the teacher ck10k22 (scale 1.0), W5f/reach-w5f, scratch-v3, te-s3, net-d1/net-gb, plus greedy-hybrid
seats. `--alt-share` (default 0.40, the live stream uses 0) swaps every recorded teacher seat of a share of the eligible tables to one alternative net.
`--th-share 0.15` turns one non-recorded rule/greedy seat into the turn-horizon seat (W5f, 128/32); `--th-record 1` makes it write records
(`th_recorded` marker for `th_exclude.py`). Mix of the 76,000 `dve` tables in the live file: solo 28.0 %, twoplus (1 or 2 rule bots) 30.0 %, rule only
7.0 %, all-net `nets` 15.6 %, all-net `self` 8.7 %, all-net `greedy` 10.5 %; 15 % have a turn-horizon seat. Rule-bot-opponent types are 65 % of the tables
(plus the greedy-hybrid type); the all-net types are cost-heavy (about 27 % of the estimated worker-seconds for 15 % of the tables).

## 2. Design

New options (default off; with `--warm-share 0` every seat string and every old field is unchanged, the rows only gain three fields
`warm_mode`, `warm_seats`, `warm_nets`; checked: `make_v5e.py ... 8000 5132000 --alt-share 0 --th-record 1` reproduces the live `new18.jsonl` row for
row apart from those fields):

    --warm-share 0.2        share of ALL tables with warm-net seats
    --warm-nets NAME=PATH,NAME=PATH   default: the two stable copies (below), used alternately
    --warm-netvsnet 0.4     share of the warm tables that are net-vs-net

* **Searching-seat tables (60 % of the warm tables = 12 % of all):** one plain net seat of a non-all-net table (solo, twoplus, rule types) plays a warm net,
  the rule-bot opponents stay. This is the table type of the main evaluation target (general play); the seat is recorded like any plain net seat.
* **Net-vs-net tables (40 % of the warm tables = 8 % of all):** two plain net seats of an all-net table (`nets`, `self`, `greedy` types with at least two
  plain net seats) play the two DIFFERENT warm nets, one each, against the table's other nets / hybrids; this is the bench situation (warm vs W5f-class
  nets) with training records from both warm seats.
* Alternation: warm net order alternates per table, so 1800 and 1200 get equal shares (split 50/50 over searching seats and over net-vs-net pairs).
* A "plain" seat = `mcts:net=` seat without goal wrapper, `greedy=` key or fake-opponent key, and not the turn-horizon seat (so `--th-record 1` and the
  `recorded` / `th_recorded` logic are unchanged; `recorded` is recomputed per swapped seat). Eligibility is drawn after the turn-horizon draw, so the
  turn-horizon tables and their seats are identical to the version without warm nets; a table never gets both `--alt-share` and warm seats.
* The seat keeps all its keys (sims 256/64 or 16/4 per the recipe, kb= kind budgets, waste/wmove, gumbel, full); `hgate=1,reach=1` are forced (net bench
  seat flags; both warm nets are `--init reach-w5f` fine-tunes with the W5f reach feature layout). The seat's cell becomes `<netname>:<sims>`.
* The budget is unchanged (the swapped seat had the same sims): estimated cost per table unchanged.
* Why 20 %: the rule-bot-opponent tables stay the majority (65 % of all; the 12 % searching tables keep their rule bots), the warm nets are measurably the
  strongest nets (so useful teachers), but they are two nets from one training line, and the generator also feeds scheduled training with all the other
  seat types; 20 % gives about 1,600 warm tables per 8,000, about 10 % of the recorded seats in a table block. Raise it after the warm nets' own
  record quality is known (suggestion: 30-40 % once a warm-trained net beats them).
* Scratch nets stay out (not in the default `--warm-nets`).

Stable copies (made 2026-11-20 from the net bench's copies; sha256 equal to the bench's, so scheduled-training cleanups of `schedtrain/runs/` cannot remove them):

    /root/deploytmp/diversity/nets/warm-start-20261120-1800/weights.t4w   c0080f11396a0d5090716e1a4ff1d04d2e6ef1e9b5d5b45378e6643f73fd93a0
    /root/deploytmp/diversity/nets/warm-start-20261120-1200/weights.t4w   98690cbf21c3977f62d2baec428d4d818aefb627fef4d6e0c613aaac8dc22e05

## 3. Test (outside v5d)

`/root/deploytmp/generator-warm-nets/`: `test200.jsonl` (200 tables, seeds 5,400,000+, `--warm-share 0.2 --th-record 1 --alt-share 0`: 24 searching-seat,
16 net-vs-net), `play24.jsonl` (12 searching + 12 net-vs-net of them), played with the live binary `bin-speed/mcts_tables`, 2 workers, nice 10, same flags and
environment as `gen_v5d.py` (`run24/`). Outcome: 24 / 24 games finished in 260 s, 0 errors, 24 shards (2,965 records, 5 MB); every result line's `cells` equals the table's (warm nets
in the intended seats, e.g. `["warm-start-20261120-1200:256/64", "warm-start-20261120-1800:256/64"]` on the net-vs-net tables, both budgets 256/64 and 16/4
seen) and the `recorded` flags of the result lines equal the table's; the actor set in each shard's `meta` equals the table's recorded seats (24 / 24
games; all 24 games have at least one recorded warm seat). Checked with `check24.py` / `check24b.py` in that folder (venv `/root/mcts-venv`).

## 4. Commands for the coordinator

Refill (the same as the current refill plus the warm options):

    W=/root/TI4-Bot-Dev/.claude/worktrees/agent-a0d10fca62a3bd7a4   # branch core-mcts-generator-warm-nets-1 (merge it first, or point at its worktree)
    V=/root/deploytmp/diversity/v5d
    python3 $W/tools/mcts/diversity/make_v5e.py $V/new19.jsonl 8000 5140000 --alt-share 0 --th-record 1 --warm-share 0.2
    cp $V/tables.jsonl $V/tables.bak22 && cat $V/new19.jsonl >> $V/tables.jsonl    # appending while running is safe only if the binary is restarted at its next restart, as for the earlier refills

### Option B: replace the unplayed tail now (recommended)

Why: the queue holds 9,760 unplayed tables, est. 354,000 worker-seconds, about 8 h at the current pace, so a plain refill at 07:00-09:00 would put the first
warm-net game after tomorrow's training cut. The 8,000 tables of `new18.jsonl` (seeds 5,132,000-5,139,999) are all still unplayed and cost nothing to swap:
`new18w.jsonl` is the same plan (same seeds, same tables, same turn-horizon seats, same budgets) with the warm seats (960 searching + 640 net-vs-net). The 1,760
older unplayed tables stay in front and keep playing for about 1.5 h first, so warm data starts within about 1.5-2 h of the swap.

Steps (generator stopped for about a minute; replace uses ids, resume is by id; W as in section 4):

    V=/root/deploytmp/diversity/v5d; X=/root/deploytmp/generator-warm-nets
    # 0. prepared files (already made): $X/replace/new18w.jsonl (8000 tables, seeds 5,132,000+, ids dve-5132000...)
    # 1. stop wrapper and binary together (the wrapper restarts the binary if only that is killed): kill the python wrapper first, then the binary, wait for exit
    pkill -f tools/mcts/diversity/gen_v5d.py; pkill -TERM -f bin-speed/mcts_tables; while pgrep -f bin-speed/mcts_tables >/dev/null; do sleep 2; done
    # (gen.pid in $V is stale; the wrapper pid is the `python3 tools/mcts/diversity/gen_v5d.py` process, cwd /root/wt/core-mcts-hung-games-1)
    # 2. backups
    cp $V/tables.jsonl $V/tables.bak.prewarm; cp $V/results.jsonl $V/results.bak.prewarm   # 150 MB + 780 MB, disk is fine (36 GB)
    # 3. rewrite: played tables (id in results.jsonl) + unplayed tables that are NOT in new18 + the new warm tables
    python3 $W/tools/mcts/diversity/replace_tail.py $V/tables.jsonl $V/results.jsonl $X/replace/new18w.jsonl $V/new18.jsonl --out $V/tables.jsonl.new
    mv $V/tables.jsonl.new $V/tables.jsonl
    # 4. restart exactly as before (cwd /root/wt/core-mcts-hung-games-1):  nohup python3 tools/mcts/diversity/gen_v5d.py >> $V/resume23.log 2>&1 &
    # (the binary resumes by id: 'N tables to play (M done before)' in gen.log; N = 1,760 + 8,000)

`tools/mcts/diversity/replace_tail.py` (dry run on the live files, written to `$X/replace/tables.dryrun.jsonl`: played kept 100,786, older unplayed kept 1,590, 8,000 dropped, 8,000 new, total 110,376 lines; `unplayed.py TABLES RESULTS` prints the unplayed counts) keeps every table whose id is in results.jsonl (played; the tables in flight when the generator is stopped are rerun by the
resume, as with every restart), keeps the unplayed tables of the old file in the same order EXCEPT those whose id is in `new18.jsonl`, and appends the new
tables; it refuses to run if a new id collides with a played id. Seeds 5,132,000+ have never been played, so results/shards of played games are untouched.

Option A (wait for the refill at about 07:00-09:00) is the same command with `--warm-share 0.2` and costs nothing now but delays warm-net data by 8 h.
**Recommendation: Option B now**, then the refill new19 with the warm options at about 07:00-09:00.

## 5. Does scheduled training read the net-vs-net data unchanged

Yes, with one caveat. `schedtrain/sched.py` reads the shards of `v5d` (sources `v5family`) by result id and builds `seatmap.npz` from the table files by seed
(`strongdata/seatmap.py`: per seed and seat the net class, budget level and kind budgets from the SEAT SPEC). Records are per seat (actor), so net-vs-net
games need nothing special; table rows with the extra fields parse (they are ignored). The caveat: `seatmap.describe` classifies a net as class 1 (W5-class,
"strong" records) only if its path contains one of `STRONG_NETS` (reach-w5f, reach/nets/ck1, ck10-k22, ck10-k21 ...). The warm nets live under
`/diversity/nets/warm-start-...`, so their records are class 2 (old net: old256 / old64 / old16) and are NOT counted or selected as "strong" (the
`strong` rules and `strong_extra` of the warm-start lane would skip them). Fix (one line, in the scheduled-training branch, not in this branch):
add `"/diversity/nets/warm-start-"` to `STRONG_NETS` in `tools/mcts/strongdata/seatmap.py` (and the same in `count.py` if it has its own list) before the
first warm shards are trained on; the data is otherwise used as 'all' in every lane. `th_exclude.py` only looks at `th_seat` and is unaffected.
