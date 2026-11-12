# MCTS feature version 3: the cheap feature block, re-encoding and retraining (lane features-v3)

Branch `core-mcts-features-v3` (from `core-mcts-distill-1`). Not pushed. Times Berlin. Status: finished 2026-11-11 (pipelines done; logs and nets in `/root/deploytmp/features-v3/`).

Sources: `docs/MCTS_FEATURE_AUDIT.md` (branch `core-theory-features-audit`: 105 step-1 items, step-3 rule-bot quantities R1-R23, the v3 priority table),
the resource study (`core-theory-resource-planning`), the round-planning and production-tree studies, and (user addition during this lane) the production
potential block (production study `core-theory-production-options`).

## 1. What v3 is

`FEATURE_VERSION 3` = the version-2 record with columns APPENDED to the system, seat, objective and global blocks (system 112 -> 173, seat 156 -> 205,
objective 18 -> 28, global 23 -> 31; the option block is the v2 one, FA 81). A v3 record starts with the v2 record of the same state, bit for bit
(test `version_3_extends_version_2_and_the_encoders_agree`, and on 100 % of the re-encoded records, section 4). Consequences: a v2 net becomes a v3 net by
appending zero input columns (`ti4mcts.v3.expand_state`; outputs on v3 records are exactly the v2 outputs, test `test_v3.py`), the "new column zero-initialised"
warm start is exact, and a feature-group ablation is a column mask on the same shards.

Code: `crates/ti4-mcts-features/src/v3.rs` (columns), `encode.rs` (`Layout`, `Encoder::with_version`, `encode_v`, `Frame::new_v`; `Encoder::default()` and
`encode()` are the latest version, the net evaluator picks the encoder from the net's header so v2 nets keep working), `shard.rs`/`schema.rs` (width from the
records), `selfplay.rs` (`Recorder::with_version`, env `MCTS_RECORD_FEATURES`, default 3). Python: `ti4mcts/{schema,data,export,v3,selfplay_train}.py`.

## 2. Item decisions and cost

Cost rule: IN when a column is a sum, count, flag, hop distance or a closed form over data the encoder already reads, with no per-option engine query and no
solver. Measured on 2,251 decisions of 3 rule-bot games (`mcts_encode_bench`, box lightly loaded, x86-64-v3): encode v2 120 us, **encode v3 143 us (+23 us, +19 %)**.

| audit item | decision | what / why |
|---|---|---|
| soft scaling, uncapped counts, TG (A1, C1; gap 8) | IN | the v2 columns were `x/4`, `x/10` (unclipped in the code, only badly scaled: 8 fighters = 2.0); added `ln(1+x)` columns: ships and ground per system and seat (8), per seat totals (2), soft trade goods (1) |
| resource block (B2-B5, C1, C6, L2, L4) | IN | ready / exhausted resources and influence, spendable (ready + TG), ready / exhausted planet counts, production capacity (total, docks, best dock system), supply headroom, tokens in all. Income projection and `reserve_committed` OUT (need the rule bot's `Reserve`, a per-seat planner call); unspent flags OUT (derivable from spendable) |
| fleet capacity and supply headroom (A3, A4, L4) | IN | per system and seat: free capacity (capacity of ships minus the capacity cost of fighters and carried ground forces), supply overflow (supply-counting ships minus the fleet pool) |
| production capacity per seat and per dock system (A14, L2, R14) | IN | per system and seat: sum of dock production (value + planet resources); per seat: total, docks, best system |
| per-system fleet strength (A15-A17, R1; gap 1) | IN as cheap sums, no combat solve | per system and seat: expected hits per round and hit points of ships, and of ground forces (dice x hit chance from the unit table, sustain counts 2), Lanchester log ratio (hits*hp) of the actor against the strongest rival present, space cannon hits (mine / rivals); per seat totals. Exact odds per candidate (Markov crate), `ground_needed`, `takeable_value`, the rule bot's `activation_value` (R3, R5): OUT |
| threat / rival reach (A7, A18, R6, R7) | IN as a distance proxy | per system: rival ships within two hops (3 columns). The exact `movable_counts` per rival costs **about 50 us per rival (150-175 us for the three)**, more than the whole forward pass, so it is OUT; the proxy is 12 us for the whole v3 frame |
| objective deficit (F2, F4, B7, F7, R9) | IN | per objective: threshold, bought flag, absolute gap per seat, "gap <= 1" per seat; per system: objectives served (`objectives_implicating_system`, called only when a revealed objective can use it); global: stage-I / stage-II revealed. "Scored this round" and the unrevealed pool OUT / partly (revealed counts are given, the pool is their complement; scored-this-round needs history the state does not keep) |
| hop distances (A8, R8, R23) | IN | per system: hops to Mecatol, nearest own / free / rival-controlled planet (BFS rows that `Frame` already has) |
| tempo (D4, F6, L6) | IN (cheap part) | seats passed, best rival VP, the actor's VP gap. Initiative rank, tokens left and passed flags were in v2. "Can win at the next status phase" OUT (needs scoreable queries) |
| leader state (H6, R22) | IN | per seat, for agent / commander / hero: locked / available (readied or unlocked) / spent (exhausted or purged). The Xxcha commander's unlock progress is not separate (the seat's influence is in the block) |
| laws / agenda flags (I2) | OUT | `Seen` has no list of laws in play; one call per agenda to test them is not a few microseconds, and votes are delegated anyway |
| per-planet-group aggregates (B1, B10) | IN (small) | best planet worth and free (uncontrolled) worth per system; a per-planet token is OUT (net change) |
| production potential (user addition) | IN, closed form | see 2.1 |
| per-option context (Activate gain, move crosses a rift, `Imagined` gains) | OUT | one engine query per option |
| round plan tokens, production bundle columns, history, per-planet tokens | OUT | as listed in the request |

### 2.1 Production potential (user addition)

Closed form, no engine call (`v3::dry_run`): the rule bot's own preference as a small table. Buys: infantry pair (1 resource, 2 slots), mech (2), destroyer (1),
cruiser (2), carrier (3), dreadnought (4), with the rule bot's worth table (`BASE` worth, ground forces x1.6, ground x0.4 after four) and its ranking
`worth / price`, or `worth / slots` once the money is 6 or more (the `RICH_RESOURCES` rule). A window = production slots (sum of dock production in the system)
and money = ready resources + trade goods. Output (11 columns): slots, free slots after, ground units, small ships, capital ships, resources spent, trade goods spent,
influence lost (the influence of the planets exhausted for the resources, pro rata), money left after, hits added, hit points added. Zero when there is no production.
Not modelled: fleet supply limit of the new ships, plastic limits, technology price discounts, faction production abilities (the rule bot's `enough_ground` / `ground_glut` is only
the x0.4 after four ground units).

* Per system (visible to every Activate option through its system pointer): the window an activation of THIS system would give the ACTOR now (11 columns per system).
* Per seat token (every decision): the best window across the seat's dock systems (the one with most slots), 11 columns, for each of the four seats with that seat's money.
* Warfare: the window at the seat's home system (what a Warfare primary or secondary would give: same production at the home system), 11 columns per seat, and in the global block
  who holds Warfare (mine / a rival's) and whether it is spent (3 columns). Primary and secondary give the same block (both use production at the home system); the token cost differs
  (the secondary costs a strategy token, visible in the seat block).
* Money lost / opportunity cost: resources and trade goods the window consumes, the influence lost, and `money_left` after it.
* Cost: `dry_run` is **0.047 us per window**; a decision calls it for each own dock system (1-3) plus 8 times for the seat tokens: under 1 us per decision, no cache needed.
  The rule bot's helper (`pick_produce_biased`, 2.2 ms per ask in the string view, measured in the production study) is 5 orders of magnitude more expensive and is not used.

## 3. Re-encoding the playouts

* The shards hold only the net seats' full-search records and not the played answers (no fast-search, forced or rule-bot answers; tree reuse and bot memory make a partial replay inexact),
  so the old games cannot be re-encoded from the shards alone. Each game was **replayed with the full search** (same seeds, teacher, flags, `--per-shard 1`); the recorder writes
  v3 plus the identical stored targets. A tape dump for future re-encoding was not added (`Answer` is not serializable and rule-bot memory affects replay); new data is born v3
  (`MCTS_RECORD_FEATURES`, default 3).
* Cost: gen-a 3,000 games about 8.4 h wall on a busy box (24 core-h), v7 12,000 games 55 min, gen-b first 1,500 games (teacher net-d1, round-deep) finished 2026-11-11 16:51 (not used in the arms below).
  Skipped: the scaling shards (live and replay), alignable but about 29 core-h more.
* Checks (`tools/mcts/features_v3/verify_reencode.py`, key = (seed, actor, decision)): **gen-a 318,203 / 318,203 records**, 0 missing, 0 extra, 0 option-count mismatches, 0 v2-column mismatches, 0 mismatches of
  pi / z / vp / meta (`data/gen-a-verify.json`). **v7 held games: 97,866 / 97,866**, all identical (`data/v7-verify-held.json`). The full v7 check ran out of memory (it indexes all 12,000 games), so the
  training part of v7 was not compared record by record; the generator is deterministic (noise = f(seed, decision)) and the held part and the 8-game gen-a test agree 100 %.

## 4. Training (same recipe as net-d1: lr 3e-4, 6 passes over the new records, imitation 0.10 / 0.05, d48 mean pool; seed 0)

Data: gen-a (2,935 train games) + v7 imitation, held = the games net-d1 was held out on (gen-a 7,059 records, v7 97,866). Not in the data: the scaling shards net-d1 saw (72 k records). d48 only: the v3 gain
is small, so a larger net was not plausible (stage 5 found width irrelevant).

Held-out, self-play targets (7,059 records) and imitation top-1 on v7 held (one seed, no spread; small differences are noise):

| net | policy CE | top-1 vs search | value CE (TD) | value CE (outcome) | imitation top-1 |
|---|---:|---:|---:|---:|---:|
| net-d1 (before) | 1.2098 | 48.42 % | 1.1123 | 1.0831 | 72.5 % |
| warm-v3 (d1 + zero-init columns) | **1.1949** | **49.34 %** | **1.1088** | **1.0774** | 73.85 % |
| warm-v2c (control: same data, v3 columns masked) | 1.1970 | 48.83 % | 1.1097 | 1.0811 | 73.97 % |
| scratch-v3 (imitation on v7, then fine-tune) | 1.2045 | 47.90 % | 1.1096 | 1.0805 | 74.52 % |
| scratch-v2c (control) | 1.2236 | 46.81 % | 1.1147 | 1.0796 | 70.72 % |

From-scratch imitation on v7 alone (5 epochs, held v7): v3 top-1 83.49 %, policy CE 0.4793, value CE 1.0547; v2c 82.63 %, 0.5015, 1.0564 (v3 minus v2c: +0.9 points top-1, -0.022 CE;
activate 70.6 vs 68.0, research 59.6 vs 58.5, menu 89.7 vs 87.8, secondary 94.8 vs 93.7, construct 91.4 vs 89.7, draft 77.6 vs 78.0). The features help most where the rule bot's pick is a computation (Activate, Menu).

Ablation, drop one group from warm-v3 (production potential 36 columns, strength/reach 35, objective deficit 13, distances/tempo 16, resource 28), held policy CE / top-1 / value CE outcome:

| net | policy CE | top-1 | value CE (outcome) |
|---|---:|---:|---:|
| warm-v3 (all) | 1.1949 | 49.34 | 1.0774 |
| without production_potential | 1.1959 | 49.26 | 1.0789 |
| without strength_reach | 1.1955 | 49.20 | 1.0780 |
| without objective_deficit | 1.1969 | 49.17 | 1.0775 |
| without distances_tempo | 1.1954 | 49.07 | 1.0790 |
| without resource | 1.1957 | 49.20 | 1.0800 |
| warm-v2c (all dropped) | 1.1970 | 48.83 | 1.0811 |

Every group removes a small part of the gain (CE +0.0005 to +0.002, top-1 -0.1 to -0.3 points); no group stands out and none is distinguishable from noise with one seed. objective_deficit and distances_tempo cost
the most top-1, resource and distances_tempo the most value CE.

## 5. Benches (960 paired seeds, net seat against 3 rule bots v7, m 8, Gumbel 0; the net-d1 and start-net rows are the earlier ones)

Win share (Wilson); paired share difference in points +- SE; paired VP difference +- SE; P(improve) [bootstrap 95 %]; MDE = minimum detectable share difference (80 % power).

| net, budget | win share | vs net-d1 share diff | vs net-d1 VP diff | vs net-d1 P(improve) | MDE | vs start net share diff |
|---|---|---:|---:|---|---:|---:|
| net-d1 64/16 | 67.2 % (64.2-70.1) | | | | | +11.8 |
| warm-v3 64/16 | 69.2 % (66.2-72.0) | +2.0 +- 2.0 | +0.11 +- 0.06 | 52.1 % [49.9, 54.2] | 5.7 | +13.8 +- 2.1 |
| warm-v2c 64/16 | 67.3 % (64.3-70.2) | +0.1 +- 2.0 | -0.03 +- 0.07 | 50.1 % [47.9, 52.2] | 5.7 | +11.9 |
| scratch-v3 64/16 | **71.8 %** (68.8-74.5) | **+4.6 +- 2.0** | +0.16 +- 0.06 | 53.4 % [51.2, 55.5] | 5.5 | +16.4 +- 2.1 |
| net-d1 256/64 | 75.5 % (72.7-78.1) | | | | | +7.8 |
| warm-v3 256/64 | 77.3 % (74.5-79.8) | +1.8 +- 1.9 | +0.00 +- 0.06 | 51.0 % [49.0, 53.0] | 5.3 | +9.6 +- 2.0 |
| scratch-v3 256/64 | **79.1 %** (76.4-81.5) | **+3.5 +- 1.9** | +0.05 +- 0.06 | 51.8 % [50.1, 53.7] | 5.2 | +11.4 +- 1.9 |

Direct feature effect, same data and recipe (paired): warm-v3 against warm-v2c at 64/16: **+1.9 +- 2.1 points**, VP +0.14 +- 0.07, P(improve) 51.7 % [49.5, 53.9]; scratch-v3 against warm-v2c at 64/16: +4.5 +- 2.0, VP +0.19 +- 0.06,
P(improve) 53.0 % [50.7, 55.2]; scratch-v3 against warm-v3 at 256/64: +1.8 +- 1.8 (VP +0.05). The warm-v2c row shows the retrain on the new data alone is worth +0.1 against net-d1, so the warm-v3 gain over net-d1 is the features.
scratch-v2c was not benched. The first-480-seed halves agree in sign everywhere. At 960 games the MDE is 5.2-5.7 points, so only scratch-v3 at 64/16 clears about 2 SE; the others are positive point estimates inside the noise.

## 6. Cost and recommendation

* Encode: v2 120 us, v3 143 us per record (+23 us, +19 %; lightly loaded box). Forward per record (`mcts_net_bench`, 200 records, d48): net-d1 on v2 134.5 us, warm-v3 147.2 us (+9 %), scratch-v3 155.2 us (+15 %; the option counts differ, 9.6 vs 7.8, so
  indicative only). Search: the benches ran on a busy box; the paired s/game of the same run is warm-v3 7.96 s against warm-v2c 7.69 s (+3.5 %) and scratch-v3 7.70 s at 64/16, so about +4 % per game at most (engine and rule bots dilute the per-call costs).
  The sims/s field of the result lines was not recorded (0), so +4 % from the same loaded run is the number to trust; an idle-box sims/s measurement was not made.
* Parity (Rust vs PyTorch, 200 real records each): warm-v3 3.8e-6, scratch-v3 4.4e-6, warm-v2c 4.8e-6, net-d1 on v2 3.3e-6; committed tiny-v3 fixtures 3.9e-7 (all < 1e-4).
* **Recommendation: adopt v3, with scratch-v3** (`/root/deploytmp/features-v3/nets/scratch-v3/weights.t4w`): positive point estimate at both budgets against net-d1 (+4.6 at 64/16, +3.5 at 256/64; VP +0.16 / +0.05; P(improve) 53.4 % / 51.8 %) for about +4 % per game.
  By the standing rule (a positive estimate suffices, the cost is small) this passes. Honest reading: the features alone on the same data (warm-v3 vs warm-v2c) are +1.9 +- 2.1, inside noise; scratch-v3's larger gain mixes the features with a different training path (imitation on v7, then fine-tune;
  its v2 control scratch-v2c has held CE 1.224 against 1.205 but was not benched). Held CE and imitation numbers lean the same way for every net pair (Activate and Menu most). No single feature group is responsible. `warm-v3` (`nets/warm-v3/weights.t4w`) is the conservative choice (keeps
  net-d1's tuning; +2.0 / +1.8, nothing worse than net-d1).
* Not done / next: bench scratch-v2c to separate training path from features; a second seed for held and bench comparisons; fine-tune on gen-a + gen-b (gen-b v3 is ready in `data/gen-b`, 1,501 games, unused); the scaling shards; exact rival reach and per-option gains (too expensive, section 2).
