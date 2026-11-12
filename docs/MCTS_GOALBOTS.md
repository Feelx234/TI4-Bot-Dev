# Goal bots (weird bots for the diversity mix)

Framework: `crates/ti4-mcts/src/goals/mod.rs` (`goal(HEAD,gp,gfrom,guntil,ghand,gs,gk):INNER`). Bench: `tools/mcts/goals/goal_tables.py`, `mcts_tables --goal-monitor NAME`, `goal_analyze.py`.

## home_invasion (`goals/home_invasion.rs`)

Target: of the enemy seats whose home planets are not all ours, the home with the smallest `10 * hops from our home + defence` (nearest, ties
toward the weakest); re-picked from the position each time, so a fallen home moves the aim on. Value: own ships and ground forces weighted by hop
distance to the target (1.0 / 0.7 / 0.4 / 0.15 at 0..3 hops), +1.5 per ground force on a target home planet, +8 per enemy home planet controlled,
-0.25 per point of defence in the target system. Lever: Activate only (adding `gk=activate+move` gave no visible gain at 2x the covered questions).
Metrics: `fleet_dist` (hops of the largest fleet to the target), `gf_adjacent`, `enemy_homes_held`, `gf_on_enemy_home`, `ships_in_target`,
`in_enemy_home` (own units in some enemy home system), `target_defence`.

Table: te cards, `--no-support-trade`, `--rule-leadership-multi`, bot version 7, seeds 1,000,000-1,000,239, 1 worker; seat spec with
`gfrom=2|3,guntil=6,ghand=8`; net = te-s3 `sims=64/16,m=8,gumbel=0,lead=product`. 0 errors in every row.

| seat | win share | VP (rule seats) | s/game | goal decisions/game | games with units in an enemy home (seat / rule seat) | took an enemy home planet |
|---|---|---|---|---|---|---|
| rule (4 rule bots) | 28.3 % | 7.35 (7.14) | 2.6 | - | 10 / 10 % | 8 / 7 % |
| goal gp 0.5 : rule | 26.7 % | 7.33 (7.14) | 5.3 | 5.1 | 20 / 10 % | 12 / 8 % |
| goal gp 1.0 : rule | 21.2 % | 7.06 (7.13) | 9.0 | 10.3 | 32 / 9 % | 25 / 6 % |
| goal gp 0.5 : te-s3 | 54.2 % | 8.23 (6.57) | 9.9 | 5.3 | 19 / 9 % | 14 / 6 % |
| goal gp 1.0 : te-s3 | 50.0 % | 8.07 (6.71) | 10.2 | 11.0 | 32 / 9 % | 26 / 6 % |

Fleet distance of the largest fleet to the target home (hops, seat vs rule seats), round 4-6: gp 1.0 on rule 3.4/3.7, 3.3/3.8, 3.2/3.7; on te-s3
3.1/3.8, 3.0/3.7, 3.0/3.8 (rule bots sit at about 3.7 throughout). Enemy home planets held at the start of round 6: 0.27-0.30 for gp 1.0 vs 0.03-0.05
for the rule seats. (The te-s3 baseline row was not re-run; the lane's reference is about 51 %.)
# MCTS goal bots (diversity opponents)

User plan 2026-11-12: "weird bots" in the opponent mix for DIVERSITY, not strength ("as long as it's decent it goes into the mix"): a land-grab
bot, a Mecatol camper, a home-invasion bot, then ten more. Each is a hand-coded GOAL HEAD that drives a share of one seat's decisions; the rest
of the time the seat plays its base behaviour. Branch `core-mcts-goalbots-1` (from `core-mcts-rulebot-leadership-1`). No change to the engine
core, the typed rule bot, the nets or `agent.rs`; default off.

## Framework (`crates/ti4-mcts/src/goals/`)

* `mod.rs`: the trait, the registry, the wrapper agent, the lookahead, the counters, the monitor. `land_grab.rs`: the first head.
* Seat grammar (prefix form, parsed by `goals::GoalSeat::parse`; `seats.rs` has one `starts_with("goal(")` line, a `SeatSpec::Goal` variant
  and a recursive `build_seat`):

  `goal(HEAD,gp=0.5,gfrom=2,guntil=6,ghand=8,gs=2,gseed=0,gw=0,gk=activate):INNER`

  INNER is any seat spec: `rule`, `mcts:...` (any net, budget, `lead=product`, round mode), another `goal(...)` (stacked, each with its own
  counters), and a greedy seat once that branch is merged (the wrapper only sees a `SeatAgent`). Keys inside the INNER spec work as before.
  The paths that do not support goals (`build_agents`, `play_table_wrapped`: oracles, `play_from`) play the base seat (`SeatSpec::base`).

| key | meaning | default |
|---|---|---|
| `gp` | share of covered decisions the goal drives; deterministic draw from (game seed, `gseed`, decision index, seat): replays are exact | 0.5 |
| `gfrom` | first round the goal may drive (1..4; `2\|3` = per-game draw from the seed) | 2 |
| `guntil` | first round the goal is OFF again (4..8; `5\|6\|7` = per-game draw) | 6 |
| `ghand` | goal off for good once any seat has this many VP (0: never) | 8 |
| `gs` | lookahead samples per candidate (dice, hidden decks) | 2 |
| `gk` | covered tree kinds, `+`-separated (`activate+move`); default: the head's `covers` (Activate) | head |
| `gw` | also add `gw * goal_value / scale` to the own seat's value in the search below (search base only; stacked: innermost goal's gw reaches the search) | 0 |
| `gseed` | seed of the draws | 0 |

Window and hand-back (user 2026-11-12): the goal drives only inside `[gfrom, guntil)` and while no seat has `ghand` VP; both are evaluated at
every decision, from the position. The first decision outside records `handback_round`, `handback_why` (`round` / `vp`), the goal value and
the head's metrics at that time; the goal is then off for the rest of the game, the base plays the endgame.

### Decision rule (the lookahead, and why)

At a covered question (default: Activate, with the hard activation filter's candidates) the draw says "goal" with probability `gp`:

1. the position is determinised for the seat (`determinize`, as the search root; falls back to a plain fork), then per candidate and sample
   forked and the candidate answered;
2. the rule bot (with its view, seeded by the sample key) answers EVERYTHING after it, dice sampled, until the first Menu / Closing / Draft /
   Score / Imperial question of any seat or the end of the game: the end of the current tactical action (moves, invasion, production, the
   other seats' secondaries);
3. `head.goal_value(seat)` there plus `head.score_option` is the candidate's score; mean of `gs` samples with common random numbers across the
   candidates (the same keys per sample index);
4. best score wins. All candidates tied: the base decides (the goal has no opinion). Several best: the rule bot's own answer if it is among
   them, else the first.

Why this lookahead: the goal of land grabbing (and of most heads: units on Mecatol, enemy homes, fighters) only shows after the move and invasion
of the action, which are several tree decisions (each ship a `Move`) plus delegated ones; one ply would see nothing. Playing the whole action
with the rule bot is the cheapest horizon that shows the effect, costs about 0.04 s per candidate, and ends where the next decision of any seat
begins (the afterstate machinery of `advance_to_tree_decision` with a custom `Rules::tree`). Longer horizons would mostly add the opponents'
reactions. `Move` is not covered by default (the canonical-order state belongs to the base seat; `gk=activate+move` covers it with all ships as
candidates).

Without a goal key nothing is wrapped. `gp=0` is a pure monitor wrapper: tested to play the plain seat exactly (rule and search base).

### Counters (result lines of `mcts_tables`)

`goal`: per seat a list (innermost wrapper first) of `{head, seat, from, until, covered, goal_decisions, differs_from_rule, ties, fails,
error, secs, end_value, end_metrics, handback_round, handback_why, handback_value, handback_metrics}`. `--goal-monitor NAME`: `monitor` =
`{rounds: [[round, [per seat: {goal, <head metrics>}]]], end: [...]}` sampled at the first decision of each round for ALL seats, so a goal seat
can be compared with the rule seats of the same game (`tools/mcts/goals/goal_analyze.py`).

### Adding a head

One file `goals/NAME.rs` with a struct implementing `GoalHead` (`name`, `goal_value(&Seen, Seat) -> f32`, optional `covers`, `scale`,
`score_option`, `metrics`) and one line in `head()` plus the name in `NAMES` in `goals/mod.rs`. State is read from the typed core through
`Seen` (`controlled_planets`, `system(..).units()`, `planet_value`, `systems_with_units_of`, ...).

### Benching

```
python3 tools/mcts/goals/goal_tables.py OUT.jsonl "SEAT SPEC" 240       # seeds 1,000,000.., place (i//24)%4, three rule seats
TI4_MCTS_CARD_SET=te mcts_tables --tables OUT.jsonl --out RES.jsonl --workers 1 --bot-version 7 --no-support-trade \
    --rule-leadership-multi --goal-monitor land_grab
python3 tools/mcts/goals/goal_analyze.py RES.jsonl planets
```

Build: `RUSTFLAGS="-C target-cpu=x86-64-v3" cargo build --profile gate -j1 -p ti4-mcts --bin mcts_tables` (own CARGO_TARGET_DIR).
Tests: `cargo test --profile gate -p ti4-mcts --test goals` (parse, default-off equality on rule and search base, determinism, the goal
differing from the rule bot, stacking, hand-back by round and by VP).

## Land-grab head

Goal value: the planets the seat controls, each `1 + 0.15 * (resources + influence)`. Metrics: planets, resources, influence. Covers Activate.

### Rows (240 seeds 1,000,000-1,000,239, the goal / tested seat at place (i//24)%4 against three rule bots v7; te cards; Support knob ON; `--rule-leadership-multi` ON for all rule bots, net seats `lead=product`; 1 worker on a loaded box; goal window default gfrom=2, guntil=6, ghand=8)

Net base: scratch-v3, `sims=64/16,m=8,gumbel=0`. Result files `/root/deploytmp/goalbots-out/r-*.jsonl` (tables `t-*.jsonl`, driver `run.sh`).

| seat | win share | VP (rule seats) | s/game | goal decisions / covered per game | differs from rule bot | planets at start of round 4 / 6, seat vs rule seats | errors |
|---|---|---|---|---|---|---|---|
| rule (all-rule reference) | 28.3 % | 7.35 (7.14) | 7.0 | - | - | 8.28 / 9.04 vs 8.23 / 9.11 | 0 |
| goal(land_grab,gp=0.5):rule | 24.6 % | 7.39 (7.17) | 6.8 | 4.0 / 12.3 | 2.1 | 8.64 / 9.73 vs 8.20 / 8.94 | 0 |
| goal(land_grab,gp=1.0):rule | 25.8 % | 7.52 (7.30) | 7.1 | 7.7 / 13.1 | 4.4 | 8.95 / 10.64 vs 8.24 / 8.77 | 0 |
| scratch-v3 64/16 (reference) | 52.1 % | 8.32 (6.59) | 10.1 | - | - | 8.72 / 10.43 vs 7.78 / 8.48 | 0 |
| goal(land_grab,gp=0.5):scratch-v3 | 55.4 % | 8.51 (6.61) | 8.4 | 4.9 / 15.4 | 3.0 | 9.29 / 11.69 vs 7.74 / 8.18 | 0 |
| goal(land_grab,gp=1.0):scratch-v3 | 52.1 % | 8.43 (6.77) | 9.0 | 9.2 / 15.5 | 5.8 | 9.77 / 12.12 vs 7.72 / 8.10 | 0 |

(Seconds per game vary with the box load, 11-16; the goal's own lookahead time is 0.7-2.8 s per game: 1.7 s at gp 0.5 and 2.8 s at gp 1.0 on a rule base.)
Hand-back: of the gp=1.0 games on either base, about 70 % hand back by round (round 6), about 29 % by 8 VP (rounds 4-5: games at 8 VP with
the goal still on would be the endgame), a few games end before the window. Planets of the seat at the hand-back: 10.5 (rule base), 12.0 (net base).

Reading. The goal is visible: the seat holds 1.9 more planets than its rule opponents at round 6 with the rule base at gp 1.0 (0.7 at gp 0.5; the
all-rule table: none), and 4 more with the net base at gp 1.0. All four goal rows are error free and decent by the plan's criterion (at least
about 15 % against three rule bots; the rule-base rows 25-26 % sit near the 25-28 % of a plain rule seat, the net rows near the plain net's 52 %).
Planet count is not points: land grabbing did not turn into more wins (the differences of +-3 pts are within the noise of 240 games: Wilson
95 % about +-6 pts) but not into fewer either, which is what a diversity opponent needs: a clearly different board, not a weaker player.

Not tested: a greedy-net base (branch `core-mcts-greedy-1` conflicts with this line in `seats.rs`, `tuning.rs`, `tests/games.rs`; the wrapper
only sees a `SeatAgent`, so a greedy seat that is an `mcts:` spec works the same; verify when the diversity lane merges both).
Tested bases: rule, scratch-v3 64/16 (bench rows), `mcts:eval=rule` search seats and stacked goals (unit tests).

Integration note for the diversity lane: seat specs `goal(land_grab,gp=0.5,gfrom=2|3,guntil=5|6|7):rule` (about 7 s per game, same as a plain rule seat)
and `goal(land_grab,gp=0.5,gfrom=2|3,guntil=5|6|7):mcts:net=PATH,sims=64/16,m=8,gumbel=0,lead=product` (about as expensive as the plain net seat);
log `goal` and `monitor` of the result lines (`--goal-monitor land_grab`). Recommended gp: 0.5 for the mixed seats, 1.0 for a stronger goal seat.

# MCTS goal bots

(Framework section: see the goalbots branch; this file so far holds the Mecatol camper's section only.)

## Head `mecatol_camper` (branch core-mcts-goal-mecatol-1)

File `crates/ti4-mcts/src/goals/mecatol_camper.rs`, one registry line. Goal value: control of Mecatol Rex (8), own ground forces on it
(2 each, cap 6), own ships on it (0.8, fighters 0.4, cap 8), own units in the systems next to it (0.3, cap 10), rival units on it
(-0.3). `score_option`: +6 for the Imperial card at the draft, +2 for activating Mecatol. Covered kinds: `gk=activate+move+draft`
(set it in the spec; the head's own default is activate+draft). Rules facts: the rule bots always remove the custodians token by
round 3 (6 influence, 1 VP), so the camper's job is holding the planet; Imperial's primary scores 1 VP while the seat controls
Mecatol. No engine or rule-bot change. Metrics: `controls`, `ground`, `ships`, `custodians_removed` (the Imperial and Custodians VP
are not readable from `Seen`: the ledger is hidden; use the VP difference).

Spec strings (te cards, `--no-support-trade --rule-leadership-multi`, `--goal-monitor mecatol_camper`):

- rule base: `goal(mecatol_camper,gp=1.0,gfrom=2|3,guntil=6,ghand=8,gk=activate+move+draft):rule`
- search base: `goal(mecatol_camper,gp=0.5,gfrom=2|3,guntil=6,ghand=8,gk=activate+move+draft):mcts:net=/root/deploytmp/te-redo/nets/te-s3/weights.t4w,sims=64/16,m=8,gumbel=0,lead=product`

240 seeds 1,000,000.., place (i/24)%4, three rule opponents, 0 errors in every row, 0 lookahead failures:

| row | win % | VP (rule seats) | s/game | goal decisions/game |
|---|---|---|---|---|
| rule (4 rule bots) | 28.3 | 7.35 (7.14) | 5.7 | |
| camper gp 1.0 rule base | 22.9 | 6.99 (7.37) | 8.6 | 17.3 |
| camper gp 0.5 rule base | 23.3 | 7.03 (7.29) | 4.0 | 9.6 |
| te-s3 64/16 lead=product (plain) | 56.2 | 8.56 (6.50) | 7.4 | |
| camper gp 1.0 search base | 48.3 | 8.15 (6.94) | 10.2 | 18.8 |
| camper gp 0.5 search base | 54.2 | 8.29 (6.79) | 9.7 | 10.9 |

(timings are on a shared, loaded box.) Share of games in which the seat controls Mecatol at the start of round R:

| R | rule seat | camper gp1 rule | camper gp.5 rule | net plain | camper gp1 search | camper gp.5 search | rule seats (in camper games) |
|---|---|---|---|---|---|---|---|
| 3 | .25 | .26 | .28 | .28 | .28 | .29 | .15-.19 |
| 4 | .33 | .36 | .34 | .47 | .51 | .46 | .15-.22 |
| 5 | .23 | .43 | .37 | .58 | .61 | .55 | .13-.21 |
| 6 | .25 | .40 | .35 | .49 | .66 | .57 | .11-.22 |
| 7 | .21 | .38 | .28 | .46 | .61 | .57 | .13-.24 |

Finding: on a rule base the head clearly camps (about 1.5 to 2 times the rule bot's control in rounds 5-7). The search base already
holds Mecatol about half the time by itself, so the head adds 10-17 points of control at gp 1.0 and costs 8 points of win share;
gp 0.5 keeps the win share (54 %) with a smaller shift. Mecatol control drops after `guntil` (handback). Win share on a rule base is
23 % (a rule bot: 25-28 %): at the decency line.
