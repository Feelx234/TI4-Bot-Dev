# Making the generation teacher stronger (branch mcts-generation-improvement-1)

Lane started 2026-11-28 20:50 Berlin. Running log: `/root/deploytmp/generation-improvement/LOG.md`. Generation is paused for this lane.
Status of this document: **interim, 2026-11-29 10:00 Berlin.** Several experiments are still running (section 9); the box is blocked by disk (11.7 GB free).

## Summary (read this first)

1. **Goal (user):** "improve generation" = a stronger TEACHER: the search (net + MCTS, the seats it plays, how targets are formed) that writes the policy
   and value targets; not more games of the same kind.
2. **One teacher improvement is demonstrated in play: drop the adaptive (even-seed) schedule.** Two seats with the adaptive key against two seats with the
   plain 256/64 key (league-leader net, balanced places x factions, fresh seeds): adaptive wins **40.0 % +- 3.1** (960 games), i.e. the plain teacher wins 60 %.
   Cost 54.0 instead of 41.9 CPU-s per game (+13 % over the current half-and-half mix). The adaptive key is on every even-seed table of the live generator.
   The matching STUDENT gain is NOT shown: students trained 4M samples on plain-only vs mixed data are equal (48.7 % +- 3.2 prior-only head to head).
3. **The teacher is far stronger than its own net, and the student is the bottleneck.** Net + search beats the same net prior-only **81.0 % +- 2.5** (960 games).
   By kind (search only on those kinds): menu + activate 67.9 %, secondary + minor kinds 61.0 %, move + closing 59.0 %, draft 49.4 %.
4. **The student is limited by samples seen, not by data.** Held policy CE at 4M samples is the same for 10k, 30k, 100k and 300k games (-0.012..-0.014 vs W5f);
   every run is still improving when it stops; the long scratch chain keeps improving up to 326M samples; the nets are 0.3-0.5 nats above the noise floor
   of single-search targets. More games of the same kind cannot help: this is why 333,000 games showed no effect.
5. **The prior is not at a plateau, but the league cannot see it.** The league leader + 4M more samples on recent games beats the untouched leader
   prior-only **57.5 % +- 1.6** (3,839 games). In the league (all seats with search) the nets are equal. Whether a better prior makes a better teacher
   (same pair WITH search) is running.
6. **Measured and rejected** (each with intervals in section 5): softer search (`cscale=0.1`), softer recorded targets (`tcscale=0.1`: the student gets WEAKER,
   46.5 % +- 1.6, although CE and regret improve), K-averaged shallow searches at equal cost (worse regret), argmax play without the Gumbel draw, searching the
   draft, outcome-mixed value targets (better value prediction, weaker search: 47.0 % +- 3.2), plain-only / no-stale-net data for short student runs.
7. **Methodological finds:** the older `tools/mcts/budget/mk_h2h.py` layout gives one side the same faction deals (the budget study's head-to-head spread is
   partly that); the rule-bot bench saturates and cannot separate arms that differ by 60:40 head to head; held CE and target regret can improve while play
   gets worse (soft targets); a 1-sim "search" under `gumbel=1` is a sample of the prior and loses 11 : 89 to the argmax prior.
8. **Recommended generation configuration (so far):** all tables with the plain key (no `kb=` suffix), stale net `warm-start-20261121-1200` out of the pool,
   optionally record the raw root search value and the net's root value (8 floats per record). No resume date yet: the lane still needs the box (section 9).

## 1. Definition of teacher strength

A teacher T = (evaluator net(s), search settings per decision kind, opponent/seat mix, target formation). Measures, in order of weight:

1. **Play strength at measured cost.** T in two seats against the current teacher (league-leader net, generator key, plain 256/64) in the other two,
   places x factions balanced every 48 seeds, fresh seeds 8,000,000+, te cards, no Support trades, bot v10. Win share of T's seats (50 % = equal),
   95 % interval; 960 games to screen (s.e. 1.62 pp), 3,840 to claim (0.81 pp). CPU-seconds per game reported.
2. **Target quality on fixed positions.** Regret of T's pick and of T's target against a 16 x 8192 uncapped reference on the 960 stratified rows of the
   budget study; cluster bootstrap over the 30 games.
3. **Value-target accuracy** against the realised outcome (Brier / CE by round). Found NOT to track teacher strength (section 5.5).
4. **Student test (the claim).** Students trained on T's targets vs the standard teacher's, paired, with training-seed and data-sampling controls;
   measured by prior-only head-to-head play (held CE and regret are reported but are not trusted alone).

"Policy-improvement gap" = (net + search) over the same net prior-only.

## 2. Seeds (8,000,000+; none used before)

| range | use |
|---|---|
| 8,000,000-8,089,999 | teacher head-to-head benches (knob arms 8,012,000-8,018,479; attribution 8,030,000-8,041,479; extensions 8,020,000+) |
| 8,090,000-8,090,999 | knob smokes |
| 8,200,000-8,249,999 | student-scaling benches (8,200,000-479, 8,201,000-479, 8,249,999) |
| 8,250,000-8,269,999 | outcome-mixed value benches (8,250,000-959, 8,260,000-479) |
| 8,270,000-8,299,999 | paired-relabel student benches |
| 8,300,000-8,349,999 | schedule-subset student benches (8,300,000+, 8,301,000+, 8,302,000+, 8,310,000-959) |
| 8,350,000-8,399,999 | informative-position weighting benches (8,350,000-479, 8,351,000-8,354,839, 8,360,000-959) |

## 3. Sub-lanes

| sub-lane | branch (prefix `mcts-generation-improvement-`) | doc | results under `/root/deploytmp/generation-improvement/` | state |
|---|---|---|---|---|
| existing-data teacher audit | `existing-data-teacher-audit-1` (6e60f01fa) | `MCTS_GENERATION_TEACHER_AUDIT.md` | `existing-data-teacher-audit/` | done |
| teacher search knobs | `teacher-search-knobs-1` (a459c7019) | `MCTS_GENERATION_TEACHER_KNOBS.md` | `bin/`, `smoke/` | done |
| teacher head-to-head bench | `teacher-head-to-head-1` | `MCTS_GENERATION_TEACHER_BENCH.md` | `teacher-bench/RESULTS.md` | running |
| knob target quality | `knob-target-quality-1` | `MCTS_GENERATION_KNOB_TARGET_QUALITY.md` | `knob-target-quality/RESULTS.md` | running |
| outcome-mixed value targets | `outcome-mixed-value-targets-1` (5726910c4) | `MCTS_GENERATION_OUTCOME_MIXED_VALUE.md` | `outcome-mixed-value/RESULTS.md` | done |
| student data scaling and capacity | `student-data-scaling-1` (0202fc10f) | `MCTS_GENERATION_STUDENT_SCALING.md` | `student-scaling/RESULTS.md` | done except the capacity pair |
| paired-relabel student test | `paired-relabel-student-test-1` | `MCTS_GENERATION_PAIRED_RELABEL_STUDENT_TEST.md` | `paired-relabel/RESULTS.md` | running |
| schedule-subset student test | `schedule-subset-student-test-1` (6e95e28ba) | `MCTS_GENERATION_SCHEDULE_SUBSET_STUDENT_TEST.md` | `schedule-subset/RESULTS.md` | running |
| informative-position weighting | `informative-position-weighting-1` (18bc42ac2) | `MCTS_GENERATION_INFORMATIVE_POSITION_WEIGHTING.md` | `position-weighting/RESULTS.md` | running |

## 4. What the existing data said (no new games)

* League with search on (209,498 pool tables): the best net beats W5f 70.3 % [67.5, 73.0]; pool +0.46 logit 11-21 -> 11-24, +0.10 since.
* Policy targets: 90.9 % put > 0.99 on one option (entropy 0.040 nats); the search overrides the net's argmax on 44 % of records; two searches of one
  position agree on 65-69 % of argmaxes; the chosen root candidate beats the next by 0.4-2 pp win probability. `c_scale = 1.0` on min-max-rescaled Q.
* Stale weak net `warm-start-20261121-1200` (fitted strength 17.7 %): ~11 % of seats, counted "strong" (bug in `netpool_manifest.py`).
* 36 % of a seat's decisions are searched, 62 % are rule-bot code; the nine new kinds are never searched.
* Value targets: TD(0.95) over the seat's own root values; the net's round-1 value is worse than a constant against the outcome.

## 5. Experiments and results

### 5.1 Teacher play strength (leader net `scratch-20261125` unless said; candidate in two seats; 50 % = equal)

| arm | games | candidate win share (95 %) | VP diff | cost |
|---|---|---|---|---|
| null (leader vs itself) | 240 | 51.2 % +- 6.3 | -0.05 | 1.0 |
| search 256/64 vs prior-only (argmax) | 960 | **81.0 % +- 2.5** | +1.87 | x43 CPU per game |
| same vs three rule bots v10 (480 paired seeds) | 480 | 85.0 % vs 76.9 %, +8.1 +- 4.8 pp | | |
| adaptive schedule vs plain 256/64 | 960 | **40.0 % +- 3.1** | -0.52 | x0.78 |
| `cscale=0.1` vs standard | 483 | 50.1 % +- 4.5 | +0.00 | 1.0 |
| argmax play (`gumbel=0`) vs generator key | 480 | 46.9 % +- 4.5 | -0.16 | 1.0 |
| generator key at 1 sim (Gumbel sample of the prior) vs prior argmax | 480 | 11.2 % +- 2.8 | -2.90 | |
| generator key, gumbel=0, 1 sim (waste filter only) vs prior argmax | 480 | 51.5 % +- 4.5 | | |

Kind attribution (search with `gumbel=0` only on the named kinds, prior argmax elsewhere, vs prior-only; 480 games each):
draft 49.4 % +- 4.5 | move + closing 59.0 % +- 4.4 | secondary + minor kinds 61.0 % +- 4.4 | menu + activate 67.9 % +- 4.2 | all kinds 78.3 % +- 3.7.

Pending: 3-net ensemble, W5f as teacher vs leader as teacher, K-averaged 4 x 64, 1024 sims with an 8192-node tree, adaptive extension to 3,840 games.

### 5.2 Target quality on fixed rows (provisional, 361 of 960 rows; W5f net; regret of the pick in pp win probability)

standard-256 0.70 [0.51, 0.90] | qnorm-floor-0p05 0.61 | qnorm-floor-0p02 0.62 | cscale-0p3 0.72 | cscale-0p1 0.75 | k-averaged-2x128 0.79 |
cscale-0p03 0.83 (+0.14 [0.01, 0.33]) | k-averaged-4x64 0.86 (+0.17 [0.04, 0.35]) | prior-only 1.12 (+0.42 [0.16, 0.65]).
No setting at equal cost picks better than the standard search. Softer / averaged targets have much lower variance (0.273 -> 0.180 -> 0.063) at equal or worse regret.

### 5.3 Student: data, samples, noise floor (`MCTS_GENERATION_STUDENT_SCALING.md`)

| games | d ref4 policy CE vs W5f (4M samples, warm from W5f) |
|---|---|
| 10k (two subsets) | -0.0121 / -0.0126 |
| 30k (two subsets) | -0.0133 / -0.0138 |
| 100k | -0.0143 |
| 300k | -0.0133 |

Snapshots within a run: -0.003, -0.009, -0.011, -0.013 at 1/2/3/4M samples. Scratch chain: -0.014 (80M) -> -0.039 (168M) -> -0.047 (248M) -> -0.050 (326M).
Noise floor of single-search targets about 0.52 [0.49, 0.55] nats; nets at 1.01-1.07. Capacity pair (126k vs 530k parameters, from scratch, 16M samples) running.

### 5.4 Student: softer targets on the same positions (paired relabel, 1,400 games, fine-tune from the leader)

`tcscale-0p1` (softer recorded target from the SAME searches) vs the standard student, seed 0: held CE better, student prior regret better
(-0.058 [-0.078, -0.043] pp), but prior-only head to head **46.5 % +- 1.6 (3,840 games)**. A soft improved-policy target contains the prior's own logits and
pulls the student back to what it already plays. Pending: K-averaged 4 x 64 targets, second standard relabel (noise control), seeds 1-2.

### 5.5 Value targets (`MCTS_GENERATION_OUTCOME_MIXED_VALUE.md`)

Outcome-mixed value targets improve the round-1 outcome Brier by 0.018 [0.014, 0.023] (two training seeds agree to 0.001), cost 0.003 policy CE, and give a
search that is NOT stronger: 47.0 % +- 3.2 (960 games, with search) against the TD(0.95) control; prior-only vs rule bots -1.0 +- 4.8 pp. Not adopted.

### 5.6 Student: which games (schedule-subset, 28,788 games per arm; prior-only head to head, 960 games)

From W5f (4M samples): plain-only vs mixed 48.7 % +- 3.2; plain without the stale net vs mixed 51.0 % +- 3.2; second plain sample vs mixed 48.2 % +- 3.2;
second vs first plain sample 50.6 % +- 3.2 (data-sampling noise). Rule bots: +8..+13 pp over W5f for every arm, not separable.
From the leader: mixed-from-leader vs the untouched leader **57.5 % +- 1.6** (3,839 games). Pending: plain / adaptive / no-stale from the leader vs
mixed-from-leader; mixed-from-leader vs leader WITH search.

## 6. Reading

* The search teacher is much stronger than the net it trains (81 %), on every action-phase kind. So the target is fine; the transfer is slow.
* The transfer is slow because the student is sample-limited: neither more games (flat 10k-300k), nor cleaner targets by softening (worse play), nor a better
  value fit (no stronger search) help; continued training does (57.5 % prior-only after 4M more samples).
* Search-setting changes at equal cost do not make a better pick (target regret, play). The one setting that is clearly worse is the adaptive schedule
  (16/4 sims on eleven minor kinds, and those kinds are worth 61 % alone).
* The league measures net + search; it hides prior gains. Prior-only head to head on the balanced layout is the sensitive, cheap student measure
  (s.e. 0.8 pp for 3,840 games at about 1 CPU-s per game).

## 7. Recommended generation configuration (interim)

* Seat key for ALL tables: `mcts:net=<net>,sims=256/64,m=8,gumbel=1,full=0.25,lead=product,waste=both,wpen=0.02,wmove=1,hgate=1,reach=1` (no `kb=` suffix on
  even seeds; `make_netpool.py --uniform`). Cost 54.0 CPU-s per game instead of about 47.9 (+13 %): about 890-1,100 games/h at 14 workers.
* Pool: remove `warm-start-20261121-1200` (fix the finished-run test in `netpool_manifest.py`).
* Recording (optional, free): raw root search value and the net's raw root value per record (4 floats each).
* Not recommended: softer targets (`cscale`, `tcscale`, `qnorm`), `kavg` at equal cost, `gumbel=0`, outcome-mixed value targets, a deeper draft search.
* Since more games do not help a sample-limited student, the generator's share of the box could be reduced in favour of training; not tested here.

## 8. Cost and disk

Lane scratch 2.2 GB. Disk fell from 17 GB to 11.7 GB free during the night (mostly not this lane); benches stop below 12 GB. Four requests to free space
are in the log.

## 9. Still running or untested

Running: with-search test of the fine-tuned leader; paired-relabel K-averaged arm and replicate seeds; leader-init schedule arms; informative-position
weighting (six arms, results Monday morning); capacity pair (evening); bench arms of 5.1; the full 960-row target-quality table.
Untested: tree reuse across determinisations; the opponent model in the tree (searcher's own net); searching more decision kinds; the half budget for
move/closing; opponent diversity; reanalysis of old games at scale; a larger share of the box for training; larger batch / lr schedule.
