# Strong-data ablation: train only on deep teachers? (branch core-mcts-strongdata-1)

Question (user 2026-11-17): what happens if training uses only STRONGER data (deep searches of current nets) and disregards older / weaker
data? This is D1 of docs/STUDY_BOTTLENECK.md (H3 weak historic data, H11 weak improvement operator), plus scratch arms (user addition).
Scripts: `tools/mcts/strongdata/` (seat map, counts, record selection, arms, held eval, benches). Build dir `/root/deploytmp/strongdata-target`.

## 1. What "strong" means, and how much there is

**Definition, per record.** The acting seat of a record is `table.seats[actor]` (mcts_tables builds seat s from spec s; only plain search
seats record: greedy seats and gw>0 goal searches write nothing; gp goal wrappers record their inner search). From the spec:
the net (W5-class = W5f, ck10-ck14, ck10-k21, ck10-k22; older = W5e, W4b, ck1-ck9, te-s3, scratch-v3, net-gb, net-d1, loop3, RV*) and the
budget the seat used FOR THAT KIND (`kb=menu+activate(+jolnar_hero)@256/64` and `kb=<8-11 minor kinds>@16/4` of the adaptive half
override the plain `sims=`). Classes:

| class | rule |
|---|---|
| strong | W5-class net, 256/64 for this record's kind (uniform 256/64 seat or a kb 256/64 kind), and the record's meta `sims` >= 128 |
| w5mid / w5low | W5-class net at 64/16 / at 16/4 (w5low includes the adapt_mask rows: cheap kinds of the adaptive half) |
| old256 / old64 / old16 | an older net at that budget |

The adapt_mask mechanism (`TI4_ADAPT_SEEDS`) only marks the 16/4 minor-kind rows of adaptive-half games (policy weight 0); it does not
know the net, so it is replaced here by the per-record class above (`tools/mcts/strongdata/seatmap.py`, 83,609 tables, no seed clash
inside the v5 family; the v3 pool's seeds overlap v5d's, so classes are only applied to v5-family dirs).

**Counts** (13-kind records with a policy target, the training dirs; `counts.json`; held games seed % 20 == 19 excluded):

| source | games | strong | w5mid | w5low | old256 | old64 | old16 | all |
|---|---|---|---|---|---|---|---|---|
| v5 + v5b (+ eval-rot-v5), v5all-train | 19,794 | 47,398 | 72,302 | 17,064 | 844,874 | 896,135 | 356,538 | 2,234,311 |
| v5c, v5call-train | 3,577 | 85,928 | 77,343 | 36,258 | 81,393 | 78,956 | 41,386 | 401,264 |
| v5d (loop reshard), v5dall-train | 6,242 | 167,527 | 133,175 | 70,211 | 133,110 | 113,725 | 68,435 | 686,183 |
| v5d since (incl. most of the 6,277 dvu- games), group shards | 12,499 | 480,971 | 132,453 | 155,411 | 369,006 | 110,525 | 136,690 | 1,385,056 |
| u256gen U games | 2,500 | 42,957 | 0 | 4,633 | 205,076 | 0 | 30,990 | 283,656 |
| **v5 family** | 44,612 | **824,781 (16.5 %)** | 415,273 (8.3 %) | 283,577 (5.7 %) | 1,633,459 (32.7 %) | 1,199,341 (24.0 %) | 634,039 (12.7 %) | **4,990,470** |
| v3 pool (gen-a, genb, te, div) | | 0 | | | | | | 4,695,874 (older nets, all budgets) |

* Of all v5-family policy targets, 16.5 % are strong; 49 % are 64/16 or 16/4 searches (any net) and 69 % come from older nets. With
  the v3 pool (the W5f recipe), strong targets are about 2 % of what W5f saw (its v5f-train = v5 + early v5b: almost no W5-class 256).
* Where strong records come from (survey over all v5d games incl. held and new kinds): dvu- tables 347k (52 % of their records; the
  rest are scratch-v3 / net-gb seats at 256/64 = old256, and 16/4 seats), adaptive-half games 245k (the kb menu/activate rows), base
  games 159k (W5-class 256/64 seats). In u256gen only 15 % of records are strong: most raised seats are older nets (scratch-v3, net-gb).
* Old256 (1.63M: older nets searched deep) is the largest class; it is NOT counted as strong (task definition).
* 9 new kinds (22-kind layout): 6 % of v5c/v5d records; dropped here (see section 2).

## 2. Setup

* **Layout: 13 kinds (W5f's).** Every arm warm-starts from W5f (a 13-kind net) and must be a drop-in for the W5f slot. 21/22-kind
  shards are NARROWED: records of the 9 new kinds are dropped and the global / option blocks sliced to the 13-kind columns (every
  column a wider layout adds comes after the narrow layout's columns; this drops the menu look-ahead columns that a 13-kind net never
  sees in play either). The 22-kind fine-tunes lost strength (docs/MCTS_W5FK22.md), so the new-kind question is kept out of this test.
* **Selection without copies** (disk was at the 30 GB floor): `ti4mcts/sdselect.py`, active only with `TI4_SD_SELECT=<spec.json>`:
  per training dir a rule keeps record classes, zeroes the policy target of other classes (value loss only, as the recorder's
  no-target rows) or keeps a deterministic random share; the v5d games after the loop's last reshard are read in place through group
  shards (`group.json`, 20 games). `validate.py` loaded all 5,180 v5-family shards through the spec: 0 errors, class totals = counts.
* Recipe of every warm arm = `train_reach.py W` / `train_u256.py`: warm start W5f, feature version 5, 4,000,000 samples, lr 3e-4,
  batch 256, imitation 0.10 search / 0.05 keep (v7 shards), recorded TD(0.95) value targets, seed 0; 2 threads per arm, two arms
  in parallel (the box ran at load 28 on 16 cores: one arm at 4 threads made 210 records/s, two arms at 2 threads 330 + 450).

| arm | data | policy loss on | records (x per pass) |
|---|---|---|---|
| A STRONG-ONLY | strong v5-family records, no v3 pool | all of them | 824,781 (~4.2 passes in 4M samples) |
| B NO-V3 | every v5-family record, no v3 pool | all | 4,990,470 (0.7 passes) |
| C POLICY-STRONG | v3 pool + every v5-family record | strong records only (value on all) | 9.69M (0.35 passes) |
| D CONTROL | v3 pool + a random 16.5 % of v5-family records (same size as A) | all | 4.70M + 825k x2 (v5 share 0.26) |
| F SCRATCH-STRONG | A's data, random init (ck9 architecture), S recipe (imitation 0.30 / 0.10), 16M samples | all | 825k (~11 passes) |
| G SCRATCH-MIXED | D's random v5 subset, no v3, scratch as F | all | 825k (~11 passes) |

## 3. Evaluation

* Held (`held_eval.py`, 13-kind views of games never trained on): **ref4** = 8,580 rows of 79 held v5 games relabelled by 4 W5f
  searches at 256/64 (averaged policy; W5f reproduces the reanalyse number, CE 1.1046 / top-1 56.8 %); **strong** = 30,306 strong
  records of 997 held v5d games (single deep search of ck10-k22 / ck13 / W5f teachers: another family than W5f alone); **mixed** = all
  107,434 13-kind records of the same games. Policy CE / top-1, value CE vs the 4-seat outcome and the actor's win BSS.
* Benches with one frozen binary (`bin/mcts_tables`, deleted at cleanup; sha1 949b414f = copy of the hazard-utility build, tip 8df658160 + tools-only commits; own-seat
  split ON, rule bots v9, S2 flags of loop5d): prior-only (net seat sims=1/1, 480 seeds), the S2 screen (net seat 64/16, 960 seeds),
  2,000 seeds for the best arm, a 2-vs-2 head-to-head with W5f; W5f re-run as the matched reference on the same binary.

## 4. Results

Training (2 threads each, two arms in parallel): A 87 min, D 73, B 60, C 58; scratch F, G 16M samples (62,500 steps) in 2.9-3.0 h each
(estimated 6 h before the start; the box emptied). Arm E (W5f recipe again from ck9, retrain noise) was skipped: the control D and
u256gen's C (-1.6 +- 1.9 vs W5f) already give the retrain noise scale.

**Held, against deep references** (policy CE / top-1; value CE vs outcome; win BSS). Differences of 0.002 are noise-level here.

| net | ref4 CE / top-1 (8,580) | strong CE / top-1 (30,306) | mixed CE / top-1 (107,434) | value CE / BSS (mixed) |
|---|---|---|---|---|
| W5f | 1.1046 / 56.8 % | 1.0915 / 54.4 % | 1.1002 / 54.2 % | 0.924 / 0.325 |
| **A strong-only** | **1.0880 / 57.2 %** | **1.0702 / 55.1 %** | 1.1011 / 54.1 % | **0.917 / 0.330** |
| B no-v3 | 1.0968 / 57.2 % | 1.0807 / 54.8 % | **1.0938 / 54.5 %** | 0.919 / 0.331 |
| C policy-strong | 1.1009 / 56.8 % | 1.0839 / 54.7 % | 1.1087 / 53.7 % | 0.925 / 0.325 |
| D control | 1.1027 / 56.7 % | 1.0892 / 54.5 % | 1.0988 / 54.3 % | 0.926 / 0.324 |
| F scratch strong | 1.1484 / 54.6 % | 1.1337 / 52.0 % | 1.1632 / 51.0 % | 0.924 / 0.328 |
| G scratch mixed | 1.1547 / 53.8 % | 1.1404 / 52.0 % | 1.1516 / 51.5 % | 0.930 / 0.319 |
| (u256gen U / C, ck9, W5e on strong) | | 1.0893 / 1.0916, 1.1025, 1.0933 | | |

* A moves the deep-reference CE by -0.017 (ref4) and -0.021 (strong): more than a whole net generation (ck9 -> W5f: -0.014 / -0.011)
  and more than any earlier lever (reanalyse full relabel -0.015, soft targets -0.006, u256gen -0.002). By kind (strong set): activate
  -0.077 / +2.5 pp top-1, research -0.065, construct -0.031, draft -0.030 / +2.3 pp, menu -0.017; closing / score flat. ref4 (W5f's
  own family) shows the same signs (activate -0.033, construct -0.045, draft -0.043, menu -0.016).
* A pays for it only on the mixed set (it stops imitating weak teachers: +0.001); its value head is the best on all three sets.
* B (all v5, no v3) is second: half of A's deep gain, best on mixed. C (policy masked to strong, v3 kept) gets a third of A's gain:
  with v3 + all v5 at 0.35 passes it sees few strong policy samples. D = W5f within noise everywhere.
* Scratch: both far behind the warm starts at 16M samples (deep-reference CE +0.04 to +0.05 over W5f; S5d, scratch on ALL data at
  32M samples, was +0.045 on the loop's held set). F vs G: F better on both deep references (-0.006 / -0.007) and on value (strong
  value CE 0.876 vs 0.888), worse on mixed. F saw its 825k records ~11 times: over-fitting risk, but its held CE did not fall below
  G's on the deep sets, so the strong set helps from scratch too; the size (825k records) is the binding limit.

**Prior-only bench** (net seat sims=1/1, 480 seeds, paired vs W5f): A **+4.79 +- 2.90** (70.8 %), B +3.54 +- 2.85, C +2.92 +- 2.84,
D -1.88 +- 2.69; F -22.5 +- 3.0, G -16.3 +- 3.1. The prior ranking A > B > C > D follows the deep-reference CE exactly.

**S2 screen** (net seat 64/16, 960 seeds, own split on, same binary, paired vs W5f 77.4 %):

| net | win % | paired win (pp) | VP | margin | won by R6 (% of all games) | win % ended <= R6 / later | mean last round |
|---|---|---|---|---|---|---|---|
| W5f | 77.4 | | 9.34 | +1.81 | 34.5 | 85.8 / 71.8 | 6.79 |
| A | 76.5 | -0.94 +- 1.83 | 9.30 | +1.79 | 34.0 | 84.9 / 70.8 | 6.80 |
| B | 76.7 | -0.73 +- 1.87 | 9.31 | +1.77 | 30.9 (-3.5 +- 2.0) | 83.2 / 72.8 | 6.83 |
| C | 77.8 | +0.42 +- 1.78 | 9.38 | +1.94 | 35.5 | 86.3 / 71.9 | 6.75 |
| D | 75.2 | -2.19 +- 1.84 | 9.28 | +1.73 | 33.3 | 85.8 / 68.5 | 6.80 |
| F | 67.5 | -9.90 +- 1.87 | 8.91 | +0.88 | 20.3 (-14.2) | 72.5 / 65.6 | 7.03 (+0.24) |
| G | 70.4 | -6.98 +- 1.93 | 9.08 | +1.19 | 26.8 (-7.7) | 80.3 / 65.5 | 6.96 (+0.17) |

Vs the control D (unpaired arithmetic of the paired columns): A +1.3, B +1.5, C +2.6 pp; none significant. The scratch nets are slower
(fewer games won by round 6, longer games): the pace deficit is a weak-net effect, not a data effect.

**2,000 seeds for the best warm arm.** A was picked (best deep-reference CE, best value, best prior-only); C had the best 960 point
estimate. A on 2,000 S2 seeds (the 960 above + 1,040 new, same binary): 75.5 % vs W5f 76.3 %, paired **-0.75 +- 1.28** pp, VP -0.01
+- 0.05, margin -0.03 +- 0.09, won by R6 -0.65 +- 1.41 pp, last round +0.02 +- 0.03. No difference at 64/16.

**Head-to-head** (2 seats A + 2 seats W5f, both 64/16 own split on, seeds 1,100,000+, the 6 seat pairings rotating; stopped at 480 of
960 games because a 4-net table costs ~4x a bench game): A's seats win **54.6 % +- 2.3** of the games (50 % = equal), +2.0 SE. This
is the one 64/16 read that favours A: against a net opponent (not v9 rule bots) the better prior shows; a single result at 2 SE.

## 5. Verdict

* **Disregarding old / weak data moves the prior, not (yet) the 64/16 player.** Policy CE against both deep references improves by
  0.017-0.021 with strong-only data (the largest held move any data lever has made), the value head too, and the prior-only player
  gains +4.8 +- 2.9 pp (B +3.5, C +2.9, the size-matched mixed control D -1.9). Against the rule-bot bench at 64/16 the search hides
  it (A -0.75 +- 1.28 on 2,000 seeds; all warm arms within +- 2.2 pp of W5f on 960), but head-to-head against W5f A's seats win
  54.6 +- 2.3 % (480 games). H3/H11 hold for what the net learns; the rule-bot bench at 64/16 is not the metric that shows it.
* **The v3 pool is not a useful regulariser**: dropping it (B) is as good or better on every metric; keeping it while masking the weak
  policy targets (C, the adapt_mask route) dilutes the strong signal (0.35 passes, a third of A's CE gain).
* **Scratch is not competitive at this data size**: F -9.9 +- 1.9, G -7.0 +- 1.9 at 64/16 (-22.5 / -16.3 prior-only), slower games
  (won by R6 -14 / -8 pp). Strong data helps from scratch on the deep references (F < G CE) but F plays worse than G: 825k records x 11
  passes over-fit and lose the coverage of the mixed data. A scratch run needs several M strong records first. Both are 13-kind,
  ck9-architecture nets (drop-ins for the W5f slot; the 9 new kinds stay with the rule bot).
* **Recommended recipe for the next production net**: warm start from the current best net; data = the v5-family records only (no v3
  pool); strong-teacher records (W5-class net at 256/64 incl. the kb kinds) at full weight and visited 2-3x per pass, the rest of the
  v5 family (B's data) at x1 as coverage; 4M samples, the W recipe otherwise. A (strong only) is the right choice once the strong set
  passes ~2M records (u256 generation at ~1,000 games/h adds ~50k strong records/h: 2-3 days); until then the A+B mix avoids A's
  mixed-set drift and 4-pass reuse. Untested combination: one more arm "A-weighted B" plus a full 960-game head-to-head would confirm before production. Generation
  should keep W5-class seats at 256/64 (dvu tables give 52 % strong records; the older-net 256 seats give none) and drop the old-net
  seats from the deep budget.

Files: nets `/root/deploytmp/strongdata-target/nets/{A,B,C,D,F,G}`, specs `nets/*.spec.json`, benches `bench/`, held `held.json`,
counts `counts.json`, seat map `seatmap.npz`, group shards `data/` (json only). Commands: `tools/mcts/strongdata/run_all.sh`
(ARMS, THREADS, SAMPLES), `eval_queue.sh`, `summarize.py s2 960 W5f A B C D F G`.

