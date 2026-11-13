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

Per seat-game (net = 960 seat-games, rule = 2,880):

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
