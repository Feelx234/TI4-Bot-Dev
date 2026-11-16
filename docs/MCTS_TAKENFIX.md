# MCTS_TAKENFIX: the rule bot's reaction-slot memory belongs to the position

Branch `core-mcts-takenfix-1` (off `core-mcts-diversity-1`). Found by the W5f hindsight review (`docs/MCTS_WEAKNESS2.md`, "Side finding").

## The bug

`heuristics.rs::window_cards` (v9 `window_cards` knob) takes a reaction window's card slot **once per event** (`TAKEN`, a thread-local
list of `(seat, event id, round, event type)`), so a window that re-offers its slot after a declined card choice cannot loop. The list
was a **thread-local shared by everything on the thread**: the real game and every search fork (opponent nodes, rollouts, leaf playouts).
`RuleBotAgent::pick` restored the movement memory (`GATHER`/`PILE`) from the position before each answer, but not `TAKEN`. A playout that
passed a window marked its slot as taken; when the real game reached the same event (same event id and round, same seat) the real seat
found the slot "already taken" and declined Parley, Shields Holding, Sabotage, Reparations and the like. Consequences:

* every bench / data game with a searching seat: the rule opponents' reactions (and the rule bot's answers for the net's own reaction
  windows) depended on the net's search history (sims, seeds, tree reuse);
* a pure rule-bot bench was also affected, much less: the list outlived the game on a worker thread (event ids restart every game);
* `DOCK_PENDING` (the staged production knob D, "next activation takes a dock system") had the same shape and the same leak.

## The fix

`ti4_rule_bot::backward::Memory` was a tuple `(gather, pile)`, kept **per position** by the search (`Position::bot_memory`, copied into
a fork, replaced by the answer's `Decision::memory`, put back by `backward::set_memory` before every rule-bot answer). It is now a
struct `{ gather, pile, taken, dock_pending }`; `memory()` / `set_memory()` carry `TAKEN` and `DOCK_PENDING` as well. So:

* a fork starts from the real game's memory (a copy), writes only into its own position's memory, and the real game's memory persists
  across its own sequence of questions only. The thread-local is just the working copy of the one decision being made;
* the anti-loop guarantee is intact (the memory still records the slot per `(seat, event id, round, event type)` and travels with the line of
  play: a re-offer after a declined card choice finds it). The hang guard in `MctsAgent::decide` (core-mcts-tokensplit-1 `d60c057a0`) and
  the watchdog are untouched;
* `Position::same_as` / `differences` compare `Memory` (now with the two new fields), so two lines that differ in taken slots are not merged.

Only the harness paths that call `RuleBotAgent::pick` (`decide`) matter here, and they all call `set_memory` first. Not changed: the
product server calls `choose_explained_view` directly (one live game per request; there `TAKEN` stays a thread-local, as before: the
product has no search).

## Tests

* `ti4-engine-search` `taken_tests::a_search_fork_does_not_change_the_real_games_rule_bot_answers`: Learn-to-Play-PoK te game (seed 1,
  `mcts_spec`), bot v9, four seeing rule bots; before every third real answer a fork (`fork_search`) plays 40 questions. The answers must
  equal those of the game without forks. **Fails on the old code** (restore of `taken`/`dock_pending` commented out: the games leave each other
  at the first leaked reaction window and end with 1610 vs 1348 answers), passes now.
* `taken_tests::the_taken_slot_memory_travels_with_the_position_not_the_thread`: `memory()`/`set_memory()` round trip.
* `ti4-mcts` `tests/taken_search_history.rs`: a rule-bot game with a discarded `MctsAgent::search` before every 5th tree question
  (8 simulations) against the same game with no search: identical answer sequences (two budgets: 0 and 8; the net seats of the benches
  answer by their search, so the rule-bot answers are what must not move).
* the heuristics unit test of `slot_taken`/`remember_slot` is unchanged.

## Process-global state in the rule bot and the MCTS crates

| state | where | what | leaks search -> real game? | action |
|---|---|---|---|---|
| `TAKEN` | `rule-bot/heuristics.rs` | reaction slots taken per event | **yes** (this bug) | now in `Memory`, per position |
| `DOCK_PENDING` | `rule-bot/lib.rs` | "next activation takes a dock system" (knob D) | **yes** (same shape; only with `prod_dock_activation`, a staged knob) | now in `Memory` |
| `GATHER`, `PILE` | `rule-bot/backward` | the movement memory ("movement memory in replay" of the random audit) | no: already per position (`Position::bot_memory`, restored before every answer). Replay with no agent does not advance it (known, `docs/MCTS_RANDOMAUDIT.md`: replay-only tools, no game is played) | none |
| `MEMO` | `rule-bot/backward` | verdict cache of ONE decision, keyed by the view's address, scope restored | no (scoped and restored) | none |
| `CURRENT` (tuning), `GATE`, `LEAD_MULTI_PLACES` | `rule-bot/tuning.rs` | per-thread knob set / seat gate, set by the harness before a table | no: configuration; the gate is set by the harness per decision of the seat under test, not by playouts | none |
| `objectives::ENABLED` | `rule-bot/objectives.rs` | process flag set from the command line | no (config) | none |
| `home_guard`, `home_last_ship` | `tuning.rs` / `lib.rs::home_guard_keep` | a knob, not memory: the function reads the view only | no | none |
| leadership memory | `lead_multi_for`, `LEAD_LOG` | per-table flags / bench log (`set_lead_log`) | flags: config. The log is written by forks too (documented as "only for tables of rule bots alone") | none (bench diagnostic) |
| `FB_COUNTS`, `speed::{HASHES,KEYS,PAUSED}`, `waste::{CTR,METER,LAST}`, `eval::{REACH_LOG,REACH_PARENT}`, `prodplan::LOG` | `ti4-mcts` | counters and logs | write-only statistics; no decision reads them | none |
| `eval::{OWN_SEAT, LEAF_VEC, TIME_MIX}` | `ti4-mcts/eval.rs` | the searching seat / the leaf vector / the time mix, set by the root of a search | read only by the evaluator of that search; set again at every root | none |
| `diversity::{TABLE_XP, XP_LOG}` | `ti4-mcts/diversity.rs` | per-table exploration settings (set once per table), a log | no (config / log) | none |
| `seats::{BOT_VERSION, OVERRIDES}`, `prodplan::{EXPLORE_*}`, `waste::METER_ON` | `ti4-mcts` | process config from the command line | no | none |

The review's three other deep-trace divergences at a net Move/Menu question ("another shared state, not identified") are not explained by
anything in this table: all statics that decisions read are config or per-position. They may be search-internal randomness (the deep
trace uses another simulation count and so another tree) rather than shared state; not investigated further.

## Impact (what was affected)

Measured on this branch with a search-like fork (a `fork_search` playing 40 questions before every third real answer, four seeing rule
bots v9, te games, seeds 1-4), old code against the fixed code: the games with and without forks separated at answer **~300 (seed 2: 303),
167 (seed 3), 240 (seed 4)**, seed 1 earlier still; all four games differ (about round 2-3 of ~1500 answers), and after that point
everything differs (the leak changes a reaction, hence the game). So essentially **every game with a searching seat and v9 rule bots
differed from the fixed play from round 2-3 on**; the deep-trace review saw the same (9 of 12 games left the bench game at a reaction
window, first divergence at answer 285-1418). Affected: all benches/leagues/data with a searching seat and `--bot-version 9` (W5f H and S
benches, ck9-style benches, the S opponents' reactions). Not affected: bot versions < 9; recorded answer logs (below). How much the win
share moved is **not measured** (needs a before/after bench; old build = `core-mcts-diversity-1`). The sign is not clear: the opponents
now play Parley/Shields Holding/Sabotage/Reparations as designed (stronger), and the net's own delegated reaction windows are no longer
suppressed by its own search (stronger for the net).

## Rule-bot version

`BOT_VERSION` stays. This is a bug fix inside the version-9 staging (v9 has not shipped): the v9 heuristic `window_cards` now behaves as
designed. Rule-bot answers of versions 1-8 are unchanged (they have no taken-slot memory; `DOCK_PENDING` is off in every shipped version).
Recorded games are unaffected: answers are logged, replays do not run the bot (see the replay check below).

## What main must re-baseline

* every bench / league / generation result produced with a **searching seat and rule bots v9 with `window_cards` on** (the W5f H and S
  benches, ck9-style benches): the rule opponents (and the rule bot's answers for the net's own reaction windows) now play their reaction
  cards as designed, so the opponents get slightly stronger and the net's reaction answers change;
* training data generated with v9 rule seats while a net searched (the shards' rule-seat answers are fine as labels of what was played, but
  the distribution of reactions in the games changes);
* the "before/after S bench of W5f" row 1 of `MCTS_WEAKNESS2.md` can now be run: it is this fix against the old build.
* nothing for bot versions below 9, and nothing for a bench with no searching seat apart from the cross-game leak noted above.

## Checks

* `cargo test -p ti4-rule-bot`: 209 passed. `cargo test -p ti4-mcts` (lib, tests incl. `taken_search_history`, `games`): all passed.
  `cargo test -p ti4-engine-search --lib -- taken_tests`: 2 passed. Note: `tests::the_quick_game_through_the_api_is_the_product_quick_game`
  and `tests::a_copy_at_every_question_of_the_quick_game_resumes_identically` of `ti4-engine-search` fail on this branch on a stale
  fingerprint constant (`QUICK_FINGERPRINT`, the blind bot uses no memory, so not this change); not re-run on the base commit.
* Replay of 20 v5 games at rules 36 (`/root/deploytmp/diversity/v5/answers.jsonl`, first 20 lines of rules 36) with the new
  `replay_check` bin (`replay_check --answers LOG --rules 36 --max 20`): all 20 replay to the logged end digest (ok 20, bad 0). The answer
  logs hold the answers, so they are unaffected by construction.
* Smoke at rules 37: `mcts_tables --bot-version 9`, one net seat (ck8, 16/8 sims) + three rule seats, 4 games (seeds 7000000-3, the net
  at each place), te cards: all finished, 0 errors, `rules_version` 37 in the answer log.
* Not run: the heavy gate (never), a before/after bench (see Impact).
