# Reach cache: making the all-seats reach features (v4 lite, v5 full) affordable

Branch `core-mcts-reachcache-1` (from `core-mcts-reach-1`, `docs/MCTS_REACH_FEATURES.md`). Question (Felix 2026-11-14): how much of the reach cost is redundant, and what is the cheapest correct cache?
Not pushed, no net trained, everything default off; flag off is byte-identical (6 of 6 tables of `b960-ck7.jsonl`: vp, z, round, counts equal).

## 1. Verdict

| | per encode | per search step (1.4 ms) | notes |
|---|---:|---:|---|
| v3 (today) | 169 us | | |
| v4 lite, no cache | +60 us (+35 %) | +4.3 % | |
| **v4 lite, cache** | **+13 us (+7.7 %)** | **+0.9 %** | |
| v5 full, no cache | +231 us (+137 %) | +16.5 % | already under +20 % |
| **v5 full, cache** | **+61 us (+36 %)** | **+4.4 %** | hit rate 76 % |

(Paired in one search run: `TI4_REACH_COST=3,4,4c,5,5c`, 4 ck7 tables at 64/16, 20,000 evaluations, CPU time of each encoder on a fresh `Seen`; the box load cancels. "Step" = CPU per evaluation of the unmodified search: 1.37-1.40 ms, so the v3 encode is about 12 % of a step.)

**v5 is viable: +4.4 % per search step with the cache (target was <= +20 %), and +16.5 % even without it.** The earlier estimate (+40 %) assumed the encode is a quarter of a step; it is a eighth. No subset of columns is needed. If the cache is not wanted, v5 without it still fits the target.
Remaining cost with the cache is the 24 % of lookups that miss (they pay the full table, 231 us x 0.24 = 55 us) plus about 6 us for the reach facts; a finer key could save at most half of that (section 3).

## 2. Profile (release, 8,924 mid-game positions of 6 rule-bot games, fresh `Seen` each; `mcts_reach_profile`)
| part | us |
|---|---:|
| encode v3 / v4 lite / v5 full | 139-142 / 176-179 / 326-332 |
| `SeatReach::new` of the 3 rivals | 9 (the old note said 20 us each: wrong) |
| `SeatFleet::new` of the 3 rivals | 6 |
| `movable_each`, 4 seats, 4 homes + Mecatol | 22.5 |
| `movable_each`, 4 seats, all 64 systems | 176.5 (about 2.8 us per seat and destination: the route search) |
| unit scan + margins + columns of the frame (no reach) | 7 |
| `ReachFacts` (the cache key) | 2.8 |

So the cost is the route search of `movable_each`; building the rules and fleets is 16 us in total, the arithmetic around it 7 us. Allocation does not show.

## 3. Redundancy in a real search (ck7, 64/16, 2 games, 10,670 evaluations, 168 searches; `TI4_REACH_LOG`, analysis scripts not kept)
Upper bound = a seat's reach table (the engine's output) equal to one seen earlier. Keys: what a cache can actually see.
| | all | Activate | Draft | Menu | Closing | Secondary | Move |
|---|---:|---:|---:|---:|---:|---:|---:|
| share of evaluations | 100 % | 9 % | 10 % | 29 % | 17 % | 12 % | 12 % |
| table equals the parent's, per seat | 91-97 % | 100 % | 80-92 % | 97-100 % | 89-98 % | 97-99 % | 70-89 % |
| table equals ANY earlier one of the search (upper bound) | 95-97 % | 100 % | 96-97 % | 96-97 % | 93-97 % | 95 % | 87-95 % |
| key (per seat) equals an earlier one of the search | 76 % | 100 % | 92 % | 83 % | 69 % | 59 % | 45 % |
| key equals the parent's | 67 % | 99 % | 77 % | 79 % | 62 % | 53 % | 13 % |
| earlier search only (previous root) | +1-2 % | | | | | | |
Real run with the cache (4 games, 92,772 seat lookups x 2 variants): 76.2 % hits. A parent-only (per-fork inheritance) cache would hit 67 %, the hash cache 76 %, the ceiling is 95-97 %.
What stops the last 20 points: the key has to be sound for rules it does not understand, so it keeps (a) the own units exactly, (b) the unit KINDS of every owner per system (Mentak's Corsair and the Ghosts' flagship read kinds), (c) flags, planets (control, structures, which seats have ground forces), (d) the faction marks and the technologies, relics, breakthroughs, (e) round, the active system only where a rule reads it. A change in any of them forces a recompute even if the table would come out equal. The cross-search gain is small because a root's tree is almost disjoint from the next root's (units move between roots).

## 4. Design
Two cache layers were considered:
* **(i) per-fork inheritance** (`Rc<SeatReach>` copy-on-write in `Position::fork`, dirty flags set by the mutators). Not built: it hits 67 % against the hash cache's 76 %, needs a dirty flag in every one of the engine's mutators (board, players, marks, tokens, status resets, hooks that read any of them), and any missed mutator is a silent wrong answer. The value key needs no mutator knowledge.
* **(ii) a bounded hash-keyed cache of the per-seat reach TABLES** (built). `crates/ti4-mcts-features/src/reach_cache.rs`; the key is `ReachFacts` (`ti4_engine_core::seen::reach_sig`, `Seen::reach_facts`):
  a 64-bit digest of the board AS THAT SEAT'S MOVEMENT READS IT, plus an exact snapshot (`==`-compared on a hit) of everything else the movement rules read. The table is `Vec<ReachCell>` per destination: ships that can move in, their hits and hit points (accumulated in the engine's order), cargo, origin slots: the output of `Seen::movable_each` and nothing of the state around it (the garrison, the margins, the ground forces are read from the live state, so they are never stale). Cached per seat, per layout (the frame's systems and asked destinations) and variant (lite/full), bounded at 8,192 entries (cleared when full), per thread. Memory: 2 KB per full table + about 1 KB of facts, so about 25 MB per thread at the cap (lite: 0.2 KB tables).
  Hits 76 % at 8,192 entries; the same run with 65,536 entries hit 76.2 %: no point in a larger cache.

Flags: `TI4_REACH_CACHE=1` (8,192 entries) / `=<n>` / `=verify` (on, every hit recomputed and compared, a mismatch panics) / unset = off (default); `reach_cache::set_mode` for code. Independent of `TI4_REACH` (which columns), so the cache changes speed only, never a column (tested bit for bit).

## 5. Invalidation: what changes whose reach (what the key contains)
| action | what it changes | in the key as |
|---|---|---|
| own ship moves / is built / dies / is damaged | own fleet (`SeatFleet`), own unit types and systems (`SeatReach`) | the seat's own units, exact (`board_of(seat)`) |
| a rival ship arrives, leaves, dies (blockade: `enemy_ships`) | every other seat's routes | the unit kinds each owner has per system (counts and damage of rival ships are NOT in the key: no rule reads them) |
| command token placed / returned (activation, status phase) | the seat's own tokens (a ship under the seat's own token stays, 58.4c) | own tokens per system; rivals' tokens are not read |
| system flags (Aerie Hololattice `TOUCHED`, ...) | passage | flags per system |
| structures, planet control, ground forces | Argent / Saar / Firmament hooks, `own_unit_systems`, Ionian Fuel Refinery (Tempesta control) | planet control, structures exact, ground forces as "which seat has any" |
| technology researched / copied (Valefar) | Antimass, Light-Wave, Gravity Drive, faction techs the hooks read | owned techs and the assimilated map (exhaustion is not read) |
| relic, legendary exhausted, breakthrough | Circlet of the Void, Tempesta, Void Tether, Al'Raith | relics, legendary_exhausted, breakthrough |
| this-activation effects: Gravity Drive used, Flank Speed, anomalies ignored, Silence, Dominus Orb, Aetherstream / Aetherpassage / Tether, Saar and Cabal stamps | the move rules of one activation | the five timers as "is it this activation's" booleans (not the raw counter, so a new activation without a stamp keeps its entries), the faction marks (exact) and "does some number in the marks equal the activation counter" |
| Law's Order (`blanked`), Shared Research (nebulae passable) | law effects | both booleans |
| active system / active player | Ghosts' agent stamp, Heaven's Eye (Firmament, Nekro copy), Winnu Lazax Gate Folding | only when such a rule is in play (stamped, a Firmament or Nekro seat, a Lazax Gate Folding owner) |
| wormhole tokens, ingress / breach, ion storm, Fracture in play, gravleash scratch, the galaxy | adjacency | exact |
| round (Nomad) | move bonus | exact |
| phase resets (status phase), retreat, production | all of the above (tokens, ships) | through the board digest and the timers; nothing else to reset |
| tactic tokens, trade goods, commodities, hands, points, decks, objectives, leaders' state | NOT read by any movement rule | not in the key (leaders were in the first version and caused 9 % of the misses; no movement hook reads them) |

Soundness is empirical beyond the table, because faction hooks are arbitrary functions of the state: the verify mode (below) is the guard, and any new movement hook that reads something outside this list must add it to `ReachFacts` (the module doc says where).

## 6. Tests
`crates/ti4-mcts-lab/tests/reach_cache.rs`:
* `a_hit_gives_the_columns_of_a_recompute`: three games, v4 and v5, every position encoded cache off, then cache in verify mode twice (the second pass all hits): records identical, hits == verified.
* `every_reach_changing_action_invalidates`: ten kinds of change (ship arrives, rival leaves, token placed / moved, tech researched, new activation, Gravity Drive used, Flank Speed, next round, ion storm turn) each change the facts; the changed position's columns equal a cold encode while the cache holds the original (a stale hit panics in verify mode).
* `changes_that_cannot_move_a_reach_keep_the_facts`: gold, commodities, points, a technology exhausting, the turn counter do not change the key.
Bench of full games (`mcts_reach_profile --verify --games 30 --first 11`: seeds 11-40, so all 24 faction permutations, every ask of each game, v4 and v5, cache in verify mode): 86,776 encodes, 262,174 hits all recomputed and compared, 0 mismatches, 0 records differing from the cache-off ones, peak 2,260 entries.
`cargo test --release -p ti4-mcts-lab --test reach --test reach_cache` (the old `reach` tests pass unchanged after the refactor of `V4Frame::new` onto the cacheable tables).

## 7. Tools
* `mcts_reach_profile [--games N --first S --reps R]`: the profile of section 2; `--verify`: the bench above.
* `TI4_REACH_COST=3,4,4c,5,5c` on any search run (`mcts_tables`): paired encoder timing inside the evaluator, a line every 4,000 evaluations (`c` = with the cache). The play is untouched.
* `TI4_REACH_LOG=<path>` (one file per thread): per evaluation the digests of the facts parts and of each seat's table, plus parent key; for the redundancy numbers.

## 8. Recommendation
* **v4 lite goes in first as planned** (+4.3 % per step uncached, +0.9 % with the cache): turn the cache on for every run that uses reach columns (`TI4_REACH_CACHE=1`); it is exact and pays for itself.
* **v5 full is viable**: +4.4 % per search step with the cache (+16.5 % without). The cost is not the reason to hold it back; whether the per-system columns help the net is the experiment (warm start from the better of v4 and v3 as agreed).
* Not done / open: a finer key (per-seat player facts, the stamped timers) could lift the hit rate from 76 % towards 90 % and save about 30 us of the remaining 61 us per v5 encode (about 2 % of a step); a cache of the actor's own `f.moves` (v3 columns, 140 us) is the same idea and would also speed up v3, not done to keep flag-off identity trivial.
