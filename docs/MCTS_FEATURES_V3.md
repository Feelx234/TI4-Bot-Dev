# MCTS feature version 3: the cheap feature block, re-encoding and retraining (lane features-v3)

Branch `core-mcts-features-v3` (from `core-mcts-distill-1`). Not pushed. Times Berlin. Status: WIP (see the end for what is running).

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

(see 4)
