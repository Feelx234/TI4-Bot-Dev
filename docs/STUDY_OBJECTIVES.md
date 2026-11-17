# Study: could the bots have met the objectives they missed? (public objectives and the Imperial point)

Date 2026-11-17, branch `study-objectives-1` (off `study-vp-pace-1`). Read-only follow-up to `docs/STUDY_VP_PACE.md`. No bench games were
played; the same 150 recorded games were replayed (100 W5f 64/16 games from `diversity/v5c`, 50 W5f 256/64 games from `u256gen`; all
replay to their logged end).

**Question (Felix, refined).** `STUDY_VP_PACE.md` already showed that a seat scores whatever is scoreable, and that a rule bot has nothing
scoreable in 41-47% of its status phases. This study asks the counterfactual: **for every public objective (and the Imperial point) a seat
did not meet, could it have met it?** How far was it from the requirement at the start of the action phase and at its pass, and could it
have closed the gap with what it had that round?

## Method

The tool `crates/ti4-mcts/src/bin/objectives_reach.rs` looks at three points of every round, for every seat:

- **A**: the first action-phase question (all planets ready).
- **P**: the seat's pass.
- **S**: the first status-phase question, before any scoring.

At each point it reads `have / threshold` for every revealed public objective the seat has not scored, using the engine's own requirement
functions (`query::objectives::{counting_progress, remaining_position_progress, bought_progress}`). These are the same functions that
decide what is scoreable.

An objective that is **unmet at S** is a miss. Each miss is put in one class:

| class | meaning |
|---|---|
| **a** | could have been met that round, starting from A, with the seat's own tokens, units and resources |
| **aP** | (part of a) could still have been met at the pass, with what was left |
| **b** | could have been met with one more round of planning |
| **c** | out of reach for that seat in that round |

How a miss is classified depends on the kind of objective:

- **Board objectives.** These count planets, systems with units, or ships in systems (Expand Borders, Found Research Outposts, Corner the
  Market, Outer Rim, Explore Deep Space, Make History, Intimidate Council, Push Boundaries, ...). The check uses the engine's real
  movement rules (`transit::activatable`, `reach::SeatReach` / `SeatFleet`, `transit::loadable`):
  - It lists every system the seat can activate. For each one it finds the ships that can reach it. A ship never starts from a system that
    holds the seat's own command token.
  - It counts the ground forces those ships can carry, and the planets they could take: planets with no rival ground forces. Systems with
    rival ships are skipped, since moving there means a fight.
  - It picks activations greedily by how much each one adds to the objective (the engine's progress on the imagined position). It uses at
    most as many activations as the seat had tactic tokens, and at most one activation per origin system.
  - **a** = met with the tokens and units the seat had at A. **aP** = met with what was left at P.
  - **b** = met using any system within 3 tiles of the seat's units that has no rival ships, with unlimited ground forces and 3 extra
    tokens.
- **Rule objectives.** These are checked with closed-form rules:
  - **Research** (Develop Weaponry, Diversify Research, ...): one research per Technology secondary, which needs 1 strategic token and 4
    resources, or two researches with the Technology primary. Prerequisites are ignored.
  - **Structures:** Construction primary or secondary.
  - **Raise a Fleet:** ships in the seat's largest fleet, plus ships built at a dock for 1 resource each, within the seat's fleet supply.
  - **Engineer a Marvel:** a dock and at least 8 resources to build the flagship.
  - **Bought objectives** (spend resources, influence, trade goods or tokens): **a** means the seat could afford the price at A, so it could
    have kept the price back until the status phase. Nothing can be bought back after the pass.
  - **Attachment and rival-home objectives:** these depend on exploration luck or on invading, so they always count as **c**.
- **VP accounting.** A seat scores only one public objective per status phase, so a miss costs a point only when the seat met **nothing**
  at S. The key table therefore looks at status phases where nothing was met, and takes the best class among that seat's open objectives.
- **Imperial point.** Each round the tool records, at A:
  - the holder of the Imperial card, and who controls Mecatol;
  - the holder's ships that can reach Mecatol this activation, and the ground forces they carry;
  - the defenders on Mecatol;
  - the tile distance from the holder's nearest ship to Mecatol;
  - the order of the strategy-card draft.

  A missed point is **a** if Mecatol can be activated, the reaching ships and ground forces outnumber the defenders, and the holder has a
  tactic token. It is **b** if the holder's nearest ship is 2 tiles or fewer away.
- **Cost.** The run took 44 s on 1 core at nice 10. The outputs are two small JSON-lines files in the scratchpad.

**Caveats.**

- Class a is an **optimistic upper bound**:
  - It ignores combat dice and the custodians' 6 influence.
  - It ignores conflicts between objectives, and what the seat gives up by changing its plan. For example, keeping 8 resources back means
    no production that round.
- Class a is also partly **pessimistic**, because the move check uses one activation per origin and does not count pick-ups along the way.
- The fork experiment (apply the cheapest closing move and replay the status phase) was **not run**. Driving the tactical-action
  questions from a fork needs a move driver that does not exist yet. The tool reuses the engine's requirement functions on the imagined
  position instead.

## Headline

**Status phases with no public objective met, rounds 3+**

|  | rule bot | net seat |
|---|---|---|
| share of status phases with nothing met | **47%** | 27% |
| ... of which a fix existed that round (a) | **54%** | 50% |
| ... closable with one more round (b) | 41% | 35% |
| ... out of reach (c) | 5% | 15% |
| recoverable VP per seat per round, (a) | **+0.29** | +0.15 |
| recoverable VP per seat per round, (a)+(b) | +0.54 | +0.29 |

- **The rule bots usually could have scored.** In more than half of their empty status phases, an objective was within that round's means.
  Only 5% are out of reach.
- **But almost never at the pass.** Only 2% of those misses can still be closed when the bot passes (aP). The bot spends its tokens and
  resources on something else first: at the pass it has about 1.0 tactic token and 3 ready resources left, against 2.1 and 13.8 at the
  start of the action phase.
- **This is a planning-order problem, not a capability problem.**

**Which fix was available in the empty phases (rounds 3+; one phase can have several):**

| fix | rule bot | net seat |
|---|---|---|
| activations (move or expand): Intimidate Council, Make History, Outer Rim, Explore Deep Space; mean 1.33 activations | 28% | 27% |
| keep a bought objective's price until the status phase: Erect a Monument, Sway the Council, Amass Wealth, Lead from the Front | 19% | 20% |
| research: Develop Weaponry, Diversify Research | 13% | 10% |
| build the flagship: Engineer a Marvel | 6% | 6% |
| gather or build a fleet | 2% | 1% |
| no fix of class a | 46% | 51% |

**Per objective (rule bots, misses in rounds 2+; full table in the appendix):**

- **Usually closable in the round (a):**

  | objective | share a | note |
  |---|---|---|
  | Erect a Monument | 85% | shortfall 0.3 at the action-phase start, 6.0 at the status phase |
  | Sway the Council | 76% | |
  | Engineer a Marvel | 90% | |
  | Lead from the Front | 60% | |
  | Make History | 52% | |
  | Diversify Research | 46% | |
  | Outer Rim | 42% | |
  | Intimidate Council | 37% | |

  The bought objectives are affordable when the round starts and are spent away during it.
- **Needs one more round of expansion (mostly b):**

  | objective | share b |
  |---|---|
  | Found Research Outposts | 74% |
  | Corner the Market | 74% |
  | Expand Borders | 83% |
  | Explore Deep Space | 76% |
  | Develop Weaponry | 68% |
  | Intimidate Council | 61% |

  The planets and systems these need exist within 3 tiles, but the rule bot's planet count is flat after round 3 (7.6 planets). The net
  seat's keeps growing (9.7 planets).
- **Structurally out of reach (c):**
  - **Raise a Fleet, 90%.** The rule bots carry only 3.4 fleet tokens, and 5 ships in one system need 5. The net seat has the same
    problem: 94% c with 3.1 fleet tokens.
  - **Improve Infrastructure 87%, Build Defenses 70%.** These need two or more Construction uses.
  - **Negotiate Trade Routes 63%.** Short by 4 trade goods.
  - **Amass Wealth 70%** and **Push Boundaries 74%.**
  - **Discover Lost Outposts.** Depends on exploration luck.
  - Most stage II objectives.

**Imperial point (rounds 3-6):**

- **The pick is the bigger leak.**
  - A rule bot holds Imperial in 356 of 573 rounds, but scores the point in only 13-25% of them. It sits on Mecatol at the action-phase
    start only 18-24% of the time. In 76-78% of those rounds another seat holds Mecatol.
  - In 236 of the 573 rounds (41%), a rule bot drafted Imperial, did not score, and another seat held Mecatol at the draft (the net seat
    in 156 of them). In about 96% of those rounds, the Mecatol holder came to pick only after Imperial was gone.
- **The missed points themselves:**
  - 22-31% were class a: the bot could reach Mecatol and outnumber the defenders that round.
  - 51-58% were class b: Mecatol was 2 tiles or fewer away (1.8 tiles on average).
  - The net seat scores 60-73% of its Imperial rounds.
- **Mecatol behaviour of the rule bots.**
  - They do go to Mecatol. They take the custodians early: a rule bot controls Mecatol at the round-3 draft in 41% of games, the net
    seat in 31%.
  - But they lose it to the net more often than they take it back: control passed from a rule bot to the net 60 times between drafts,
    and from the net to a rule bot 32 times. After that, they rarely retake it.
  - `mecatol_takeable` (`crates/ti4-rule-bot/src/lib.rs:811`) returns false once the custodians are removed. So a Mecatol that a rival
    holds is never "takeable" for the Imperial pick or for the Imperial play.
  - The rule bots still draft Imperial: `card_score` (`objectives.rs:1139`) adds +12 for "a public objective met now", and Imperial's
    primary then scores that objective at once.
  - The knob that would fix the draft, `mecatol_imperial_priority`, is in the tuning (`tuning.rs:148`) but off in every bot version.

## What would fix it: rule-bot changes, ranked by expected effect

Expected VP is per round, for the whole table of 4 seats, against today's 5.24. The human baseline is 8. The estimates take the
recoverable shares above and discount them for the optimism of class a.

1. **Plan the objective first in the action phase** (captures the activation and research a-fixes: 28% + 13% of empty phases).
   - **What to change.** At the first action-phase decision, when no public objective is met, use the closing plan this tool computes:
     the cheapest set of activations, or the research that meets one revealed objective.
   - Commit to it before secondaries and before low-value activations, and protect the tokens it needs. This is the `Reserve` idea applied
     to tactic tokens and ships.
   - **Where.** In `objectives::pick_action`, a new first branch. Today the objective layer adds `COMPLETE_VALUE` 6 per VP to a system's
     value, but other systems and secondaries still come first. In `pick_secondary`, the Technology secondary should be taken when a
     research closes an objective. The backward planner (`crates/ti4-rule-bot/src/backward`) already has the plan and step framework.
   - **Expected:** +0.3-0.4 combined VP per round. **Effort:** medium, 2-3 days. **Risk:** medium (less expansion tempo); check against
     the rule-bot win-share gate.
2. **Make the bought-objective reserve sticky** (19% of empty phases; Erect a Monument and Sway the Council misses are 76-85% class a).
   - **What is wrong.** `Reserve::of` / `Reserve::choose` (`objectives.rs:375-400`) only reserves while the objective is still
     *affordable now*. One spend that is not covered drops the seat below the price. The goal is then no longer `satisfied`, the reserve
     disappears, and the bot spends everything: the shortfall is 0.3 at A and 6 at S.
   - Possible leaks: the custodians' 6 influence, the Leadership token buys (about 6.5 influence per round, per `STUDY_VP_PACE.md`), and
     tactical production.
   - **Fix.** Fix the reserve at the first action-phase decision of the round, keep it until the status phase, and route every spend
     path through `spare_resources` / `spare_influence`.
   - **Expected:** +0.2-0.25 combined. **Effort:** small, about 1 day. **Risk:** low.
3. **Imperial draft rule** (the biggest Imperial leak).
   - **What to change:**
     - Switch on `mecatol_imperial_priority`.
     - In `card_score`, give the +12 "public ready" bonus only when no other seat that holds Mecatol picks after this seat, or halve it.
     - Let `mecatol_takeable` also return true for a rival-held Mecatol that `activation_value` says the bot wins.
   - **Expected:** Imperial goes to the seat on Mecatol in most of the 41% of rounds counted above. That is +0.3-0.35 combined VP per
     round from the Imperial point, minus part of the 0.18 "extra public" per rule bot.
   - **Effort:** small. **Risk:** VP shifts toward the net seat, which holds Mecatol about 60% of the time. Rule-bot strength falls
     unless item 4 comes with it.
4. **Retake Mecatol and keep it** (22-31% of missed Imperial points are class a, 51-58% class b at 1.8 tiles).
   - **What to change:** switch on `mecatol_guard` (`tuning.rs:147`) and value Mecatol after the custodians are gone (`mecatol_takeable`,
     above).
   - The goal-bot head `mecatol_camper` (`crates/ti4-mcts/src/goals/mecatol_camper.rs`, `docs/MCTS_GOALBOTS.md`) already shows the
     effect on a rule base: Mecatol control rises from 0.25 to 0.40-0.43 in rounds 5-7, at about 5 points of win share. Its scoring
     (Imperial +6 at the draft only while controlling, +2 for activating Mecatol) can be ported to the rule bot, or the head can be used as
     a seat.
   - **Expected:** +0.15-0.25 combined. **Effort:** small (knob) to medium (port). **Risk:** medium; combat on Mecatol costs fleets.
5. **Flagship for Engineer a Marvel.** When Engineer a Marvel is revealed and unscored and the bot has 8 or more resources and a dock, it
   should build the flagship. This applies in 6% of empty phases.
   - **Where:** the production pick (`pick_produce` / `backward/production.rs`).
   - **Expected:** +0.05-0.1. **Effort:** small. **Risk:** low.
6. **Fleet supply for Raise a Fleet / Command an Armada.** When one of these is revealed, the status-phase token redistribution should
   bring the fleet pool to 5 (or 8). Today it is 3.4, which makes 90% of the misses structural. With 5 fleet tokens, these become class a
   or b.
   - **Expected:** +0.05-0.1. **Effort:** small. **Risk:** low (one fewer tactic token).
7. **Expand toward the revealed objective with a two-round horizon** (the b class: Found Research Outposts, Corner the Market, Expand
   Borders, Explore Deep Space, about 41% of empty phases).
   - **What to change.** In rounds 2-5, target planets with tech specialties or the matching trait, and edge or empty systems, one round
     ahead. Keep expanding after round 3: planets are flat at 7.6.
   - **Expected:** up to +0.5 more combined on top of items 1-2 (the a+b bound is +0.54 per rule seat-round). **Effort:** large. **Risk:**
     medium.

Items 1-6 together give an optimistic bound of about +1.0-1.3 combined VP per round: from 5.2 to about 6.3-6.5. That is about one round
shorter. Adding item 7 approaches 7. The human 8 also needs more secrets (out of scope here). Suggested order: 2, 5 and 6 (cheap, low
risk), then 3+4 together (so the Imperial change does not only feed the net seat), then 1, then 7. Each step should be checked with a
small bench before it goes into the staging version.

## What would help the net seat (1.64 VP per round vs the human 2.0)

- **Empty status phases.**
  - The net seat meets nothing in 27% of its status phases in rounds 3+. Half of those had a class-a fix: +0.15 VP per round, rising to
    +0.29 with one more round of planning.
  - Its class-a misses: Outer Rim, Lead from the Front (spends its tokens), Develop Weaponry, Engineer a Marvel (no flagship), Erect a
    Monument, Diversify Research, Found Research Outposts.
  - It leaves 4-5 influence and resources ready at its pass and ends rounds 5-7 with up to 8 idle influence (`STUDY_VP_PACE.md`), so a
    reserve-style target for bought objectives would cost it little.
- **Raise a Fleet:** 94% structural for the net seat too (3.1 fleet tokens).
- **Imperial.**
  - The net seat scores 60-73% of its Imperial rounds. The misses are mostly class a (55-75%): Mecatol was reachable that round.
  - It gets the card in only about 1/3 of rounds, because a rule bot drafts it first in about 96% of the rounds where the net holds
    Mecatol. The rule-bot draft change (item 3) gives it the card. A training signal for "score Imperial when holding Mecatol" would also
    help.
- **Stage II.** It misses more stage II objectives as class c (15% of its empty phases) than the rule bots do.

## Files and reproduction

- `crates/ti4-mcts/src/bin/objectives_reach.rs`: the replay tool. It is read-only and writes JSON lines to stdout.
- `tools/mcts/study/objectives_reach_report.py`: the tables below.

```
cargo build --profile gate -p ti4-mcts --bin objectives_reach
objectives_reach --answers /root/deploytmp/diversity/v5c/answers.jsonl --net reach-w5f --sims 64/16 --max 100 > w5f64.jsonl
objectives_reach --answers /root/deploytmp/u256gen/answers.jsonl --net reach-w5f --sims 256/64 --max 50 > u256.jsonl
python3 tools/mcts/study/objectives_reach_report.py w5f64.jsonl u256.jsonl
```

## Appendix: tables (150 games)

#### Unmet public objectives at the status phase, rounds 2+: share closable (a = that round from its start, aP = still at its pass, b = one more round, c = out of reach)

| objective | stage | requirement | side | misses | aP | a (incl. aP) | b | c | mean shortfall at status | at action start |
|---|---|---|---|---|---|---|---|---|---|---|
| FoundResearchOutposts | 1 | 3 planets with tech specialties | rule | 472 | 0.00 | 0.13 | 0.74 | 0.13 | 1.60 | 1.63 |
| FoundResearchOutposts | 1 | 3 planets with tech specialties | net | 84 | 0.01 | 0.26 | 0.63 | 0.11 | 1.60 | 1.88 |
| RaiseAFleet | 1 | 5 non-fighter ships in 1 system | rule | 429 | 0.05 | 0.06 | 0.04 | 0.90 | 2.61 | 2.73 |
| RaiseAFleet | 1 | 5 non-fighter ships in 1 system | net | 155 | 0.03 | 0.03 | 0.03 | 0.94 | 2.80 | 2.81 |
| DevelopWeaponry | 1 | 2 unit upgrades | rule | 411 | 0.00 | 0.28 | 0.68 | 0.05 | 1.74 | 1.93 |
| DevelopWeaponry | 1 | 2 unit upgrades | net | 89 | 0.00 | 0.64 | 0.31 | 0.04 | 1.26 | 1.45 |
| ExploreDeepSpace | 1 | units in 3 systems without planets | rule | 411 | 0.00 | 0.23 | 0.76 | 0.01 | 2.42 | 2.59 |
| ExploreDeepSpace | 1 | units in 3 systems without planets | net | 132 | 0.05 | 0.30 | 0.68 | 0.02 | 2.48 | 2.61 |
| IntimidateCouncil | 1 | ships in 2 systems adjacent to Mecatol | rule | 386 | 0.02 | 0.37 | 0.61 | 0.02 | 1.69 | 1.71 |
| IntimidateCouncil | 1 | ships in 2 systems adjacent to Mecatol | net | 57 | 0.11 | 0.54 | 0.37 | 0.09 | 1.40 | 1.39 |
| PopulateTheOuterRim | 1 | units in 3 edge systems | rule | 356 | 0.04 | 0.42 | 0.57 | 0.02 | 1.87 | 2.01 |
| PopulateTheOuterRim | 1 | units in 3 edge systems | net | 139 | 0.05 | 0.39 | 0.57 | 0.04 | 1.91 | 2.23 |
| NegotiateTradeRoutes | 1 | spend 5 trade goods | rule | 351 | 0.00 | 0.13 | 0.24 | 0.63 | 3.97 | 4.08 |
| NegotiateTradeRoutes | 1 | spend 5 trade goods | net | 92 | 0.00 | 0.05 | 0.38 | 0.57 | 3.80 | 4.01 |
| DiscoverLostOutposts | 1 | 2 planets with attachments | rule | 346 | 0.00 | 0.00 | 0.00 | 1.00 | 1.50 | 1.50 |
| DiscoverLostOutposts | 1 | 2 planets with attachments | net | 64 | 0.00 | 0.00 | 0.00 | 1.00 | 1.47 | 1.54 |
| AmassWealth | 1 | spend 3 inf + 3 res + 3 TG | rule | 340 | 0.00 | 0.16 | 0.14 | 0.70 | 2.73 | 2.29 |
| AmassWealth | 1 | spend 3 inf + 3 res + 3 TG | net | 91 | 0.00 | 0.12 | 0.08 | 0.80 | 2.59 | 2.51 |
| PushBoundaries | 1 | more planets than 2 neighbours | rule | 325 | 0.00 | 0.11 | 0.15 | 0.74 | 1.68 | 1.73 |
| PushBoundaries | 1 | more planets than 2 neighbours | net | 42 | 0.00 | 0.19 | 0.12 | 0.69 | 1.48 | 1.74 |
| CornerTheMarket | 1 | 4 planets of one trait | rule | 323 | 0.00 | 0.15 | 0.74 | 0.11 | 1.74 | 1.82 |
| CornerTheMarket | 1 | 4 planets of one trait | net | 45 | 0.02 | 0.36 | 0.49 | 0.16 | 1.38 | 1.67 |
| MakeHistory | 1 | units in 2 systems with legendary/Mecatol/anomaly | rule | 292 | 0.06 | 0.52 | 0.45 | 0.03 | 1.50 | 1.61 |
| MakeHistory | 1 | units in 2 systems with legendary/Mecatol/anomaly | net | 30 | 0.13 | 0.77 | 0.20 | 0.03 | 1.30 | 1.55 |
| ImproveInfrastructure | 1 | structures on 3 planets outside home | rule | 292 | 0.00 | 0.01 | 0.12 | 0.87 | 2.12 | 2.41 |
| ImproveInfrastructure | 1 | structures on 3 planets outside home | net | 64 | 0.00 | 0.00 | 0.17 | 0.83 | 1.47 | 1.95 |
| DiversifyResearch | 1 | 2 techs in 2 colours | rule | 254 | 0.00 | 0.46 | 0.52 | 0.03 | 1.41 | 1.65 |
| DiversifyResearch | 1 | 2 techs in 2 colours | net | 30 | 0.00 | 0.80 | 0.20 | 0.00 | 1.07 | 1.23 |
| ErectAMonument | 1 | spend 8 resources | rule | 218 | 0.00 | 0.85 | 0.10 | 0.05 | 5.97 | 0.29 |
| ErectAMonument | 1 | spend 8 resources | net | 56 | 0.00 | 0.91 | 0.07 | 0.02 | 5.68 | 0.11 |
| SwayTheCouncil | 1 | spend 8 influence | rule | 178 | 0.00 | 0.76 | 0.15 | 0.10 | 5.89 | 0.43 |
| SwayTheCouncil | 1 | spend 8 influence | net | 34 | 0.00 | 0.71 | 0.09 | 0.21 | 5.94 | 0.69 |
| ExpandBorders | 1 | 6 non-home planets | rule | 163 | 0.00 | 0.14 | 0.83 | 0.03 | 2.48 | 2.78 |
| ExpandBorders | 1 | 6 non-home planets | net | 16 | 0.12 | 0.44 | 0.56 | 0.00 | 1.75 | 3.07 |
| BuildDefenses | 1 | 4 structures | rule | 163 | 0.00 | 0.01 | 0.29 | 0.70 | 1.85 | 2.12 |
| BuildDefenses | 1 | 4 structures | net | 38 | 0.00 | 0.00 | 0.29 | 0.71 | 1.50 | 1.84 |
| EngineerAMarvel | 1 | flagship or war sun on the board | rule | 161 | 0.00 | 0.90 | 0.07 | 0.02 | 1.00 | 0.99 |
| EngineerAMarvel | 1 | flagship or war sun on the board | net | 45 | 0.00 | 0.82 | 0.18 | 0.00 | 1.00 | 0.98 |
| LeadFromTheFront | 1 | spend 3 command tokens | rule | 111 | 0.00 | 0.60 | 0.33 | 0.06 | 2.30 | 0.60 |
| LeadFromTheFront | 1 | spend 3 command tokens | net | 65 | 0.00 | 0.78 | 0.20 | 0.02 | 2.02 | 0.31 |
| PatrolVastTerritories | 2 | units in 5 systems without planets | rule | 140 | 0.00 | 0.04 | 0.85 | 0.11 | 4.46 | 4.44 |
| PatrolVastTerritories | 2 | units in 5 systems without planets | net | 47 | 0.02 | 0.06 | 0.83 | 0.11 | 4.26 | 4.32 |
| ControlTheBorderlands | 2 | units in 5 edge systems | rule | 139 | 0.01 | 0.11 | 0.83 | 0.06 | 3.27 | 3.40 |
| ControlTheBorderlands | 2 | units in 5 edge systems | net | 38 | 0.00 | 0.13 | 0.79 | 0.08 | 3.00 | 3.79 |
| AchieveSupremacy | 2 | flagship/war sun in rival home or Mecatol | rule | 134 | 0.00 | 0.00 | 0.00 | 1.00 | 1.00 | 0.99 |
| AchieveSupremacy | 2 | flagship/war sun in rival home or Mecatol | net | 41 | 0.00 | 0.00 | 0.00 | 1.00 | 1.00 | 1.00 |
| ReclaimAncientMonuments | 2 | 3 planets with attachments | rule | 129 | 0.00 | 0.00 | 0.00 | 1.00 | 2.27 | 2.26 |
| ReclaimAncientMonuments | 2 | 3 planets with attachments | net | 27 | 0.00 | 0.00 | 0.00 | 1.00 | 1.63 | 1.67 |
| RuleDistantLands | 2 | planets in/next to 2 rival homes | rule | 126 | 0.00 | 0.00 | 0.00 | 1.00 | 1.81 | 1.76 |
| RuleDistantLands | 2 | planets in/next to 2 rival homes | net | 33 | 0.00 | 0.00 | 0.00 | 1.00 | 1.36 | 1.48 |
| MasterTheSciences | 2 | 2 techs in 4 colours | rule | 107 | 0.00 | 0.22 | 0.21 | 0.57 | 2.41 | 2.67 |
| MasterTheSciences | 2 | 2 techs in 4 colours | net | 33 | 0.00 | 0.09 | 0.42 | 0.48 | 1.94 | 2.34 |
| ConquerTheWeak | 2 | 1 rival home planet | rule | 101 | 0.00 | 0.05 | 0.16 | 0.79 | 1.00 | 1.00 |
| ConquerTheWeak | 2 | 1 rival home planet | net | 33 | 0.03 | 0.15 | 0.15 | 0.70 | 1.00 | 1.00 |
| CommandAnArmada | 2 | 8 non-fighter ships in 1 system | rule | 96 | 0.01 | 0.01 | 0.01 | 0.98 | 5.29 | 5.36 |
| CommandAnArmada | 2 | 8 non-fighter ships in 1 system | net | 25 | 0.00 | 0.00 | 0.00 | 1.00 | 5.16 | 5.48 |
| FormGalacticBrainTrust | 2 | 5 planets with tech specialties | rule | 93 | 0.00 | 0.00 | 0.33 | 0.67 | 3.15 | 3.12 |
| FormGalacticBrainTrust | 2 | 5 planets with tech specialties | net | 23 | 0.04 | 0.04 | 0.43 | 0.52 | 2.61 | 2.83 |
| ProtectTheBorder | 2 | structures on 5 planets outside home | rule | 92 | 0.00 | 0.00 | 0.00 | 1.00 | 3.27 | 3.61 |
| ProtectTheBorder | 2 | structures on 5 planets outside home | net | 13 | 0.00 | 0.08 | 0.08 | 0.85 | 1.69 | 2.31 |
| CentralizeGalacticTrade | 2 | spend 10 trade goods | rule | 87 | 0.00 | 0.01 | 0.01 | 0.98 | 8.32 | 8.59 |
| CentralizeGalacticTrade | 2 | spend 10 trade goods | net | 28 | 0.00 | 0.00 | 0.04 | 0.96 | 8.11 | 8.68 |
| HoldVastReserves | 2 | spend 6 inf + 6 res + 6 TG | rule | 82 | 0.00 | 0.02 | 0.07 | 0.90 | 5.29 | 5.09 |
| HoldVastReserves | 2 | spend 6 inf + 6 res + 6 TG | net | 19 | 0.00 | 0.00 | 0.11 | 0.89 | 4.21 | 4.68 |
| UnifyTheColonies | 2 | 6 planets of one trait | rule | 79 | 0.00 | 0.03 | 0.47 | 0.51 | 3.19 | 3.30 |
| UnifyTheColonies | 2 | 6 planets of one trait | net | 16 | 0.00 | 0.19 | 0.31 | 0.50 | 2.25 | 2.50 |
| ManipulateGalacticLaw | 2 | spend 16 influence | rule | 76 | 0.00 | 0.24 | 0.14 | 0.62 | 12.37 | 3.64 |
| ManipulateGalacticLaw | 2 | spend 16 influence | net | 7 | 0.00 | 0.29 | 0.29 | 0.43 | 3.14 | 2.29 |
| SubdueTheGalaxy | 2 | 11 non-home planets | rule | 75 | 0.00 | 0.05 | 0.72 | 0.23 | 5.01 | 4.95 |
| SubdueTheGalaxy | 2 | 11 non-home planets | net | 14 | 0.07 | 0.36 | 0.57 | 0.07 | 2.57 | 3.36 |
| GalvanizeThePeople | 2 | spend 6 command tokens | rule | 72 | 0.00 | 0.12 | 0.24 | 0.64 | 4.60 | 2.74 |
| GalvanizeThePeople | 2 | spend 6 command tokens | net | 15 | 0.00 | 0.13 | 0.73 | 0.13 | 3.67 | 1.80 |
| FoundAGoldenAge | 2 | spend 16 resources | rule | 72 | 0.00 | 0.29 | 0.22 | 0.49 | 11.90 | 2.90 |
| FoundAGoldenAge | 2 | spend 16 resources | net | 13 | 0.00 | 0.46 | 0.15 | 0.38 | 7.69 | 1.62 |
| ConstructMassiveCities | 2 | 7 structures | rule | 71 | 0.00 | 0.01 | 0.01 | 0.97 | 3.44 | 3.86 |
| ConstructMassiveCities | 2 | 7 structures | net | 10 | 0.00 | 0.00 | 0.10 | 0.90 | 2.30 | 3.10 |
| RevolutionizeWarfare | 2 | 3 unit upgrades | rule | 65 | 0.00 | 0.14 | 0.34 | 0.52 | 2.20 | 2.57 |
| RevolutionizeWarfare | 2 | 3 unit upgrades | net | 15 | 0.00 | 0.00 | 0.67 | 0.33 | 2.00 | 2.33 |
| BecomeALegend | 2 | units in 4 such systems | rule | 59 | 0.03 | 0.20 | 0.78 | 0.02 | 2.93 | 3.02 |
| BecomeALegend | 2 | units in 4 such systems | net | 11 | 0.00 | 0.27 | 0.64 | 0.09 | 1.73 | 2.36 |

#### Unmet objective-instances by round (share per class)

| round | side | unmet objective-instances per seat | aP | a (incl. aP) | b | c |
|---|---|---|---|---|---|---|
| 1 | rule | 2.53 | 0.03 | 0.06 | 0.36 | 0.58 |
| 1 | net | 2.53 | 0.06 | 0.11 | 0.33 | 0.56 |
| 2 | rule | 2.75 | 0.02 | 0.31 | 0.37 | 0.32 |
| 2 | net | 2.33 | 0.03 | 0.36 | 0.30 | 0.35 |
| 3 | rule | 2.79 | 0.00 | 0.27 | 0.42 | 0.30 |
| 3 | net | 2.09 | 0.01 | 0.32 | 0.35 | 0.34 |
| 4 | rule | 2.90 | 0.01 | 0.26 | 0.42 | 0.31 |
| 4 | net | 1.95 | 0.02 | 0.37 | 0.31 | 0.32 |
| 5 | rule | 3.30 | 0.01 | 0.20 | 0.36 | 0.44 |
| 5 | net | 2.06 | 0.02 | 0.26 | 0.31 | 0.44 |
| 6 | rule | 3.61 | 0.01 | 0.16 | 0.33 | 0.51 |
| 6 | net | 2.35 | 0.01 | 0.20 | 0.29 | 0.51 |
| 7 | rule | 4.25 | 0.00 | 0.12 | 0.32 | 0.56 |
| 7 | net | 2.84 | 0.03 | 0.15 | 0.31 | 0.55 |
| 8 | rule | 4.96 | 0.01 | 0.10 | 0.30 | 0.61 |
| 8 | net | 3.12 | 0.03 | 0.09 | 0.25 | 0.65 |

#### Status phases with NO public objective met (the VP that is actually lost: one public per status phase), best class of that seat's open objectives

| round | side | seat-status phases | share with nothing met | best aP | best a (incl aP) | best b | best c | no open objective | VP/seat-round recoverable (a) | (a+b) |
|---|---|---|---|---|---|---|---|---|---|---|
| 1 | rule | 450 | 0.88 | 0.08 | 0.15 | 0.68 | 0.17 | 0.00 | 0.13 | 0.73 |
| 1 | net | 150 | 0.91 | 0.14 | 0.26 | 0.59 | 0.15 | 0.00 | 0.24 | 0.77 |
| 2 | rule | 450 | 0.78 | 0.07 | 0.65 | 0.32 | 0.03 | 0.00 | 0.50 | 0.75 |
| 2 | net | 150 | 0.46 | 0.09 | 0.71 | 0.23 | 0.06 | 0.00 | 0.33 | 0.43 |
| 3 | rule | 450 | 0.47 | 0.01 | 0.64 | 0.34 | 0.01 | 0.00 | 0.30 | 0.46 |
| 3 | net | 150 | 0.29 | 0.00 | 0.59 | 0.32 | 0.09 | 0.00 | 0.17 | 0.27 |
| 4 | rule | 450 | 0.40 | 0.02 | 0.62 | 0.37 | 0.01 | 0.00 | 0.25 | 0.40 |
| 4 | net | 150 | 0.22 | 0.03 | 0.61 | 0.24 | 0.15 | 0.00 | 0.13 | 0.19 |
| 5 | rule | 450 | 0.44 | 0.02 | 0.55 | 0.41 | 0.04 | 0.00 | 0.27 | 0.51 |
| 5 | net | 150 | 0.24 | 0.06 | 0.53 | 0.25 | 0.22 | 0.00 | 0.13 | 0.21 |
| 6 | rule | 369 | 0.50 | 0.03 | 0.47 | 0.43 | 0.09 | 0.00 | 0.30 | 0.63 |
| 6 | net | 123 | 0.33 | 0.05 | 0.42 | 0.40 | 0.17 | 0.00 | 0.19 | 0.41 |
| 7 | rule | 204 | 0.56 | 0.02 | 0.40 | 0.50 | 0.10 | 0.00 | 0.30 | 0.78 |
| 7 | net | 68 | 0.26 | 0.06 | 0.28 | 0.67 | 0.06 | 0.00 | 0.15 | 0.49 |
| 8 | rule | 72 | 0.68 | 0.04 | 0.41 | 0.49 | 0.10 | 0.00 | 0.46 | 1.08 |
| 8 | net | 24 | 0.29 | 0.00 | 0.29 | 0.43 | 0.29 | 0.00 | 0.12 | 0.38 |
| 3+ | rule | 1995 | 0.47 | 0.02 | 0.54 | 0.41 | 0.05 | 0.00 | 0.29 | 0.54 |
| 3+ | net | 665 | 0.27 | 0.03 | 0.50 | 0.35 | 0.15 | 0.00 | 0.15 | 0.29 |

#### Status phases with nothing met, rounds 3+: which fix of kind (a) was available (multi-label share of those phases)

| fix kind | rule | net |
|---|---|---|
| (none) | 0.46 | 0.51 |
| activations (move/expand) | 0.28 | 0.27 |
| keep the spend (bought objective affordable at action start) | 0.19 | 0.20 |
| research (Technology primary/secondary) | 0.13 | 0.10 |
| build the flagship | 0.06 | 0.06 |
| gather/build a fleet | 0.02 | 0.01 |
| structures (Construction) | 0.00 | 0.01 |

rule: activations needed when a move fix exists: mean 1.33 (n=305); objectives closable (a) in those phases: ErectAMonument 62, IntimidateCouncil 62, DevelopWeaponry 57, MakeHistory 55, DiversifyResearch 53, EngineerAMarvel 52, SwayTheCouncil 51, PopulateTheOuterRim 49, ExploreDeepSpace 40, AmassWealth 27

net: activations needed when a move fix exists: mean 1.41 (n=54); objectives closable (a) in those phases: PopulateTheOuterRim 15, LeadFromTheFront 13, DevelopWeaponry 12, EngineerAMarvel 10, ErectAMonument 10, DiversifyResearch 7, FoundResearchOutposts 7, ExploreDeepSpace 7, AmassWealth 6, IntimidateCouncil 5

#### What the seat had (mean, rounds 3+): action start / pass

| side | tactic | fleet | strat | ready_res | ready_inf | own_res | own_inf | tg | ships | max_fleet | docks | techs | planets |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| rule | 2.1 / 1.0 | 3.4 / 3.5 | 1.6 / 0.9 | 13.8 / 3.0 | 12.2 / 2.8 | 13.8 / 14.2 | 12.2 / 12.5 | 1.6 / 1.8 | 5.1 / 5.4 | 2.6 / 2.7 | 1.6 / 1.7 | 3.9 / 4.6 | 7.6 / 7.9 |
| net | 2.2 / 0.7 | 3.1 / 3.3 | 1.7 / 1.3 | 16.7 / 4.1 | 16.3 / 4.6 | 16.7 / 18.3 | 16.3 / 18.0 | 1.9 / 2.7 | 5.2 / 5.7 | 2.2 / 2.4 | 1.3 / 1.5 | 6.6 / 7.2 | 9.7 / 10.8 |

#### Imperial point per round

| round | side of holder | rounds | point scored | holder on Mecatol at action start | Mecatol held by another seat | Mecatol empty | missed: a (reachable + beats defence this round) | missed: b (<= 2 tiles) | missed: c | mean tiles to Mecatol (missed) | Mecatol controller drafted after Imperial was gone |
|---|---|---|---|---|---|---|---|---|---|---|---|
| 1 | rule | 37 | 0.00 | 0.00 | 0.00 | 1.00 | 0.00 | 0.00 | 1.00 | 3.0 | 0/0 |
| 1 | net | 113 | 0.00 | 0.00 | 0.00 | 1.00 | 0.00 | 0.00 | 1.00 | 3.0 | 0/0 |
| 2 | rule | 131 | 0.24 | 0.02 | 0.00 | 0.98 | 0.98 | 0.01 | 0.01 | 1.7 | 0/0 |
| 2 | net | 19 | 0.16 | 0.05 | 0.00 | 0.95 | 0.62 | 0.38 | 0.00 | 2.0 | 0/0 |
| 3 | rule | 92 | 0.20 | 0.20 | 0.46 | 0.35 | 0.46 | 0.41 | 0.14 | 1.6 | 39/42 |
| 3 | net | 58 | 0.60 | 0.47 | 0.34 | 0.19 | 0.70 | 0.26 | 0.04 | 1.1 | 20/20 |
| 4 | rule | 106 | 0.13 | 0.18 | 0.78 | 0.04 | 0.22 | 0.58 | 0.21 | 1.8 | 80/83 |
| 4 | net | 44 | 0.73 | 0.66 | 0.34 | 0.00 | 0.75 | 0.25 | 0.00 | 1.0 | 14/15 |
| 5 | rule | 91 | 0.19 | 0.24 | 0.76 | 0.00 | 0.31 | 0.51 | 0.18 | 1.8 | 65/69 |
| 5 | net | 59 | 0.63 | 0.64 | 0.36 | 0.00 | 0.59 | 0.41 | 0.00 | 1.2 | 21/21 |
| 6 | rule | 67 | 0.25 | 0.22 | 0.78 | 0.00 | 0.30 | 0.52 | 0.18 | 1.8 | 50/52 |
| 6 | net | 56 | 0.61 | 0.59 | 0.41 | 0.00 | 0.55 | 0.41 | 0.05 | 1.5 | 23/23 |
| 7 | rule | 40 | 0.20 | 0.17 | 0.82 | 0.00 | 0.47 | 0.22 | 0.31 | 1.9 | 32/33 |
| 7 | net | 28 | 0.50 | 0.50 | 0.50 | 0.00 | 0.57 | 0.43 | 0.00 | 1.1 | 14/14 |
| 8 | rule | 13 | 0.00 | 0.08 | 0.92 | 0.00 | 0.46 | 0.23 | 0.31 | 1.9 | 10/12 |
| 8 | net | 11 | 0.55 | 0.36 | 0.64 | 0.00 | 0.20 | 0.60 | 0.20 | 1.8 | 7/7 |

#### Mecatol controller at the strategy phase (share of games) and changes of hand

| round | net | rule | none |
|---|---|---|---|
| 1 | 0.00 | 0.00 | 1.00 |
| 2 | 0.01 | 0.02 | 0.97 |
| 3 | 0.31 | 0.41 | 0.29 |
| 4 | 0.53 | 0.44 | 0.03 |
| 5 | 0.61 | 0.39 | 0.00 |
| 6 | 0.63 | 0.37 | 0.00 |
| 7 | 0.53 | 0.47 | 0.00 |
| 8 | 0.40 | 0.60 | 0.00 |
| 9 | 0.22 | 0.78 | 0.00 |

changes of hand between drafts: net->rule: 32, rule->net: 60, rule->rule: 51

