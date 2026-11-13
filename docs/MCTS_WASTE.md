# Waste: command tokens spent for nothing (lane core-mcts-waste-1)

User request (2026-11-13): hard-code negative punishments into the tree search for spends that obviously yield nothing (activating
a system and not moving or shooting, following a secondary without using it, Diplomacy with nothing to spend). Branch
`core-mcts-waste-1` from `core-mcts-diversity-1`. Code: `crates/ti4-mcts/src/waste.rs` (detectors, pruning, penalty, meter),
`waste_tests.rs`; hooks: `Config::waste`, the candidate lists in `agent.rs` (root) and `search.rs` (`play_on`), `Node::waste` and the
backup in `search.rs`, the seat keys `waste=` / `wpen=` in `seats.rs`, `mcts_tables --waste-trace` and `Position::core()`. All default
off; BOT_VERSION unchanged. Tools: `tools/mcts/waste/run.sh` (bench row with the meter), `analyze.py` (the tables below).

## 1. The waste meter (phase 1, measured)

Source: the 960-seed bench, seeds 1,000,000-1,000,959, place (i/24)%4, te cards, `--no-support-trade`, rule bots v7 with
`leadership_multi` ON, net seat te-s3 64/16 m 8 Gumbel 0 `lead=product`, replayed with the read-only meter `--waste-trace` (row
`base`: 58.5 % win +-3.1, 8.58 VP, 9.4 s/game on the loaded box). Every seat's every token spend is logged with what it yielded:

* **activation** (tactical action, and Thunder's Edge Warfare's free one): moves, units produced, combat dice, planets, structures,
  points; **dead** = after the action the board (every unit, every planet's control), the actor's points, goods, commodities, cards,
  technologies and fragments are exactly as before and no combat die was rolled. Also logged: the hard filter's reasons for the
  chosen system and the new live reasons (section 2), how many of the question's options were dead, whether the other seats had all
  passed.
* **follow** (secondary) and **primary**: the card's own yield (Leadership tokens, Diplomacy planets readied, Politics cards, Construction
  structures, Trade commodities/goods, Warfare units, Technology techs, Imperial secrets/points); Diplomacy's readied planets are
  followed to the end of the action phase (spent = exhausted again).
* component actions: the only token-costing one in scope is Sol's Orbital Drop (always places 2 infantry: never dead).

Meter versions: the table below is the first meter (row `base`). The final meter (row `base2`, the same 960 games replayed by the
final binary: all 960 games identical, so replay is exact) counts more systems as live (an anomaly with a ship within three steps,
the action cards, see section 2) and ends an activation at Thunder's Edge Warfare's redistribution: dead activations net 3.32 (rule
1.12), of them provably dead 1.70 (rule 0.41), "every system dead" 0.006, random pick of a provably dead system 12.6 % vs the net's
6.2 % (rule 0.1 %). The bench rows of section 3 use the final meter.

Per seat-game (net = 960 seat-games, rule = 2,880), first meter:

| | net (te-s3 64/16) | rule bot v7 |
|---|---|---|
| activations | 23.2 | 21.5 |
| **dead activations** | **3.29 (14.2 %)** | **0.98 (4.5 %)** |
| of them provably dead from the position (no live reason) | 2.32 | 0.57 |
| dead with EVERY system dead (the tactical action itself only stalled) | 0.74 | 0.006 |
| dead after all other seats had passed (no stall value at all) | 0.77 | 0.04 |
| random legal choice (among the hard filter's candidates) would pick a provably dead system | 17.5 % | 4.1 % |
| the seat picked a provably dead system (when a live one existed) | **8.45 %** | 0.23 % |
| token-paid follows that yielded nothing (Imperial swaps excluded) | 0.05 | 0.36 |
| Imperial follows that drew and returned a secret at the limit (a swap) | 0.14 | 1.93 |
| Diplomacy follows whose readied planets were never spent in the round | 0.71 (37 % of its follows) | 0.44 (32 %) |
| **all dead spends** (incl. Imperial swaps and unspent Diplomacy) | **4.20** | **3.68** |

Dead activations by round (share): net 15.6 / 18.7 / 15.3 / 12.5 / 11.8 / 11.9 % (rounds 1-6+), rule 0.1 / 0.3 / 9.1 / 7.6 / 5.8 /
4.4 %. With a token worth about 1.1-1.3 win-share points (docs/MCTS_TOKEN_BOOST.md), the net's 2.3 extra dead activations per game
over the rule bot are worth a few points of win share if each became a useful action (or a later pass).

**Is it hard for the net?** Yes, in part: the net picks a provably dead system at half the random rate (8.5 % vs 17.5 %), the rule bot
almost never (0.2 %). The net also takes the tactical action when no system has any live reason (0.74 per game, the rule bot 0.006),
and keeps acting after everybody else passed. The value net sees only the position, not that a token was just thrown away; the
search's own continuation (the rule bot plays the rest of the action) shows nothing either, so nothing below the root tells the
search the option was empty.

Top dead scenarios of the NET seat (per seat-game, share of its 4.20 dead spends; example = seed, round, seat, system):

| scenario | /game | share | example |
|---|---|---|---|
| activation, a unit could move in, nothing moved | 1.27 + 0.22 (others all passed) | 35.5 % | 1000002 r2 seat 0 Perimeter |
| **activation of a system in PDS range with no enemy ship (provably dead)** | 0.97 + 0.38 (all passed) | 32.1 % | 1000001 r5 seat 0 Cormund |
| Diplomacy follow, readied planets never spent | 0.71 | 17.0 % | 1000000 r2 seat 0 |
| activation with no reason at all, every system dead (a stall) | 0.11 + 0.12 (all passed) | 5.5 % | 1000001 r1 seat 0 HopesEnd |
| Imperial follow at the secret limit (draw and return: a swap) | 0.14 | 3.3 % | 1000001 r4 seat 0 |
| activation of a dock system with no money (provably dead) | 0.04 + 0.015 (with PDS) | 1.4 % | 1000016 r1 seat 0 ArcPrime (Letnev home) |
| activation, units there could act, nothing done | 0.03 | 0.8 % | 1000035 r1 seat 1 Xxcha home |
| activation of Mecatol with movers and a shot available, nothing done | 0.02 | 0.6 % | 1000148 r7 seat 2 Mecatol Rex |
| no reason, a live system existed | 0.03 | 0.8 % | 1000054 r4 seat 2 Vorhal |

Rule bot (3.68 per seat-game): Imperial follows at the secret limit 1.93 (52 %: it follows Imperial 98 % of the time), activation with
movers but nothing moved 0.65, Diplomacy unspent 0.44, a no-reason activation when a live one existed 0.14, Politics follows that
left the hand unchanged 0.13, Construction follows that placed nothing 0.13 (it follows 19 of the 47 statically dead Construction
questions), Warfare follows that produced nothing 0.04.

Secondaries are mostly already safe: the engine asks a follower only when the secondary can do something
(`strategy::can_do_something`: Technology unaffordable, Diplomacy without an exhausted planet, Trade at the commodity limit, Warfare
without production capacity at home, Imperial with every secret scored are never asked). The net follows Warfare in 3 of 305 questions
where its home production had no money, Construction in 2 of 62 questions with no legal structure: the net's secondary waste is
small (0.05 dead token follows per game, plus Imperial swaps 0.14 and unspent Diplomacy 0.71).

### The existing hard filter (docs/MCTS_BOT_PLAN.md 2.5, `ti4_mcts_features::filter`)

It keeps a system when (1) MOVE: `Seen::movable_into` lists a unit of mine that can move there; (2) PRODUCE: a unit of mine with
PRODUCTION stands there; (3) SHOOT: my SPACE CANNON stands there or my DEEP SPACE CANNON next door; else, when nothing survives, every
option stays. What it misses (measured above): PRODUCE without anything to pay with (a dock and 0 resources: 0.06 per game), SHOOT
without a target (no enemy ship in the system: the biggest single provable waste, 1.35 per game for the net, every PDS around home keeps
its neighbours "live"), the tactical action as such when every system is dead (0.74), and it says nothing about moves that are possible
but not made. What it wrongly drops: options whose use needs no move (my ground forces already in the space area with a planet to land
on, an enemy unit next to mine, Dark Energy Tap exploration, an action card of the hand the activation enables: Harness Energy in an
anomaly, Upgrade with a cruiser there, Rally with enemy ships); and its reach is not exact: in 6 rule-bot games 40 of 5,584 options it
dropped were used by the rule bot (a carrier into a nebula, a dreadnought out of a home system), so about 0.7 % of its drops are real
moves (an engine reach gap, reported here, not fixed).

## 2. Detectors, pruning and penalty (phase 2)

Seat keys: `waste=prune|pen|both|off` (default off), `wpen=<win share>` (default 0.02 when the mode asks for a penalty). Both act at
the OWN seat only (the root's actor): the opponents' nodes keep their real policy (memory rule: new searched decisions branch only at
the own seat). Counters per game in the result line `waste_ctr` (per seat: own `Activate` questions seen `act_q`, options dropped
`act_pruned`, questions left with one candidate `act_forced`, own action menus `menu_q` and tactical actions dropped `menu_pruned`,
follow questions `fol_q` and follows dropped `fol_pruned`, real-game questions changed `root_pruned`, penalised nodes `pen_act`,
`pen_fol`).

### 2a. Hard filters (provably dead from the position)

`waste::live_reasons(seen, me, system)`: a system the hard filter keeps stays a candidate only with a LIVE reason:

| reason | live when | rule justification |
|---|---|---|
| MOVE | `Seen::movable_into` lists a unit of mine (as the hard filter), or the system is an anomaly with a ship of mine within three steps (board adjacency and printed wormholes) | movement (89.2); the anomaly clause covers the reach gap found by the tests (a carrier moved into a nebula the reach did not list) |
| PRODUCE | a unit of mine with PRODUCTION stands there AND I can pay at least 1 resource (`available_spend`, planets + trade goods + faction terms) or own Sarween Tools | production (68): the cheapest purchase costs 1 (two fighters / two infantry); Sarween makes a cost-1 purchase free |
| SHOOT | my SPACE CANNON there or DEEP SPACE CANNON next door AND an enemy ship in the system | space cannon offense (77.3: the active player's PDS fires only at other players' ships in the active system) |
| INVADE | my units are there AND (an enemy unit is there, or my ground forces in the space area and a planet I do not control, or my ships and Dark Energy Tap) | invasion (bombardment, landing: 49) and combat need no movement; Dark Energy Tap explores a frontier token where my ships are |
| CARD | I hold Harness Energy and the system is an anomaly, Upgrade and my cruiser is there, or Rally and an enemy ship is there | the three action cards whose window is "after you activate a system" and that do something by themselves (Flank Speed, Lost Star Chart, Nav Suite, Solar Flare, In the Silence of Space only help a move, which MOVE covers) |

Pruning (`waste::candidates`) keeps the hard filter's candidates that have a live reason; nothing is added (a pilot that also put back
options the hard filter drops, e.g. INVADE, grew the in-tree lists by more than it removed); when none is live the hard filter's list
stays. The other kinds:

* **Menu**: the tactical action is dropped when no system without my command token has a live reason (`any_live_activation`), only
  when another option stays (pass, a strategic action, a component action). A tactical action with every system dead only stalls, at
  the price of a token.
* **Secondary**: a token-paid follow (`Strategy(Follow{costs_token})`) is dropped (the decline always stays) when
  `waste::follow_dead`: Construction with no planet where a PDS or a space dock is allowed (plastic left, 79.2 structure limits,
  demilitarised planets) ; Warfare's home production (te secondary: "use PRODUCTION in your home system") with less than 1 resource and
  no Sarween; Diplomacy whose exhausted planets are all worth 0 (resources + influence). Everything else the engine already refuses
  to ask (`strategy::can_do_something`: Technology unaffordable at 4 resources, Diplomacy without an exhausted planet, Trade at the
  commodity limit, Warfare without production capacity, Imperial with every secret scored). Politics (two action cards) and Imperial
  below the limit always yield; Imperial at the secret limit is a swap (draw, then return one: a choice, not provably dead).
* Not pruned: `Construct` (every placement places a structure), `Move` (a move always changes the board), component actions (none
  in scope costs a token for nothing: Orbital Drop always places two infantry). Hidden information is never used: the detectors read
  the public board, the seat's own resources, technologies and hand.

### 2b. Penalty (dead after the fact)

When the own seat activates a system (or pays a token for a follow) inside the tree, the node of that edge records a snapshot
(`Track`); the track is carried down the tree while the action is still on, and at the first node where it is over (a turn question,
Thunder's Edge Warfare's redistribution or a follower's question for an activation, another phase or round) the snapshot is compared:
the activation was dead when the board (every unit, control), the seat's points, goods, commodities, cards, technologies, fragments
are as before and no token was gained; a chance node on the way (dice) ends the track without a penalty. That node gets `pen = wpen`;
every value backed up through it moves `wpen` of the own seat's win share to the other seats (the vector keeps its sum). The search's
continuation (the rule bot plays the delegated rest of the action) is what shows "nothing happened", so this catches the dead
activations with a live reason: movers that did not move.

Not done: Diplomacy's readied planets unspent at the end of the round (0.71 per game for the net) need a horizon to the end of the
action phase that a 64-simulation tree rarely reaches.

### Tests (`crates/ti4-mcts/src/waste_tests.rs`, real positions of rule-bot games)

* `a_dead_activation_changes_nothing_and_a_useful_one_is_never_dead`: every option of every activation question in 6 games is
  played out by the rule bot: every option the detector drops beyond the hard filter (73) changes nothing; 2,633 useful options;
  the hard filter's own drops that the rule bot used: 40 of 5,584 (the reach gap, reported).
* `a_useful_real_activation_was_live`: every activation the rule bot made that changed something had a live reason.
* `a_dead_follow_yields_nothing_and_the_decline_stays`: a follow called dead yields nothing when played; the decline is always kept;
  another seat's question is never pruned.
* `the_menu_drops_the_tactical_action_only_when_every_activation_is_dead`.
* `the_penalty_keeps_the_sum_and_marks_a_dead_activation`: the shift keeps the sum, a dead activation is penalised, a live one not,
  another seat's action is never tracked.

## 3. Bench (phase 3)

Same 960 paired seeds and conditions as section 1 (te cards, Support knob on, rule bots v7 with `leadership_multi` on, net seat te-s3
64/16 m 8 Gumbel 0 `lead=product`), the flags on the net seat only, the meter on in every row. Paired differences are against the
`base` row (same binary family, flags off). P(improve) = normal approximation of the paired mean. Rows in
`/root/deploytmp/waste/results/*.jsonl`. One `prune` game failed in the engine (seed 1,000,790: `TurnGap(ReplayDiverged)` at a rule
bot's capacity removal), dropped from its pairs.

| row | win % (95 %) | VP | d win vs base (SE) | P(improve) | d VP (SE) | P(improve) | s/game | dead activations /game | provably dead /game | dead token follows /game |
|---|---|---|---|---|---|---|---|---|---|---|
| base (flags off; base2 = the same games, final meter) | 58.5 (+-3.1) | 8.58 | | | | | 9.4 / 6.4 | 3.32 | 1.70 | 0.05 (+0.14 Imperial swaps) |
| prune | 58.8 (+-3.1) | 8.71 | +0.3 (1.9) | 57 % | +0.13 (0.07) | 97 % | 6.5 | 2.98 | 0.36 | 0.06 (+0.14) |
| pen 0.02 | 60.6 (+-3.1) | 8.76 | +2.1 (2.0) | 85 % | +0.18 (0.08) | 99 % | 7.9 | 1.15 | 1.15 | 0.01 (+0.03) |
| pen 0.05 | 62.6 (+-3.1) | 8.76 | +4.1 (2.0) | 98 % | +0.18 (0.09) | 98 % | 6.4 | 0.55 | 0.79 | 0.02 (+0.03) |
| **both (prune + pen 0.02)** | **62.2 (+-3.1)** | **8.81** | **+3.6 (2.1)** | **96 %** | **+0.23 (0.08)** | **100 %** | 6.7 | **0.99** | 0.21 | 0.01 (+0.04) |

both vs pen: +1.6 win (SE 1.9, P 79 %), +0.05 VP; both vs prune: +3.3 win (SE 2.0, P 95 %), +0.10 VP; pen 0.05 vs pen 0.02:
+2.0 win (SE 2.0, P 84 %), +0.00 VP (the stronger penalty halves the dead activations again, 1.15 -> 0.55, and takes about 1 tactical
action a game less). `both` with `wpen=0.05` was not run (box time): the next row to try.

What each part does (meter, net seat, per game):

* **prune** removes the provable waste (provably dead activations 1.70 -> 0.36; the rest are the passed-through questions where
  nothing was live) but the net substitutes another empty activation: "a unit could move in, nothing moved" rises 1.95 -> 2.52, so
  dead activations only fall 3.32 -> 2.98. The searches are smaller (about 1.7 own `Activate` candidates fewer per question, 4.5
  questions a game left with one candidate) and the games faster.
* **pen** is what changes behaviour: the search sees, through the rule bot's continuation, that the action did nothing and the
  node loses 0.02; dead activations 3.32 -> 1.15, "moved nothing" 1.95 -> 0.47, the net takes about 0.3 fewer tactical actions a
  game. It also cuts the paid follows that yielded nothing (0.05 -> 0.01) and the Imperial swaps (0.14 -> 0.03).
* **both** combines them: dead activations 0.99 per game (from 3.32: -70 %, below the rule bot's 1.12), 0.21 provably dead.
  The remaining net waste is mostly Diplomacy's unspent readied planets (0.65 per game, not addressed) and activations with movers
  that did not move (0.72).
* The menu prune almost never fires (0.1 per game): with the extra live reasons (an anomaly with a ship within three steps) a
  completely dead map is rare, and the penalty removes the stalls anyway.
* Speed: the rows ran on a box at load 13-18 (other lanes), so seconds per game compare only roughly; the detectors cost no
  measurable time (base2, flags off, ran at 6.4 s/game in the same queue as prune 6.5, pen 7.9, both 6.7).

Game length is unchanged (7.0 rounds in every row).

**Recommendation: adopt `waste=both` for the net seat** (`wpen=0.02`: +3.6 points of win share, +0.23 VP, P(improve) 96 % / 100 %;
`pen` at 0.05 is as good, +4.1 / +0.18, so the penalty can go to 0.03-0.05; run `waste=both,wpen=0.05` to choose; cheap, own seat
only). Solo bench (docs/MCTS_SOLO.md, `dummy(...)` seats): not run, the solo line is not merged into this branch. Feature data: the flags change the searched policy targets (fewer dead activations in the improved policy),
which is what the user wants the net to learn; turn them on in the generator when adopting.
