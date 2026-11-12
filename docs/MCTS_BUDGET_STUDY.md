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

PLACEHOLDER_RESULTS
