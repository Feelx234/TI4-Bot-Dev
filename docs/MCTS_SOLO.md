# MCTS solo line (core-mcts-solo-1)

User idea (Felix, 2026-11-13): one actual bot against three DUMMIES that do nothing but activate systems and play strategy cards, with the dummies' behaviour learned from real
games, and a TIME objective: minimise the time until the actual seat's 10th VP. First stage (user, same day): ONE faction, ONE starting position (Sol at place 0), speaker as the seed
draws it. Later: the four factions x four places (24 seatings), then two actual seats on opposite homes against two dummies.
Nothing here changes a bot version or a product rule; every switch is off by default (`dummy(...)` seat spec, `--trace-play`, `--time-gamma`).

## What was built

| piece | where |
|---|---|
| fractional-round CLOCK, win stamp, per-round counters, VP-milestone clocks | `crates/ti4-engine-search/src/dummy.rs` (`Clock`), kept by `Position` (copied by `fork`; hooks `clock_pre`/`clock_post` in `position.rs::resume`) |
| dummy seat (draft, card timing, pass timing, filler tactical actions, extra tokens) | same file (`answer`, `Tables`, `DummyCfg`), called from `RuleBotAgent::decide` (so the search's forks answer dummy seats the same way) and `default_tree` (a dummy's questions are never tree nodes) |
| seat grammar `dummy(src=net|rule,tables=PATH,timing=table|flat|asap,tokmin=N,tok=+N,follow=0|1,dseed=N)` | `crates/ti4-mcts/src/seats.rs` (`DummySpec`) |
| trace of real games (`--trace-play`: draft picks, every own action-menu answer, round-start token pools, secondaries followed) and result fields `win`, `vp_end`, `vp_t`, `speaker`, `homes`, `dummy` counters | `mcts_tables`; trace -> tables: `tools/mcts/solo/make_tables.py` (committed tables `tools/mcts/solo/tables_{net,rule}.json`) |
| solo tables / report / factor breakdown | `tools/mcts/solo/make_solo.py`, `solo_report.py`, `solo_factors.py` |
| time target for the recorder (`--time-gamma G`) | `Recorder::finish_time` (`selfplay.rs`) |

## The clock

`t = (round - 1) + f`, f in [0, 1), computable for ANY position from counters the position keeps (so a net can be trained to predict it):

| phase | f | why |
|---|---|---|
| strategy | 0.00 - 0.08 = 0.08 x (draft picks made / 8) | small, fixed slice |
| action | 0.08 + 0.72 p; p = a / (a + N_r / 4) with a = the seat's own non-pass action-menu answers (tactical, strategic, component) this round, p = 1 once the seat has passed | the actual seat's own progress, monotone, no table needed; N_r = mean such answers per seat-round (468 rule-bot games: 5.1, 5.3, 5.7, 6.0, 6.1, 6.2 for rounds 1-6) |
| status | 0.86 (the scoring comes first: objectives, then token gain, ready, ...) | a win here is stamped 5.86, e.g. for round 6 |
| agenda | 0.96 | |

A win is stamped at the moment the 10th VP is gained (the position's `finished` flag after the answer): `win = {seat, round, phase, acts_round, acts_total, t}`. Second clock (cross-check): the
seat's cumulative own non-pass actions (`acts_total`, also `acts_total` per seat in every result line). `vp_t[seat]` holds the clock at which the seat first reached VP level 1, 2, ... (kept for every
game up to the seat's final VP, the dense uncensored labels of the milestone clocks).

## Dummy behaviour (what is passive, what is learned)

* Draft: from the table of real games, per round (1..6+, thin cells pooled) and the pick's place in the round's draft (0..7), the rate at which real seats took each card when it was available (smoothing +0.2/+2; back-off r|p -> p -> r -> all when the cell saw < 30 offers). Source parameter `src=net` (default: te-s3 and ck3 4-net games) or `rule`.
* Card play and pass: each (seed, seat, round) draws a PASS turn P from the table of the round (>= 3) and a PLAY turn per card from the card x round table, restricted to turns < P. The dummy takes filler tactical actions until a card is due, plays cards at their turns, passes at P. Extra tactical tokens (`tokmin`, default: topped up to 10 at every round start, `tok=+N` adds N more) make sure tokens never decide the timing: THE PASS TABLE decides how many tactical actions a dummy takes, so the table's action phase has the length of real games.
* Filler tactical action: a uniformly random legal activation (the old bench activated an empty system and moved nothing; here the engine's legal list decides), no movement ever (`Done`), nothing built, no combat unless the actual seat's units sit there (then the engine's own combat questions go to the dummy: the rule bot answers the forced ones).
* Everything optional is declined: scoring (dummies score nothing; VP of the dummies are reported), Imperial's point, votes (abstain), secondaries (`follow=0`), technologies, builds. Forced questions without a decline option (token splits, Politics' speaker, hand-limit discards, hit assignment) stay with the rule bot.
* Dummy draws are hashes of (game seed or `dseed`, seat, round, what, index), NOT positions in a sequence, so two different nets on the same seed face the same dummy picks / play turns / pass turns when the situation is the same.
* Search: inside forks the dummy answers as above (not as a max^n rival): the search seat knows the dummies are passive. Their components never enter the value that is maximised.

RESULTS_PLACEHOLDER
