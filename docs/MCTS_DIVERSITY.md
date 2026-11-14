# MCTS data diversity lane (core-mcts-diversity-1)

User 2026-11-12: "explore more data beyond the rule bot", "have the greedy net be part of the diversity", "mix in tables where potentially no rule bot is present", goal bots over ANY base (later batch), "have the improvements to leadership on and refuse the Support for the Throne as well".
All earlier data came from one behaviour: the rule bot answers every non-tree question (production, payments, Leadership, token split, retreats, votes) for every seat, and (with rule-bot opponents) also the enemy answers inside the search forks. This lane adds variety in the seats, the opponents and the non-tree answers. Nothing here is a bot version change; every knob is off by default.

## What was built

| piece | where | notes |
|---|---|---|
| merged branches | core-mcts-te-redo-1 (te redo scripts, `rule=` key, card-set env), core-mcts-greedy-1 (seat keys `greedy= leaf= winw= crit= from= early=`), budget-build (generator V2, `ProdAgent`, `prod=tree`, already in the leadership branch) | conflicts in `seats.rs`, `mcts_tables.rs`, `tuning.rs` resolved by keeping both (the harness tuning of the leadership lane, the greedy seat spec, the chooser spec) |
| per-seat exploration | `crates/ti4-mcts/src/diversity.rs`, table-line field `"xp": [null or {...}] per seat` | classes: production bundle (ProdAgent exploration, k candidates), Leadership purchase (0 / minimum / product count / uniform 0..max; yes-no flipped), token split (`gain_command_token`, `redistribute`), payments (`pay_*`), retreat (`announce_retreat`, `retreat_to`), vote (`cast_vote`). Rates `prod lead split pay retreat vote` = epsilon per question of that class at an own-seat question. Works for rule, net and greedy seats. |
| rule-bot variants | `"knobs": "k=v,..."` inside a seat's xp object | rule seats only: the seat's decisions run under another `Tuning` (staged v7 knobs, parameters, `leadership_multi`) swapped in around each decision. Net seats' search forks keep the harness tuning, so the nets do NOT predict these opponents exactly (reduces the perfect-opponent-model edge). |
| log | result line of every game | `xp_log`: one entry per explored answer (kind, seat, round, decision, rule answer, chosen answer / tokens / bundle), per-seat tallies (`tally`: Leadership tokens bought 0..8, token split labels; `prod_tally`: spend of every production window) of ALL answers explored or not; plus `cells`, `xprof`, `type`, `sub`, `est`. Result line holds `z`, `vp`. |
| determinism | draws are hashes of (game seed, seat, decision, class) | pilot: 4 games with explored answers re-run from the table line: result, vp and xp_log identical |
| recording | `--record`, feature version 3, as in the te redo | greedy seats (and goal seats) do not write shard records (their search targets are not the net's policy); their games still feed the other seats' records and outcomes |

Training handling of explored answers: the explored answers are never decisions of the tree (only the 13 tree kinds are recorded), so the shards contain the search's visit targets and the game outcome only; no policy target is built from an explored answer. The value (outcome) target is the actual outcome of the played game, including its explored answers (an honest value of the data distribution, at epsilon 0.1-0.5 per class); the whole games stay in (they are the point of the lane). `xp_log` is kept per game id so a later run can drop or down-weight the games of the `heavy` profile.

All games: te cards (`TI4_MCTS_CARD_SET=te`), `--no-support-trade`, rule bot v7, seeds 4,000,000.. (pilots 4,900,000 / 5,900,000; the goal batch will use 5,000,000+), `--record`, `MCTS_RECORD_FEATURES=3`, net/greedy/goal seats `lead=product` (the Leadership default), rule seats `leadership_multi=true` except about 22 % of rule seats (variant `off`).

## Table mix (4,000 tables, first batch; `tools/mcts/diversity/make_tables.py`)

Order: a seeded shuffle, so a stop at any time leaves every cell at its planned share.

| table type | share of games | seats |
|---|---|---|
| allnet / self | 7.5 % | one cell four times (net x budget), no rule seat |
| allnet / nets | 16.0 % | four cells from the cheap-budget list (16/4, 64/16, some 256/64 and round-deep) |
| allnet / greedy | 10.9 % | 1-2 greedy bots (1-ply g1, hybrid with the te head + te-s3, stage 2 with s3) + nets |
| twoplus / 1 rule | 15.2 % | 1 rule seat + 3 search/greedy seats |
| twoplus / 2 rule | 15.7 % | 2 rule seats + 2 search/greedy seats |
| solo | 27.1 % | 3 rule seats (variants) + 1 search or greedy seat |
| all rule | 7.7 % | four rule-bot variants |

34.4 % of the games have no rule-bot seat, 30.9 % one or two, 27.1 % three, 7.7 % four (the user's suggestion 30-40 / 30 / 20-30 / few). Seat shares: te-s3 20 % (64/16 8.9, 256/64 7.1, 16/4 2.8, round 0.5 +), scratch-v3 17 %, net-gb 8.4 %, net-d1 4.1 %, start net 2.5 %, greedy 9.4 % (g1 1-ply 3.4, hybrid 3.4, stage 2 2.6), rule seats 39.9 % of the seats.
Rule variants (share of rule seats): `leadership_multi` off 22 %, on 30 %, + `prod_ground_cap=2,prod_slot_fill` 12 %, + `prod_tg_pay` 8 %, + `prod_dock_activation` 8 %, bold (`win_margin 0.2, retreat_margin -1.0`) 8 %, careful (1.0 / -0.2) 6 %, tokens (`fleet_tokens_wanted 5, enough_tokens 5`) 6 %.
Exploration profile per seat (rates prod / lead / split / pay / retreat / vote): off 40 %, light 30 % (.10/.15/.10/.05/.05/.10), med 20 % (.25/.35/.25/.10/.10/.25), heavy 10 % (.5/.6/.5/.2/.2/.5); drawn per seat of every table.
Cost model (worker-seconds per game, measured in the te redo): 1.3 + per search seat 1.5 (16/4), 5.4 (64/16), 21 (256/64), 6 (round-deep 64/16), 0.8 (1-ply greedy), 6.5 (hybrid). The 4,000 tables cost about 94,800 worker-seconds (mean 23.7), about 6.6 h at 4 workers without contention; the te redo measured 34 per game (heavier 256/64 share), 8.7 games per minute at 6 workers. Payments via `pay_set_rule` (core-mcts-payment-1) were not taken: random legal payments cover the payment axis; the pay knobs of that branch stay a later opponent variant.
Goal seats (agents A/D, branches core-mcts-goalbots-1 / core-mcts-goalheads-1): a seat kind in `make_tables.py` (`GOALS` json as 4th argument): a goal head over ANY base (rule 25 %, cheap net 50 %, greedy 15 %, net 10 %, 8 % stacked with a second head), `gfrom=2|3` drawn per seat, `lead=product`, 18 % of the non-rule seats when heads exist; second batch with seeds 5,000,000+.

## Retrain plan

Warm start te-s3, the te redo recipe (lr 3e-4, imitation shares 0.10 / 0.05, d48 mean pool, 6 passes, whole-game holdout every 20th game) on: the new games (`tools/mcts/diversity/train.sh`), plus the te redo shards, gen-a, gen-b (old), plus the v7 imitation shards. The new records drive the step count (ratio = 6 x all records / new records). No per-table weights: every record counts once, so the all-net tables (4 searching seats each) contribute about 4 times the records per game of a solo table; their search targets are the nets' own at cheap budgets, the same kind of target as everywhere else. Held-out games are whole games from the new data (div-held), te redo, gen-a, gen-b.
Bench (`tools/mcts/diversity/bench.sh`): 960 seeds 1,000,000.., Support ON-refused, te cards, net seat with `lead=product` against 3 rule bots with `leadership_multi` ON (main row) and OFF (old row), 64/16 and 256/64, against te-s3 and scratch-v3 under the same conditions.

## Continuous loop (user 2026-11-12 evening: run until about 08:00 Berlin)

`tools/mcts/diversity/loop.py 0700 1250` (UTC deadline, checkpoint every 1,250 recorded games; state `/root/deploytmp/diversity/loop/state.json`, log `/root/deploytmp/diversity/loop.out`, resumable):
1. generate (5 workers alone, 2 while a training or an evaluation runs) from queue q (4,000 tables, seeds 4,000,000 + 10,000 q, the mix above; queue 0 = the table list of the pilot-tested first batch);
2. checkpoint k at 1,250 games of the queue: incremental reshard (`reshard_div.py`: held-out = seed % 20 == 19, whole games, fixed across checkpoints; the fixed evaluation seeds 6,000,000+ are never trained on), retrain warm-started from the latest net (first: te-s3), te redo recipe (lr 3e-4, imitation 0.10 / 0.05, 3 passes over every record of new + te redo + gen-a + gen-b, 3 threads; `nets/ck<k>.mix` states the record counts);
3. evaluate with the fixed paired suite (`make_eval.py`, seeds 6,000,000+, 480 games, net seat 64/16 `lead=product`, rule bots with `leadership_multi` on): a) 3 rule bots, b) te-s3 + scratch-v3 + net-gb, c) hybrid greedy + stage 2 greedy + 1 rule bot, d) head to head against the previous checkpoint (2 + 2 seats); baseline row te-s3 first. The fixed suite is NOT recorded (so the curve stays unbiased); the evaluation of a net on fresh seeds enters the training pool through the next queue, where the latest net is a teacher (scale 1, older checkpoints 0.5) in 64/16, 256/64, 16/4 cells against the whole variety of opponents; this is the one deviation from "evaluation games enter the training": the paired set stays out on purpose;
4. the new net joins the teachers of the next queue (`DIV_TEACHERS`); goal heads join through `loop/goals.json` (the `GOALS` format of `make_tables.py`: `goal=<head>` over any base, `gfrom=2|3`, `guntil=5|6|7`, `ghand=8`) as they land; goal seats write no shard records.

Learning curve (filled by the loop; commit after every checkpoint): see `docs/mcts_data/diversity_curve.json` (copy of `loop/state.json` `curve`).

Goal seats: branch core-mcts-goalbots-1 merged (commit b212f556f line); grammar `goal(HEAD,gp=..,gfrom=2|3,guntil=5|6|7,ghand=8):INNER`. Test (2 games, land_grab over rule and over te-s3 16/4 with lead=product): 0 errors, `goal` reports in the result line (covered / differs_from_rule / handback_round), the net seat recorded 65 records. `loop/goals.json` lists land_grab from queue 1 on; more heads are added there as they land.

## Learning curve (fixed paired suite, 120 games per group; net seat 64/16 `lead=product`; win share of the net seat, VP)

| checkpoint | games trained (new) | held-out policy CE (before -> after) | a: 3 rule bots (lm on) | b: te-s3 + s3 + gb | c: hybrid + stage 2 + rule | d: head to head vs previous net (per-seat share, 25 % = equal) |
|---|---|---|---|---|---|---|
| ck0 te-s3 (baseline) | - | - | 66.7 % / 8.97 | 32.5 % / 7.46 | 50.8 % / 8.32 | 28.8 % / 7.40 (vs itself) |
| ck1 | 1,257 (1,161 with records, 127k records) | 1.150 -> 1.145 (top1 .517 -> .519; value CE vs outcome 1.035 -> 1.035) | 70.0 % / 9.12 | 33.3 % / 7.69 | 52.5 % / 8.06 | 28.3 % / 7.25 (vs te-s3: ck1 56.6 % of the wins of the two seat pairs) |
| ck2 | 2,514 (325k records new; ratio 12.0, 3 passes) | 1.145 -> 1.137 | 65.8 % / 8.93 | 35.0 % / 7.85 | 50.0 % / 8.27 | 25.4 % / 7.30 (vs ck1) |

Rotating recorded set (fresh seeds 7,000,000+, 60 games per group, enters training of the next checkpoint) for ck1: a 70.0 %, b 40.0 %, c 38.3 %, d 30.8 %. Standard error of a 120-game share is about 4.3 points: ck1 vs te-s3 is within noise except possibly the head-to-head (+6.6 points of 50). Raw rows: `docs/mcts_data/diversity_curve.json`.
Queue 1 (teacher ck1 + goal heads land_grab, starve, factory, raider, warsun, home_invasion; mecatol_camper, explorer, frontline_pds are added to `loop/goals.json` as they landed) started at 23:24 UTC.

ck2 rotating set (fresh seeds, 60 games per group): a 65.0 %, b 38.3 %, c 55.0 %, d 32.5 %. The fixed-suite curve ck0 -> ck1 -> ck2 is flat inside the noise (a 66.7 / 70.0 / 65.8). From ck3 the loop adds a paired 480-game group (a) (seeds 6,100,000+) for the new net, the previous net and te-s3, with paired differences and SEs (`paired_diff.py`; curve field `big_a`). Queue 2 (started 02:30 UTC) carries all 13 goal heads (2,093 goal seats of 16,000: land_grab 254, mecatol_camper 200, doom 209, swarm 199, home_invasion 171, frontline_pds 168, raider 143, warsun 143, starve 138, leech 137, factory 111, techrush 111, explorer 109); errored games are written to the result lines with `error` and get no shard (404 games, 0 errors so far); goals tests (`goals`, `goalheads`) pass: 3 + 5.

## Exploration fixes (2026-11-13, user feedback on the first 3,235 explored games)

Logs of queues 1-2 (11,693 explored production windows, 19,834 Leadership points): (1) the EMPTY production bundle was 15.7 % of the explored windows: `candidates()` always put "save" second in the list and the explorer draws uniformly from the first k (1 in about 7); (2) lone small bundles (`2x fighter`, `2x infantry`) came from the same uniform draw over non-maximal bundles; (3) Leadership zeros were 50 %: the `flip` mode (rule "yes" -> "no") made 82 % of its draws zero, and the `zero` and `min` modes returned 1 when the purchase question had min 1 (after a "yes").
Fixes (binary installed in `bin/`, applied at the next generation restart / queue): production exploration uses MAXIMAL bundles only (no other legal bundle holds at least the same units and more: slots, money and supply used as far as the window allows), the named shapes (all-ground, fighters, capital, mid-ships, max-spend, max-units, cheaper, more) are computed over the maximal bundles plus up to six hash-drawn maximal mixes, never the empty bundle; Leadership exploration modes at the purchase question only: shift (rule answer -2..+3, never equal to it) 35 %, product 30 %, random 0..max 30 %, zero 5 % (only where allowed and different from the rule); no flip, no min; the follow question keeps the bot's answer.
Probe of the new binary (24 all-rule tables, prod 0.5, lead 0.6): explored production windows 314, empty 0, distinct bundles 200, mean 4.68 units, mean share of the window's slots filled 0.90 (old exploration: 835 distinct, 2.78 units, 15.6 % empty); Leadership modes shift .35 / product .34 / random .30 / zero .01, explored token histogram 0: 6 %, 1: 33 %, 2: 19 %, 3: 13 %, 4: 8 %, 5: 11 %, 6: 3 %, 7+: 6 %.
Natural Leadership buying (48 probe tables, no exploration, `leadlog`): zero share of the purchase questions per seat kind: net with `lead=product` 8 % (mean 2.5 tokens), rule `leadership_multi` on 5 % (3.3 tokens), rule off 4 % (0.96 tokens); at the secondary's yes/no follow question the share of "no" is 7-16 % (round 1: about 50 % "no"). By round the zeros are 0-12 % after round 1; the zeros that exist are the bot declining with influence to spare (not low influence, only 2 of about 40 had the pools at the 7 threshold). So the natural behaviour is NOT at zero half of the time; the 50 % came from the exploration modes.

## Restart after a reboot (and resumable training checkpoints)

`selfplay_train.py` writes an atomic checkpoint (temp file, then rename; the last two `ckpt-<step>.pt` kept; removed at the end) about every 12 minutes (`--ckpt-minutes`, 0 = off): model, optimiser and scheduler state, step and pass counters, the shuffle order of the interrupted pass and the next chunk, the numpy and torch RNG state, the running loss sums, the held-out `before` report. `--resume` continues from the latest one (no checkpoint: starts). The chunk after the checkpoint is replayed with the saved RNG state, so the data order is the same; the weights are equal in distribution, not bit-exact (thread-order float sums). Tested on one thread: SIGTERM at step 1,719 of 4,687, resume from `ckpt-1337` (the loop continued at step 1,399 with the running loss 2.127, finished at step 4,687, checkpoints removed). `loop.py` and `arm.py` pass `--resume --ckpt-minutes 12` and skip a training whose `weights.t4w` and `train.json` exist.
Restart of the loop after a reboot: `cd /root/TI4-Bot-Dev/.claude/worktrees/diversity-1 && nohup python3 tools/mcts/diversity/loop.py 0700 1250 >> /root/deploytmp/diversity/loop.out 2>&1 &` (deadline UTC HHMM; checkpoint every 1,250 games). State: `/root/deploytmp/diversity/loop/state.json` (checkpoint number, queue, games consumed, teacher nets, the learning curve). Resumed: generation (the resumable `mcts_tables` queue skips finished table ids; in-flight games are lost, at most the workers' current games), a checkpoint training in progress (from its last 12-minute checkpoint, loss at most about 12 minutes of work), a finished evaluation (its `.done` files; an interrupted evaluation resumes by table id), the retrain of a checkpoint whose weights exist is skipped. The from-scratch arm: `python3 tools/mcts/diversity/arm.py scratchA 10 0.30 0.10` resumes the same way. Not resumed: a training started by an OLD process (before this commit) restarts from its init; `GEN_WORKERS` (cap file) is read only by a restarted loop.

## Curve update: ck3 and the from-scratch arm (scratchA)

Fixed suite (120 games per group, SE about 4.3 points; net seat 64/16 `lead=product`; group d = per-seat share against te-s3 for scratchA, against ck2 for ck3):

| net | a: 3 rule bots (lm on) | b: te-s3 + s3 + gb | c: hybrid + stage 2 + rule | d: head to head |
|---|---|---|---|---|
| te-s3 (ck0) | 66.7 % / 8.97 | 32.5 % / 7.46 | 50.8 % / 8.32 | 28.8 % / 7.40 (vs itself) |
| ck1 | 70.0 % / 9.12 | 33.3 % / 7.69 | 52.5 % / 8.06 | 28.3 % / 7.25 (vs te-s3) |
| ck2 | 65.8 % / 8.93 | 35.0 % / 7.85 | 50.0 % / 8.27 | 25.4 % / 7.30 (vs ck1) |
| ck3 | 76.7 % / 9.28 | 41.7 % / 8.06 | 52.5 % / 8.28 | 26.2 % / 7.38 (vs ck2) |
| scratchA (random init, 10 passes, imitation 0.30/0.10, 58,719 steps) | 57.5 % / 8.53 | 38.3 % / 7.91 | 40.0 % / 7.92 | 23.8 % / 7.29 (vs te-s3) |

Paired group (a), 480 games, seeds 6,100,000+ (paired difference in win share points, SE; VP difference):
ck1 -> not run; ck2 vs te-s3 -2.5 +- 3.0 (-0.15 VP); ck3 vs te-s3 +2.1 +- 2.8 (+0.08), ck3 vs ck2 +4.6 +- 2.9 (+0.22); scratchA vs te-s3 -2.7 +- 3.0 (-0.18), scratchA vs ck2 -0.2 +- 2.9 (-0.04), scratchA vs ck3 -4.8 +- 2.9 (-0.26). Absolute shares: te-s3 66.5 %, ck2 64.0 %, ck3 68.5 %, scratchA 63.8 %.
scratchA training: held-out policy CE 1.426 -> 1.169, top-1 0.507, value CE vs outcome 1.040 (te-s3 line: 1.15 / 1.035): the from-scratch net reaches the same held-out numbers as the warm line, and plays slightly below on the fixed and paired groups (point estimates negative, within about 1.7 SE of te-s3).

## Restart on the 16-core box (2026-11-13 09:30 Berlin): half the machine, bigger steps

`loop.py 9999 2500` (no deadline; checkpoint every 2,500 recorded games of the queue; warm start from the latest net = ck3). CPU budget 8 of 16 cores, enforced by the loop's phases: generation 5 workers alone; 3 workers while the training (3 threads) or an evaluation (4 workers) runs, so at most 7-8 cores. Disk pause below 40 GB (`DISK_LOW` file). Per checkpoint: paired big group (a) 480 games (seeds 6,100,000+) for the new net, the previous net and te-s3 with `paired_diff.py`; fixed groups b and c 240 games each and d (head to head against the previous net) 120 games (seeds 6,000,000+, never trained on); the rotating recorded set (fresh seeds 7,000,000+ + 10,000 k, 240 games, enters the next training); every second checkpoint (ck4, ck6, ...) the 960-seed paired bench (seeds 1,000,000-1,000,959, 64/16 `lead=product`, 3 rule bots with `leadership_multi` on) of the new net, the previous net and te-s3. Curve fields in `loop/state.json`: `eval` (b, c, d), `big_a`, `eval_rotating`, `bench960`.

ck4 is the default teacher/reference net of the generation seats from queue 5 on (user 2026-11-13; ck4 vs te-s3 on 960 seeds at 64/16 +8.76 +- 2.11 win points, +0.33 +- 0.09 VP; variety groups null): the former te-s3 cells (the largest cell group) are ck4 cells at their old weights, te-s3 stays at a quarter of its old weight, the hybrid greedy seat uses ck4 as its net; te-s3 remains the comparison reference in the evaluation suite (`make_eval.py`, `extras.py`, the paired benches are unchanged).
Waste flag (`waste=both,wpen=0.02`, core-mcts-waste-1) from queue 5: on for the plain net seats, and for about 30 % of the goal seats whose inner is a net (inside the inner net spec); rule bots, greedy seats and goal seats over rule or greedy inners stay unchanged. Table lines carry `waste` as a per-seat list; `loop/waste.json` states the setting, so checkpoints can be split by queue >= 5 and by that flag.
wmove (core-mcts-waste-1 `wmove=1`: drop "done moving" at the own movement step while the activation would stay dead) stays on wherever the waste flag is on (user 2026-11-13): the net seats and the about 30 % net-inner goal seats of queue 5 onward carry `waste=both,wpen=0.02,wmove=1`; `loop/waste.json` has the setting and `wmove_from_queue: 5`; the per-seat `waste` list of the table lines means this whole string.

Time-head fallback (core-mcts-solo-1, merged; every flag default off): from queue 8 about 25 % of the 256/64 net seats whose net has time heads play `time=neg,tw=0.0,fb=10,fbz=1.0` on the RV7 weights (ck7 policy and value plus the any-leaf time heads); only 256/64 (the fallback was +0.017..+0.031 there, negative at 64/16), including the net inner of goal seats, with the waste flags as on the other net seats. `loop/fallback.json` records share, queue and heads; table cells read `ck7:256/64:fb`. Later teachers (ck8+) need `tools/mcts/solo/retrain_time_heads.sh CKPT OUT` (about 90 minutes at 3 threads) and an entry in `NETHEADS` of `make_tables.py`; until then the fallback stays on ck7 seats (ck7 keeps full weight in the 256/64 cells of queue 8). Queue 7 and the ck7 extension set carry no fallback seats.
