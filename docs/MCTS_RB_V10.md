# Rule bot v10: items 1-5 of the objectives study (staging)

Branch `core-mcts-rb-v10-1` (off `core-mcts-diversity-1`, with `core-mcts-rb-tokens-1` and `study-objectives-1` merged), 2026-11-17.
User decision (Felix 2026-11-17): implement items 1-5 of `docs/STUDY_OBJECTIVES.md` so the rule bots play more like humans (about 7
combined VP per round, games ending in round 5-6).

## What was built

Every item is a staged knob in `crates/ti4-rule-bot/src/tuning.rs` whose default is the v9 behaviour (versions 1-9 unchanged: test
`v10_knobs_are_off_in_versions_1_to_9_and_on_in_10`; 48 reference games replayed answer-identical on the new binary).
`tuning::V10_ITEMS` lists the knobs per item; `for_version(10)` = v9 plus them (`--bot-version 10` in the MCTS binaries, `bot_version=10`
in the self-play driver; `set_bot_version` accepts 7-10). `BOT_VERSION` / `MAX_BOT_VERSION` do not move (the browser host refuses 10),
no RULES_VERSION change, no engine change, nothing about the live alpha changes.

| item | knobs (benched value; items 3 and 4 are NOT in the final v10, see below) | where | what |
|---|---|---|---|
| 1 closing action first | `close_first` (true) | `objectives::pick_action`, `pick_activation`, `pick_research`, new `closes`, `research_closes` | from round 3, while nothing of a category (public / secret) is met: an activation that alone meets an objective is taken before any strategic action and is the system activated; the Technology primary is played when a research is one short (two with the primary); a research that meets an objective is the pick, ahead of the backward planner |
| 2 bought-objective reserve | `reserve_round` (true), `lead_reserve_fix` (true) | `multi_answer` (purchase count, payment set), `objectives::pick_action`, `ti4-engine-search` `RuleBotAgent::pick` | the reserve also binds the Leadership purchase count (spare influence), every payment is answered with the whole set the bot picks (the planets the price needs paid last) instead of one atom the engine fills, and a Lead-from-the-Front style token reserve blocks every activation that does not close an objective |
| 3 Imperial draft rule | `mecatol_imperial_priority` (true), `imperial_ready_bonus` (6; v9 12), `imperial_yield` (true), `mecatol_retake` (true) | `objectives::card_score`, `mecatol_takeable`, `mecatol_retakeable`, `mecatol_holder_drafts_later`, `pick_action` (hold Imperial) | holder of Mecatol drafts and plays Imperial first; the "public met" draft bonus halved and dropped while a rival on Mecatol still drafts; a rival-held Mecatol counts as takeable when an activation now wins it |
| 4 Mecatol guard + camper | `mecatol_guard` (true), `mecatol_camp` (true) | `mecatol_surplus` (existing), `mecatol_camp_bonus`, `card_score` | the garrison stays while it deters; the `mecatol_camper` head's scores: +2 activation worth for Mecatol when landing there or reinforcing it, Imperial +6 at the draft while holding it |
| 5 Marvel flagship, Raise a Fleet pool | `marvel_flagship` (true), `raise_fleet_pool` (5) | `marvel_open`, `marvel_dock`, `marvel_build` (production first pick), `objectives::system_value`, `fleet_wanted` | Engineer a Marvel open and no own flagship/war sun: a dock with the flagship's cost spare is worth `complete_value` and its production builds the flagship first; Raise a Fleet open: fleet pool kept at 5 |

Final v10 = v9 + items 1, 2 and 5 (`V10_ITEMS`); the item 3 and 4 knobs stay staged and off (`V10_DROPPED`).

Item 2 diagnosis (new read-only tool `crates/ti4-mcts/src/bin/reserve_trace.rs`, 48 v9 games): of 169 seat-rounds that start with a
reserve, the reserve was lost (objective no longer affordable, not scored) mostly after the seat's own Leadership purchase (~20), its own
tactic-token spend on a Lead-from-the-Front style reserve (~11) and production payments (~10); after the fix the Leadership loss fell to
3 and the token loss to 0.

Unit tests (targeted, `cargo test -p ti4-rule-bot --lib v10`): `v10_closes_counts_a_newly_met_objective_only_in_an_empty_category`,
`v10_close_first_researches_the_technology_that_meets_an_objective`, `v10_close_first_activates_the_system_that_meets_an_objective`,
`v10_the_purchase_keeps_the_bought_objectives_influence`, `v10_imperial_draft_score_yields_to_a_rival_on_mecatol_and_camps`,
`v10_a_rivals_mecatol_rex_is_takeable_with_the_retake_knob`, `v10_the_camper_bonus_is_for_mecatol_rex_only`,
`v10_raise_a_fleet_keeps_five_fleet_tokens_only_with_the_knob`, `v10_the_flagship_is_built_for_engineer_a_marvel`, and the version test
above. The whole `ti4-rule-bot` lib suite passes (221), and `ti4-engine-search`'s taken-memory tests.

## Bench

W5f 64/16 net seat (`lead=product,hgate=1,reach=1`, own_split ON = the default) vs 3 rule bots, S2 flags (te cards, `--no-support-trade
--rule-leadership-multi`), seeds 1,000,000 + i with the b960 places ((i // 24) % 4), all arms on one binary: reference = `--bot-version 9`,
item arms = version 9 + that item's knobs (`--bot-set`, global: rule seats, the net seat's delegated answers and the forks' opponent model,
as a shipped v10 would). 6 workers, nice 10. `tools/mcts/rbv10/bench.py <arm> 6 [n] [first]`; tables `summary.py`, `rbpaired.py`,
`objcount.py`; answer logs replayed with `vp_pace` (all games; 2-5 per arm do not replay, a large Leadership purchase set). Data
`/root/deploytmp/rbv10/` (result lines, answer logs; pace lines gzipped). The ref arm reproduces the `MCTS_RB_TOKENS.md` default row
exactly (6.82 rounds, 75.8 % net win, 9.33 net VP). 0 errors and 0 unfinished games in every arm.

RB = per rule bot: VP per round = final VP / rounds played (the study's 1.21 counts differently); VP sources per rule bot per round from
the replays; "empty status" = rule-bot status phases from round 3 with no public objective scoreable (the study's 47 %); tokens = every
command token gained per round; planets at the action-phase start of rounds 3/5. Net deltas and RB deltas paired by seed vs the reference
(mean +- SE).

### Item arms (480 seeds each)

| arm | rounds | RB VP/round | d RB VP/round | d RB final VP | d rounds | RB pub/sec/imp/other per round | empty status r3+ | RB tokens/r | net win % | d net win (pts) | d net VP | s/game |
|---|---|---|---|---|---|---|---|---|---|---|---|---|
| ref (v9) | 6.82 | 0.864 | | | | 0.519/0.237/0.031/0.080 | 49 % | 4.54 | 75.8 | | | 6.5 |
| 2 reserve | 6.73 | 0.869 | +0.005 +- 0.010 | -0.04 +- 0.08 | -0.08 +- 0.05 | 0.534/0.234/0.029/0.074 | 45 % | 4.45 | 77.5 | +1.7 +- 2.4 | -0.11 +- 0.10 | 6.1 |
| 5 flagship + fleet pool | 6.76 | 0.877 | **+0.013 +- 0.006** | +0.04 +- 0.05 | -0.05 +- 0.04 | 0.533/0.238/0.032/0.077 | 48 % | 4.56 | 76.2 | +0.4 +- 1.5 | +0.01 +- 0.05 | 6.4 |
| 3+4 | 6.70 | 0.855 | -0.009 +- 0.007 | **-0.15 +- 0.06** | -0.12 +- 0.04 | 0.505/0.237/0.043/0.076 | 46 % | 4.54 | 77.1 | +1.2 +- 2.0 | -0.03 +- 0.07 | 6.4 |
| 3 Imperial rule | 6.67 | 0.857 | -0.007 +- 0.007 | **-0.16 +- 0.06** | -0.15 +- 0.04 | 0.508/0.236/0.041/0.077 | 47 % | 4.53 | 77.5 | +1.7 +- 1.9 | -0.01 +- 0.07 | 6.3 |
| 3b (priority + retake only) | 6.81 | 0.862 | -0.002 +- 0.006 | -0.01 +- 0.05 | -0.01 +- 0.03 | 0.517/0.236/0.035/0.077 | 49 % | 4.53 | 75.4 | -0.4 +- 1.5 | -0.04 +- 0.06 | 6.6 |
| 4 guard + camper | 6.84 | 0.856 | -0.007 +- 0.004 | -0.04 +- 0.04 | +0.02 +- 0.03 | 0.513/0.237/0.032/0.077 | 50 % | 4.54 | 77.7 | +1.9 +- 1.5 | +0.06 +- 0.05 | 6.4 |
| 1 close first | 6.79 | 0.865 | +0.001 +- 0.007 | -0.02 +- 0.06 | -0.03 +- 0.04 | 0.527/0.235/0.029/0.076 | 48 % | 4.50 | 76.0 | +0.2 +- 1.9 | -0.04 +- 0.06 | 6.2 |

Planets at the start of rounds 3/5 are 7.0-7.1 / 7.7-7.8 in every arm (no item touches expansion).

What moved (rule bots, public objectives scored per game, `objcount.py`; ref -> arm):
* item 5: Raise a Fleet 0.10 -> 0.35, Engineer a Marvel 0.59 -> 0.65.
* item 2: Sway the Council 0.65 -> 0.69, Erect a Monument 0.61 -> 0.63; the reserve trace's Leadership losses fall from ~20 to 3 per 48 games.
* item 1: Develop Weaponry 0.36 -> 0.44, Diversify Research 0.52 -> 0.56, Intimidate Council 0.26 -> 0.30, but Erect a Monument 0.61 -> 0.58
  and Sway 0.65 -> 0.61 (the closing research and activations spend what a bought objective would have used): net zero alone.
* item 3: the rule bots draft Imperial less (2.73 -> 2.39 rounds per game from round 3) and the halved "public met" bonus costs them the
  Imperial primary's immediate bought objective (Monument 0.61 -> 0.53, Sway 0.65 -> 0.58, Lead from the Front 0.74 -> 0.71); their
  Imperial VP rises (0.031 -> 0.041 per round) and the net seat holds Imperial more (1.63 -> 1.85; on Mecatol 0.97 -> 1.18). Games are
  shorter (-0.15 rounds) only because the net seat ends them sooner; the rule bots' final VP falls 0.16 (3 SE). The doc's premise that
  the +12 bonus is a leak is wrong for these bots: Imperial without Mecatol still scores an extra public at once. Without the bonus
  change (3b: Imperial priority and the retake only) the item is neutral.
* item 4: rule-bot Mecatol control from round 3 rises (1.85 -> 1.96 rounds per game) but VP per round falls 0.007 (1.7 SE) and the net
  seat wins slightly more; the guard keeps warships idle on Mecatol.
* So, per the brief, **items 3 and 4 are dropped from v10** (VP per round down; 3+4 together also down, -0.15 final VP). Their knobs stay
  staged (`tuning::V10_DROPPED`).

### Combined: v10 = v9 + items 1, 2, 5 (960 seeds)

`--bot-version 10` (final code) gives answer-identical games to the `v10a` arm (`--bot-version 9 --bot-set <items 1,2,5>`, 12 of 12
checked); the reference is the two ref halves (seeds 0-959).

| arm | games | rounds | ends <= 6 | RB VP/round | RB pub/sec/imp/other per round | empty status r3+ | RB tokens/r | RB planets r3/r5 | net win % | net VP | s/game |
|---|---|---|---|---|---|---|---|---|---|---|---|
| v9 (ref 960) | 960 | 6.79 | 40 % | 0.869 | 0.523/0.236/0.031/0.081 | 49 % | 4.54 | 7.1/7.8 | 77.4 | 9.34 | 6.4 |
| v10 | 960 | 6.69 | 42 % | 0.903 | 0.565/0.233/0.029/0.078 | 42 % | 4.46 | 7.1/7.8 | 76.7 | 9.29 | 6.0 |

Paired (960 seeds): rule-bot VP per round **+0.034 +- 0.007** (+4 %; 3 rule bots: +0.10 combined per round), rule-bot final VP +0.13 +-
0.06, game length **-0.10 +- 0.04 rounds**; net seat win -0.7 +- 1.8 points, VP -0.05 +- 0.07, margin -0.16 +- 0.12 (the stronger table
lowers the net's margin a little; win not significant). The items add up better together than alone (+0.019 summed). Round distribution
(share of games ending in round 4/5/6/7/8/9): v9 0/7/34/39/17/5 %, v10 1/7/35/42/13/3 %. Rule-bot sanity: 0 errors, 0 unfinished, 0
timeouts in 960 games; no slower (6.0 s per game).

Public objectives scored per rule bot per game, v9 -> v10: Raise a Fleet 0.11 -> 0.37, Develop Weaponry 0.37 -> 0.45, Diversify Research
0.51 -> 0.55, Engineer a Marvel 0.62 -> 0.67, Sway the Council 0.60 -> 0.64, Erect a Monument 0.59 -> 0.61.

## Verdict and recommendation

* The direction is right but the size is far below the study's estimates (items 1, 2, 5: +0.55-0.75 combined VP per round expected; got
  +0.10). Class a of the study is an upper bound, as it said: the misses it counts as closable compete with each other for the same
  resources and tokens (item 1 vs the bought objectives is the clearest case), and the empty-status share only falls 49 % -> 42 %.
  Rounds 6.79 -> 6.69: toward 5-6, but games still mostly end in round 7.
* **Making v10 the default** is a cheap, safe step (no errors, no slowdown, rule bots score more, behaviour of v1-9 unchanged), but it is
  not the pace change the goal needs; the remaining lever is expansion (item 7 of the study: planets are flat at 7.1 -> 7.8 in every arm).
  If v10 becomes the default bench/training opponent, re-baseline:
  * the b960 reference files of the net benches (`b960-*-L`, `b960-*-S2` result lines and the `rebaseline_S2` / takenfix references):
    every net's bench against rule bots moves with the table (here -0.7 win points, -0.16 margin for W5f 64/16);
  * the nets' recorded benches (W5f and later) and the paired reference arms of open lanes (diversity, own-seat, Leadership): a lane's
    reference and arm must share the bot version;
  * the rule-bot data generators (the rule-bot moves recorded as targets) if new data should carry v10's answers;
  * BOT_VERSION / MAX_BOT_VERSION (browser, server) only by a separate user decision; the live alpha is not affected by this branch.
* Items 3 and 4 as specified are not recommended. If the Imperial point should go to the Mecatol holder (more human-like), it needs a
  rule bot that also takes and holds Mecatol better; item 3's draft change alone mostly feeds the net seat.

## Files

* `crates/ti4-rule-bot/src/tuning.rs` (knobs, `V10_ITEMS`, `V10_DROPPED`, `v10()`), `objectives.rs`, `lib.rs`;
  `crates/ti4-engine-search/src/agent.rs` (the payment answer, gated by `reserve_round`); `crates/ti4-mcts/src/seats.rs`,
  `crates/ti4-mcts-lab/src/lib.rs` (versions 7-10 accepted).
* `crates/ti4-mcts/src/bin/reserve_trace.rs` (item 2 diagnosis).
* `tools/mcts/rbv10/`: `bench.py`, `run_all.sh`, `run_rest.sh`, `pace_all.sh`, `summary.py`, `rbpaired.py`, `objcount.py`.
