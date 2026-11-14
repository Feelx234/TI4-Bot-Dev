# Reach features (feature versions 4 and 5): who can go here, as net input

Branch `core-mcts-reach-1` (from `core-mcts-diversity-1`). Not pushed, no net trained. Idea: Felix 2026-11-14 (web "who can go here" tab).

## 1. What exists

**Web.** `web/src/hooks/useReachQuery.ts` asks the host (`ti4_host::state_update::answer_reach`, wasm `HostSession::reach`) for one system;
`ti4-engine/src/reach_query.rs::who_can_reach` runs `tactical::movable_into` once per seat: every ship that could move INTO the system if that seat
activated it now. Real rules (move value, anomalies, gravity rifts, blockades, wormholes, Gravity Drive, Ionian Fuel Refinery, laws, card effects).
Assumed: turn order ignored, tactic token ignored, own command token in the destination ignored; ships under the seat's own command token stay (58.4c);
**capacity is not checked**. `groupReach` splits own / others. Public data only.

**Core / encoder before this branch.** `ti4-engine-core::seen::reach` wraps the same rules (`SeatReach`, `SeatFleet`, memoised per position).
The encoder used the actor's reach only: `Seen::movable_counts(actor, all systems)` for `my_movable` and the activation filter. v3 had a proxy for rivals
(ships within two hops, hop distances) because exact `movable_counts` per rival costs 150-190 us for three rivals (measured again here: 161-196 us).
Nothing said "a rival can hit my home", "I can retake my home" or "Mecatol is in reach".

## 2. Design

New engine call `Seen::movable_each(seat, destinations, f(dest_i, origin, kind, capacity))` (`SeatFleet::movable_each`, same dedupe of equal ships as
`movable_count`): the reaching ships without allocating a list. Hidden-information safe (ships on the map are public; no hand, no secret).
Code: `crates/ti4-mcts-features/src/v4.rs`. Everything is appended after the v3 columns (a v4/v5 record starts with the v3 record of the same state, bit for bit).

Per seat block and destination: n ships that reach, their expected hits x hp (the v3 Lanchester quantity, `ln(1+x)` scaled), ground forces they could land =
`min(cargo capacity of the reaching ships, ground forces standing in their origin systems)` (a pickup-at-origin approximation, en-route pickup ignored), and a win margin
`clamp(ln((att+.25)/(def+.25))/4)`: attacker = reaching ships plus its own ships already there, defender = the strongest OTHER seat present, min(space margin,
ground margin), 1 when nothing defends (rule justification: the engine's reach is "could move in"; whether it wins there is the Lanchester proxy of v3, no combat solve, no space cannon).

**Version 4 ("lite", recommended)**: no system columns. 13 seat columns per seat block + 1 global presence flag; the engine is asked only for the four homes and Mecatol.
| column | meaning |
|---|---|
| `home_threat_ships` | `ln(1+n)` rival ships that can move into my home or already stand in it |
| `home_threat_sum`, `home_threat_best` | summed / strongest single rival strength there (reaching + present) |
| `home_garrison` | my own space strength + ground forces at home |
| `home_threat_margin` | `margin(best, garrison)` |
| `home_planets_not_held` | planets of my home system not controlled by me, /3 (61.16: a lost home bars scoring; compare `home_bars`) |
| `home_enemy_ground` | `ln(1+)` the biggest rival ground force on my home |
| `retake_strength`, `retake_ground`, `retake_margin` | my own reach into my home; 0 while the home is held |
| `mecatol_reach_ships`, `mecatol_reach_strength`, `mecatol_reach_win` | my reach into Mecatol and the margin against the holder |
| global `reach_present` | 1 on every v4/v5 record (a zero-filled old record has 0) |
All seat blocks get them (rival blocks too: the net sees every seat's threat and retake). A seat-block column is the answer for that seat as the mover.

**Version 5 ("full", measured, rejected on cost)**: v4's seat columns plus 3 target counts (free planets in reach, rival planets the seat would win, own systems a rival would win)
and 16 system columns: per seat `ln(1+n)`, strength, landable ground, win margin, for every system (the per-system block the net's system tokens would consume).

How the net consumes: system tokens are `sys_in: Linear(fs -> d)`, seat tokens `seat_in: Linear(fp+fac -> d)`, global `glob_in`. v4 only widens the seat and global inputs, so
it goes in directly (the seat tokens feed the pooled value and policy). Old nets keep their header width: `Layout::of(feature_version)` selects the encoder from the net header
(`NetEvaluator::new`, `Greedy::new`, lab agents), so every v2/v3 net is unchanged.

## 3. Flags (default off; `FEATURE_VERSION` stays 3)
- A net whose header says `feature_version` 4 (or 5) always encodes that version.
- Recording / greedy encoders: `MCTS_RECORD_FEATURES=4`, or env `TI4_REACH=1`, or seat key `reach=1` (`MctsSpec.reach`, like `hgate=1`) make `encode::default_version()` 4.
- Shard writer detects 2-5 by the system width. Python (`ti4mcts` schema/data/export) must learn the widths (FS 173, FP 205+13 = 218, FG 31+1 = 32 for v4; v5 FS 189, FP 221) and `expand_state` for v4: append zero columns to `seat_in` and `glob_in` (not done here).

## 4. Cost (`mcts_encode_bench --games 3 --first 11 --reps 1`, release, box load about 16 of 16 cores, so absolute numbers are inflated; three runs)
| encoder | us per encode | vs v3 |
|---|---:|---:|
| v2 | 119-127 | |
| v3 | 139-149 | |
| **v4 lite** | 203-215 | **+64-67 us, +45-46 %** |
| v5 full | 400-423 | +260-275 us, +185-188 % |
Whole search step: not measured (no v4 net to search with; the box is full). Estimate from v3, where +22 us encode (+15 %) with the forward +9 % gave +4 % per game: lite is about +10 % per game,
full about +40 %. The fixed per-rival cost (building `SeatReach` + `SeatFleet`, about 20 us each) dominates the lite cost, the per-destination part is about 1.5 us. If lite is still too dear:
compute the rival part only when some rival ship stands within `move+2` hops of a home (skip otherwise: most early positions), or only on the full-search roots.

## 5. Tests (`crates/ti4-mcts-lab/tests/reach.rs`)
v4 and v5 extend v3 bit for bit, cached encoder = reference, lite = prefix of full, finite; every `pR_reach_ships` system column equals the engine's `movable_into(seat, system).len()` for all seats
and systems; a rival destroyer next to my home is a threat, 5+ hops away it is not (move value), a stronger fleet raises it; blocking the only corridor with my ships removes it (engine agrees);
my reach into a home whose planet a rival holds: `home_planets_not_held` > 0, `retake_strength` 0 without ships in reach and > 0 with a dreadnought next door, all 0 while the home is held; default is v3.
Gravity rifts and anomalies are covered by the engine-equality test over whole games (the answer is the engine's own); no dedicated rift scenario.
Flag-off identity: `mcts_tables` on 6 tables of `b960-ck7.tables.jsonl` (ck7 net, 64/16 m8 gumbel 0 lead=product, bot v7, `--rule-leadership-multi --no-support-trade`): vp, z, round and counts identical to `b960-ck7.jsonl` in 6 of 6 games.

## 6. Training plan for the diversity loop
1. **Old shards lack the columns.** Mask them: add the loader rule "records of feature version 3 get zeros in the 13 seat + 1 global columns", the presence flag `reach_present` = 0 for them and 1 on new records,
   so the net can tell "no information" from "zero threat". Mixed batches are then fine; keep old data while it still ages out, weight new records up (about 2x) for the first checkpoint.
2. **First queue with the columns**: the next queue to launch (after the one running now) generates with `TI4_REACH=1` (or `reach=1` on the recorded seat), with a v4 net seat only after step 3. Until a v4 net exists the net seat plays a v3 net; recording with `reach=1`
   writes v4 records anyway because the columns are computed from the state, not the net (check: header width of the shard, 218 / 32).
3. **First checkpoint on them**: warm start from the latest net with `expand_state` v4 (zero-initialised new input weights on `seat_in` and `glob_in`; outputs on v4 records equal the old net's, as for v3), train on old (masked) plus the first new shards.
4. **Bench**: 960 paired seeds against the same net without the features (the warm start trained on the same data with the new columns masked, as `warm-v2c` in v3), `sims=64/16,m=8,gumbel=0,lead=product`, vs 3 rule bots v7; win share, paired VP.
   Also the home-lost counters: `home_bars` rounds per game (baseline 0.17 rounds/game, 5.8 % of games with the net seat barred, `docs/MCTS_HOMEGATE.md`) and games with own home lost; expected first effect is fewer lost homes and more retakes, not necessarily win share.
   Combine with `hgate=1` only as a separate arm (the two touch different columns).
5. Open: whether the lite cost is acceptable in the loop (measure sims/s on the first v4 net); whether to try v5 for a stronger net-only arm at +40 % cost.
