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
* Benches with one frozen binary (`bin/mcts_tables` = copy of the hazard-utility build, tip 8df658160 + tools-only commits; own-seat
  split ON, rule bots v9, S2 flags of loop5d): prior-only (net seat sims=1/1, 480 seeds), the S2 screen (net seat 64/16, 960 seeds),
  2,000 seeds for the best arm, a 2-vs-2 head-to-head with W5f; W5f re-run as the matched reference on the same binary.

## 4. Status (interim, 2026-11-17 23:40 UTC)

* W5f matched reference (frozen binary, own split ON): S2 960 = 77.4 % +- 1.4, VP 9.34, margin +1.81, won by R6 34.5 %, mean last round
  6.79; prior-only (1/1) 480 = 66.0 % +- 2.2. Held: W5f ref4 1.1046 / 56.8 %, strong 1.0915 / 54.4 %, mixed 1.1002 / 54.2 %
  (U 1.0893 on strong, C256 1.0916, W5e 1.0933, ck9 1.1025).
* Trained: A (5,192 s), D (4,350 s). Training: B, C (2 threads each), then scratch F, G (16M samples = 62,500 steps, ~6 h each).
* Running in the background: `tools/mcts/strongdata/run_all.sh` (two queues) and `eval_queue.sh` (held eval, prior 480, S2 960 per arm);
  results land in `/root/deploytmp/strongdata-target/{held.json,bench/}`; summarize with `summarize.py s2 960 W5f A D B C F G`.
