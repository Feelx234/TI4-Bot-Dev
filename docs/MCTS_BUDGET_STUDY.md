# MCTS budget study: how much money per purpose (oracle / headroom study)

Branch `core-mcts-budget-1` (from `core-mcts-production-stage0`). Written 2026-11-12 (Berlin). No heavy gate, no push, no deploy.
Idea (Felix): let the net/search decide how many resources a production step may spend, how much influence goes into Leadership tokens
(exact levels), or alternatively which planets are earmarked for production, research and Leadership.
Method and tools are those of `docs/MCTS_PRODUCTION_STAGE0.md` section 2: fork recorded games at a decision of the net seat, play every
option K times with the same salts (re-seeded chance), odd/even cross-fit against the rule bot's own choice, paired gain, P(improve),
thresholds 0.15 VP / P 0.55 / lower bootstrap bound > 0.

**Continuation: the same as the production study** (net-d1 64/16 at seat 0 plus three rule bots v7, the recorded games of seeds
1000000-1000099 of the distill bench). scratch-v3 was NOT used: its feature version needs the merge of `core-mcts-features-v3` and a re-record
of the games, and the oracle's question (is there headroom in the money levels?) does not depend on the net seat's version.

## 1. What was measured, exactly

Tools (`crates/ti4-mcts/src/budget.rs`, `src/bin/budgetoracle.rs`, `tools/mcts/analyze_budget_*.py`): `budgetoracle scan | trace | headroom --arm
lead|prod|plan`. Everything works in the answer layer; engine and rule bot are unchanged.

**Engine facts found on the way (read from the code and the dumps).**
* Leadership (primary or secondary) is ONE purchase question (`PurchaseAsk`, buy between `min` and `max` tokens, 3 influence per token,
  trade goods count 1 influence each, planets are exhausted for their influence). The secondary is asked as "spend 3 influence for a command
  token" (yes/no, "Follow"/"Skip") and then as the purchase question with `min = 1`. In the agenda phase the secondary can be played too.
* **In the search/lab path the rule bot buys at most ONE token per Leadership point** (its answer is one atom, `Choice::pick` turns an atom into
  `min.max(1)` tokens; `purchase_count`/`multi_answer`, which can buy several, are used by nothing in the MCTS stack). So the rule bot's
  reference is "0 or 1 token": in the 21 windows it bought 1 in 17 and 0 in 4.
* A payment answer is one atom plus the engine's canonical fill (planets in option order, trade goods last), so trade goods pile up (the
  windows had 5.2 goods on average at a Leadership point).

**Arm 2, Leadership buy.** Points: the yes/no question of a secondary, or a purchase question that may buy nothing (primary). Options: tokens
n = 0, 1, ..., min(max, 7) and "unl" (= max when max > 7), i.e. influence t = 0, 3, 6, ..., 21 in steps of 3 as the user asked (cap 21). Forced:
n = 0 answers "no"/decline; n >= 1 answers "yes" and a pay set for n tokens whose lead atom is the rule bot's own first atom, rest by the
engine's canonical fill (`purchase_set`). The rule bot's choice is the unforced play; it maps to t=0 or t=3 (always a step, no partial amounts
occur because the bot buys 0 or 1 token); that step's results are the rule's results (not played twice). Windows: 21 (rounds 1-6 x factions,
one per cell where a cell has a point with max >= 2; 3 cells empty in round 1), K = 8.

**Arm 1, production budget b in {0..20, unlimited}** (22 options). The budget bounds the SUM OF UNIT PRICES of the window (trade goods count as
resources exactly like planet resources: it is the bill, not the sources; the payment sources and placements stay the rule bot's, so a
bill is still paid planets first, goods last; overpay of a planet face is not counted against the budget). Inside the limit: for b at or
below the rule bot's own spend, the rule bot's picks in its own order, each kept when it still fits the remaining budget (the rule bot's
optimiser clipped); above the rule bot's spend, the legal bundle that CONTAINS the rule bundle, costs at most b and spends the most (then the
most units); "unlimited" is the same with no bound. Budgets that give the same multiset share their playouts (a median window has 7 distinct
bundles of the 22 options; `alias` lines in the output). Reference: the rule bot's own bundle (a b >= its spend). Windows: 24 (one per
(faction, round 1-6) cell of the scanned games), K = 8; the DFS enumeration is capped at 3,000 legal bundles (one window hit the cap).

**Arm 3, planet assignment and plans.** Point: the seat's first action-menu decision of a round (planets that are still ready then; other
seats' Leadership/Diplomacy secondaries may already have exhausted some). Each ready planet gets a purpose in {production, research,
Leadership, reserve}; a planet may only go to a purpose whose face it has (resources > 0: production or research; influence > 0:
Leadership); trade goods are shared by all purposes. From the point to the end of the round the seat's payments are restricted to the
earmarked planets (`PlanAgent`, the payment layer: the rule bot's lead atom if allowed, else the smallest covering atom, canonical fill over
the allowed atoms, faces remapped to the question's bit order). Production windows build the rule bundle clipped to (pool resources + goods);
research pays from the research pool; Leadership buys pool influence / 3 tokens (0 tokens answers "no"). A payment the pool cannot make is
answered unrestricted and counted (violation). The rule bot's IMPLICIT assignment is derived from the planets its payments actually
exhausted per purpose in salt 1 and is played as a candidate (a check of the harness: it should equal the rule). The enumerated assignments are
grouped by their money triple (resources of the production planets, resources of the research planets, influence of the Leadership planets);
**the packer** keeps per triple the assignment that gives up the least of the other face (the "plan + packer" formulation: a plan IS a triple,
the packer maps it to planets); candidates = implicit + packer representatives (spread evenly over the triples) + other assignments of kept
triples ("variants", what the packer would not pick), at most 40 per window. Windows: 12 (4 factions x rounds 2-4, at least 3 ready planets),
K = 4 (the arm is the most expensive: 41 options). Plans with explicit spending levels beyond the pools were not run.

## 2. Results


Raw data: `/root/deploytmp/budget-study/` (`out-lead`, `out-prod`, `out-plan`: one JSON line per option with every salt's outcome; `trace-all.jsonl`;
`scan-all.jsonl`; `run_jobs.sh`, `jobs-*.txt`). Analysis: `python3 tools/mcts/analyze_budget_oracle.py DIR`, `analyze_budget_plan.py DIR`,
`analyze_budget_trace.py FILE`. Gain = the net seat's final VP of the picked option minus the rule bot's choice on the held-out salts (odd/even
cross-fit, tie band +-0.05 VP, +-0.01 win share), over windows.

### 2.1 Arm 2: Leadership buy (21 windows, K = 8, about 6.6 options per window)

| measure | value |
|---|---|
| cross-fit gain of the oracle's pick over the rule bot | **-0.155 VP** (SE 0.060, boot [-0.274, -0.048]) |
| better / tie / worse | 1 / 11 / 9 |
| P(improve) | **0.31** [0.19, 0.43] |
| win-share gain (cross-fit) | -0.065 (SE 0.025), better/tie/worse 0 / 15 / 6 |
| in-sample best minus rule (winner's curse included) | +0.113 VP |
| rule choice is the best option (within 0.05 VP) | 11 of 21 windows |
| verdict | **none seen** |

Value against influence spent (mean VP of the option minus the rule's own play, over the windows where the option exists; the step the rule
bot itself plays is, by definition, 0 in a window; the rule bought 1 token in 17 windows and 0 in 4):
t0 -0.16 (n 21), t3 -0.04 (21), t6 -0.19 (21), t9 -0.13 (16), t12 -0.03 (12), t15 +0.01 (9), t18 +0.02 (7), t21 -0.04 (6), unlimited -0.16 (4).
Standard errors per step 0.03-0.25. Shape: **flat to slightly negative, no interior optimum seen**: buying more tokens than the rule bot
(79 option-windows) is -0.10 VP on average, buying fewer (17) -0.19. By round the only non-zero cells are rounds 2 and 4 (-0.41, -0.31, 4
windows each); by faction -0.07 (Jol-Nar) to -0.25 (Sol), all inside the noise (n = 5-6). Detectable effect: the SD of a window's gain
is 0.28 VP, SE 0.06, so at 80 % power (2.8 SE) a mean cross-fit gain of **0.17 VP** would have been seen; a true gain below that is not excluded.

### 2.2 Arm 1: production budget (24 windows, K = 8, 22 budgets collapsing to 7.7 distinct bundles per window)

| measure | value |
|---|---|
| cross-fit gain of the oracle's pick over the rule bundle | **+0.240 VP** (SE 0.176, boot [-0.068, +0.594]) |
| better / tie / worse | 7 / 10 / 7 |
| P(improve) | **0.50** [0.35, 0.65] |
| win-share gain (cross-fit) | +0.000 (SE 0.036), better/tie/worse 3 / 17 / 4 |
| in-sample best minus rule | +0.568 VP |
| rule bundle is the best (within 0.05 VP) | 13 of 24 windows |
| pre-registered verdict | **marginal** (gain >= 0.15 but P < 0.55 and the lower bound is below 0) |

Curve (mean VP minus the rule bundle over the 24 windows; SE in brackets where it is read): b0 -0.06 (0.25), b1 -0.10 (0.26), b2 +0.11 (0.13),
b3 +0.11 (0.11), b4 +0.07, b5 +0.08, b6 +0.08 (0.11), b7 +0.08, b8 +0.05, b9 -0.03, b10 +0.07, b11 0.00, b12 -0.08 (0.06), b13 -0.10 (0.06),
b14-b17 -0.02, b18-b19 0.00, b20 +0.02, unlimited 0.00. By share of the rule bot's own spend: 0 %: -0.06; below 25 %: -0.17; 25-50 %: +0.17;
50-100 %: +0.04. **Unlimited equals the rule bundle in all 24 windows** (the rule bot already buys everything its slots and money allow:
"spend more" has no content, the only freedom is to spend LESS); budgets above the rule's spend all collapse onto the rule bundle.
Shape: flat within the noise, a weak hump at 2-8 resources (about a quarter to a half of the rule bot's median spend of 11) and a loss at 0-1;
no option reaches a reliable gain. By round (4 windows each): R1 +0.66, R2 +0.62, R3 -0.12, R4 +0.47, R5 -0.28, R6 +0.09 (SE 0.1-0.8: unreadable);
by faction: Sol +0.65 (0.30), Letnev +0.31, Xxcha +0.12, Jol-Nar -0.12. In-sample (+0.57) is mostly selection noise: P(improve) 0.50 says half
the windows lose. Detectable: SE 0.176, so the study sees a mean gain of **0.49 VP** at 80 % power; the +0.24 is neither confirmed nor ruled out.
This differs in sign from the stage-0 bundle study (-0.12 VP) because budgets only ever REMOVE units from the rule's build (nothing is added),
so the arm is a one-sided "buy less" family; its small positive cross-fit rests on windows in rounds 1, 2 and 4 and on Sol.

### 2.3 Arm 3: planet assignment and packed plans (12 windows, K = 4, 40 candidates per window)

Per window: 5.8 ready planets (3-10), 7,633 assignments on average (32 to 49,152), **399 distinct money triples** (28 to 1,162): the packer
compresses the planet sets about 19 to 1. Kept 40 candidates (target <= 60): implicit + 29-39 packer representatives (+ 10 variants in the 6
windows run after the variant slots were added). So **a plan decision with the money-level grid has 30 to 1,000 distinct plans, far above
60 unless pruned**; pruning to 40 spread over the triples was used.

| measure | value |
|---|---|
| cross-fit gain of the oracle's best candidate over the rule bot | **-0.062 VP** (SE 0.166, boot [-0.375, +0.250]); better/tie/worse 2 / 6 / 4; P(improve) 0.42 [0.21, 0.62] |
| win-share gain (cross-fit) | +0.042 (SE 0.052); P(improve) 0.54 |
| in-sample best minus rule | +0.94 VP (selection among 40 noisy options with 4 salts) |
| mean over ALL candidates minus the rule | +0.20 VP (SE 0.155; 7 of 12 windows positive): not distinguishable from 0 |
| split-half correlation of the candidates' mean VP (odd vs even salts) | **-0.04**: no sign that one plan is better than another |
| rule bot's implicit assignment replayed through the pools minus rule | +0.15 VP (harness effect: the pool's trade goods are spent more freely than the canonical fill does) |
| packer loss (best of all assignments minus best of the packer's representatives, in sample, 6 windows with variants) | 0.00 VP |
| earmarked money unused in the round | production pool: 51 % of the earmark unused on average (43 % of plans never touch it); Leadership pool: 27 % (23 % fully unused) |
| payments the pool could not make (answered unrestricted) | 0.28 per playout |
| verdict | **none seen** |

Reading: with K = 4 and 40 options the oracle cannot rank plans (split-half 0); the sign of the cross-fit gain is negative; and half of the money
earmarked for production is not spent in the round at all, so a plan that earmarks a lot buys nothing. The detectable mean gain at 80 %
power is **0.46 VP**, so this arm excludes only a large headroom. The packer lost nothing measurable against the best pure assignment (0.00 on
the 6 windows with variants), but with no signal in the values the comparison is weak; it says only that the packed formulation is no
worse in structure (same triples), at 19x fewer distinct sets.

### 2.4 Re-plan triggers (100 recorded games, 636 seat-rounds, net seat's action-phase decisions)

`budgetoracle trace`: between consecutive decisions of the seat in the action phase (same round) the tool compares the seat's controlled
planets, which of them are exhausted, trade goods and available resources/influence. Per round (R1..R7): production windows 0.96, 0.91,
0.54, 0.56, 0.41, 0.43, 0.26 (3.9 per game); Leadership points 0.35, 0.69, 0.93, 0.98, 0.93, 0.84, 0.59 (4.9 per game);
planets lost 0.03, 0.24, 0.46, 0.70, 0.76, 0.66, 0.63 per round (3.1 per game); planets gained 2.7, 2.7, 1.9, 1.7, 1.4, 0.9, 0.5 (11.3 per game;
newly taken planets arrive exhausted, so they rarely add money inside the round); rounds with at least one planet READIED during the action
phase (any cause: Diplomacy primary or secondary, Acropolis, Xxcha, Titans hero, Bio-Stims, cards, expeditions): 0.40, 0.43, 0.35, 0.33, 0.37,
0.38 per round (2.3 events and 3.6 planets per game); trade-good increases 8.1 and decreases 4.8 steps per game.
Whose Diplomacy readied which planet was NOT measured (the tool sees the effect, not the card).
* **Money at the first window vs round start: it differs by more than 2 resources in 40 % of seat-rounds** (136 of 337 with a window; mean -1.3,
  down in 138, up in 57: other seats' secondaries and the seat's own earlier actions spend first). Between two windows of one round it
  differs by more than 2 in 80 % (39 of 49 rounds with two or more windows).
* 95 % of seat-rounds contain at least one trigger of any kind (a loss, gain, ready, goods change or a window).
* **Plan decisions per seat-round**: round start + each window + each Leadership point = **2.4**; adding re-plans on readied planets and on any
  planet lost or gained = **3.9** (max 7). With "keep the plan clamped to what is available" as the default option most of these are
  no-ops (planets lost only matter when the lost planet was earmarked), but the tree cannot know that, so budget 2.4 to 4 extra root-like
  decisions per round and seat.

**Engine events that change planet readiness (grep of `fx::ready_planet` and the exhausting paths)**: Diplomacy (primary: the chosen system's
planets; secondary: two planets, `strategy_primaries.rs`), the status phase (`status_finish.rs`: every planet), Acropolis (`legendary.rs`),
Titans hero (Elysium, `leaders.rs`), Bio-Stims-type technology readying (`technology_windows.rs`, `EStage::Ready`), two leader windows
(`leader_windows.rs`: Xxcha-style ready-a-planet and a unit-removal readying), two action-card effects (`action_cards/effects.rs`,
`action_cards/mod.rs`), agenda outcomes (`driver/agenda/flow.rs`, `ready_limit`), exploration expeditions (`explore_windows.rs`,
`PayReward::ReadyPlanet`). Exhausting: every payment (production, research, Leadership, relics, cards, custodians), captured planets
arriving exhausted. **Missed by a readiness-only trigger list**: (a) cost changes (technology discounts, laws and cards that change unit
or research prices, Sarween-type production discounts) change how much money a plan needs without any planet changing; (b) slot changes (a
dock lost or a system activated: the dock-activation rule of stage 0 adds windows) change the planned windows; (c) trade goods and
commodities (Trade primary/secondary, deals, Keleres' commodities-as-goods) change the free pool; (d) influence value changes (attachments,
laws) change a Leadership plan; (e) a strategy card going to another seat (Leadership or Diplomacy played by someone else later in the round).

## 3. Which formulation, and what it would take

**Headroom summary (net-d1 64/16 continuation, all with the same salts and cross-fit):** Leadership -0.155 VP (P 0.31, detectable 0.17),
production budget +0.24 VP (P 0.50, detectable 0.49, "marginal" by the rule), planet assignment -0.06 VP (P 0.42, detectable 0.46, no
ranking signal). No arm reaches the pre-registered "material" level. What the data do say: (1) the rule bot's Leadership purchase (0 or 1
token) is already as good as any other number of tokens; more is slightly worse, which is a surprise given the goods hoard (5 goods and
5 spendable tokens' worth at a point) and means that **tokens are not the use of money that moves the result**; (2) inside a production window
"spend more" does not exist (unlimited = rule bundle) and "spend less" is flat; (3) earmarking planets does not rank, and half of any production
earmark goes unspent.

**More promising: the exact-budget formulation (arm 1), not the planet assignment.** Reasons: it has one decision per window (about 3.9 per
game against 2.4-3.9 per round for plans), its 22 levels collapse to about 8 distinct bundles per window (a window with 22 options would be
masked to those), it is the only arm with a positive sign (rounds 1, 2, 4 and Sol), and its options are cheap to make legal because the
engine's own window tree already enumerates them. The planet formulation has 30 to 1,000 distinct plans per decision, a state that churns (3.9
plan decisions per round), and measured no ranking at all; its one structural advantage is that it can express the trade of influence against
resources, which the Leadership arm says is not worth much in this setting. If one arm is built, build the budget arm, and fine-tune it
before judging it: the oracle's K = 8 per option cannot resolve differences below about 0.2 VP per window.

**Tree integration (if built).**
* `prod_budget` kind at each production window (the window start question): options = the distinct bundles of the 22 budgets (up to 22, about
  8 on average; masks mark budgets that collapse); the rule bundle is option 0; the payments and placements inside stay the rule bot's. Tree
  size: +1 decision per window (3.9 per game), +8 children each.
* `lead_buy` kind at each Leadership point: options n = 0..min(max, 7) tokens and "all" (at most 9, 5 on average); the secondary's yes/no is
  folded into n = 0 / n >= 1. 4.9 points per game. The rule bot's 1-token buy is option 1 (or 0).
* `round_plan` (arm 3 as the user prefers): root decision of a round-deep search (mode = round) with the money-level plan (triples, <= 60 after
  pruning, option 0 "keep"); re-plan decisions at the triggers of section 2.4 with "keep" first, 2.4 to 3.9 decisions per seat-round.
  The packer is a deterministic function (per triple, the assignment with the least other-face value given up; measured loss vs the best
  pure assignment 0.00 VP on 6 windows) run at every spend question against the CURRENT ready planets, so lost or exhausted planets need no
  repair; the plan stores remaining money levels, not planets.
* **Features beyond v3** (v3 has no money columns that the value net can use for later windows): per seat ready resources and ready influence
  (totals and the top-k planets with both faces), trade goods, commodities, money spent so far this round per purpose, earmarked money per
  purpose and money still free, planned windows left this round (docks without own token, tactic tokens), Leadership played or unplayed this
  round and by whom, Diplomacy unplayed and who holds it, shortfall of the last packing, and the money needed for the NEXT window (the
  unit prices the faction wants). Without these the value head sees only the afterstate counts, which is why the production fine-tune is
  needed in the first place.
* **Training set** (reuse the exploration tags of `docs/MCTS_PRODUCTION_STAGE0.md` section 5): extend the production log with the budget index
  and add a `lead` tag at `LeadAgent` (epsilon exploration over the token counts); every logged window keeps the state reference (game seed,
  decision index, option), the K-salt mean per-seat win share and VP as targets (as `oracle/` shards), plus the money columns above; pairs
  inside one window feed the same ranking loss. Volume: about 4 production windows and 5 Leadership points per game; with K = 8 and about
  8 options a game is about 70 oracle playouts of 5 s per game, so 1,000 games is about 100 core-days: too much for the plain oracle, hence
  the afterstate net (fine-tuned on a few hundred windows with the ranking loss) is the only affordable chooser.

## 4. Caveats

* Net-d1 64/16 continuation, not scratch-v3. K = 8 (arms 1, 2) and K = 4 (arm 3) with 21, 24 and 12 windows: only mean gains of about 0.17, 0.49
  and 0.46 VP could be seen. The pre-registered thresholds (0.15 VP, P 0.55) are therefore not testable for arms 1 and 3, and the "none seen"
  of arm 3 and the "marginal" of arm 1 are statements about this sample.
* The rule bot's Leadership buy is 0 or 1 token only because of the search path's one-atom answer; the bridge's `purchase_count` would buy more.
  If the product's bot buys several tokens, the reference differs.
* Trade goods are shared by all purposes in arm 3 (the pool spends them first when a planet pool is small), which makes plans that earmark
  few planets look better than they are in a game where goods are scarce: the "implicit" check shows a +0.15 VP harness effect.
* The production budget counts unit prices (goods included, overpay excluded). One window hit the 3,000-bundle enumeration cap. The
  round plan covers production windows, research payments and Leadership only; other spending in the round (relics, cards, custodians) is
  answered unrestricted.
* The first action-menu point of a round is after other seats' secondaries have already exhausted some planets (money at that point is 1.3 lower
  on average than at round start).

