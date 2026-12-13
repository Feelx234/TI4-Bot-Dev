# MCTS hung games (v5d generator, 2026-11-19)

Branch `core-mcts-hung-games-1`. It starts from `core-mcts-turnhorizon-generation-1`, the source of the running `bin-th` binary,
which is a fast-forward of `core-mcts-diversity-1`.

## Symptom

* Some v5d generator workers stayed in one game for good, at 100% CPU.
  * They never wrote a result line.
  * `--game-timeout 1200` never fired.
* Throughput fell from about 1,000 games/h to about 80 games/h.
* 72 table ids were started and never finished (`/root/deploytmp/diversity/v5d/hung.txt`).
  * 12 of them are saved in `hung_tables.jsonl`.

## Diagnosis

* **Reproducible.** Two hung tables were replayed alone with the generator's flags, using `bin-th`:
  * `dve-5069252` (solo, one MCTS seat) stalls after decision 930, the round-5 strategy draft;
  * `dvu-5061848` (twoplus) stalls after decision 504, the round-3 draft.

  Both stall at the same decision in the generator and in the replay.
* **Where it hangs.** A frame-pointer build was profiled with perf. The call chain is:
  `MctsAgent::search` → `Searcher::simulate` → `derive` → `play_on` → `advance_to_tree_decision` / `Position::answer` →
  `tactical::activate` → `Resolver::run_window`.
* **What loops.** Diagnostic prints showed the cycle.
  * The window is After `SystemActivated` (seat 0 activates a system). The seat holds Nav Suite and Flank Speed: two cards
    with different printed names that can be played into that window.
  * A playout inside the search picks the window's action-card slot. This is the repeatable, unlimited, optional reaction
    ability (`reaction_slot`). In round mode the window is a minor question, so the policy's top candidate answers it.
  * The slot then asks which card to play (`Cards(PlayCard)`). The rule-bot delegate declines.
  * Nothing changed, so the window offers the slot again, and the policy picks it again.

  In 4 minutes this ran 207,892 times.
* **A second variant.** `dve-5080817` (solo; the MCTS seat holds Warfare Rider and Diplomacy Rider) hangs the same way in the
  window After `AgendaRevealed`.
  * After every pick the window re-asks the other seats, and the rule bots decline.
  * The guard's first version reset its count on any decline, so it missed this. The guard now counts per seat.
* **Why it slows down.** Every answer replays the open window from the tape, so the cost grows quadratically. Each
  `Position::answer` returns, but the playout never reaches the next tree decision.
  * `max_answers` is 200,000, which the quadratic replay never reaches in practice.
* **Why the timeout missed it.** `--game-timeout` was checked only between the game's decisions, in `driver::play`. This
  loop is inside one decision.
* **The same cycle in the real game.** It is the cycle of the v5c hang of 2026-11-15. `driver::play` has handled it there
  since then: the third identical reaction answer becomes the decline.
  * The search has its own loops, which had no such guard.
* **Classification.**
  * Not an engine rules bug: the engine offers the slot correctly, and declining the card is legal.
  * Not a search spinning on its budget.
  * Not a long game.

  It is a **bot-level infinite answer loop with no progress, inside search playouts**. The policy and the delegate disagree
  about playing a card. It happens only at positions where a seat holds cards of two or more printed names for one window.

## Fix

* **`CycleGuard`** (`crates/ti4-engine-search/src/advance.rs`) watches the answers to reaction questions.
  * It counts, per seat, identical non-decline answers to an equal reaction question.
  * Reaction and card questions may come between them.
  * A question of any other kind resets every seat's count. A seat's own decline resets its count.
  * After `CYCLE_LIMIT` = 16 such answers, the next one becomes the window's decline.
  * A legal run of plays into one window is limited by the cards in hand, so it is far below the limit. A search that never
    cycles is unchanged.
* **Where the guard is used:**
  * `advance_to_tree_decision`, through the new `advance_guarded`, on the delegate's answers;
  * `rollout`;
  * `Searcher::play_on`, which keeps one guard for the whole segment, because the cycle alternates between its minor answers
    and the delegate. It covers the minor answers, the forced answers, and the fake-opponent answers.
* **The deadline inside decisions** (`driver::play` and the `DeadlineGuard` thread-local) is the safety net for any other
  loop.
  * `--game-timeout` is now also checked:
    * in the search's budget loops (`over`, and `timed_out` of turn halving);
    * at every answer of `advance_guarded` and `rollout`;
    * at every step of `play_on`.
  * A decision that ends past the deadline ends the game with `error` = `"timeout: N s in a decision of seat S, ..."`. A search
    error past the deadline gives the same message.
  * The old check between decisions stays and still writes `"watchdog: ..."`.
  * This only acts after 1,200 s, when the game was already lost to the watchdog.
* **`starts.log`** (`bin/mcts_tables.rs`): one `write_all` of `"<id> <unix secs>\n"` under a mutex.
  * Before, `writeln!` wrote unlocked from 12 workers, and lines interleaved: `dve-1dvu-2`, empty lines.
* **`gen_v5d.py`:**
  * `inflight()` regex-splits the ids, so old interleaved lines still parse. It reads only the lines written since the
    current generator started, using the starts.log offset taken at `start()`. Each start time is the line's timestamp; a
    line from an old binary uses the time the watchdog first saw it.
  * Every 60 s, any table in flight for more than `HUNG_S` = 1,500 s is dropped (logged in `hung.txt`), and the generator is
    restarted.
  * This replaces the 15-minute global-silence watchdog.
  * With the fixed binary, a table that would hang ends with a `timeout` result line. The script's watchdog is the last
    resort.

## Tests (targeted)

`cargo test --profile gate -p ti4-engine-search --lib cycle_tests` runs three tests.

* `a_window_cycle_in_a_search_playout_is_declined_by_the_guard` is the regression test.
  * Whole games are played as search playouts, 3 seeds × 5 variants. Every seat, or one seat with rule bots at the others,
    picks the slot and declines the card, like the hung games.
  * With the guard the games end in about 2 s and the guard fires.
  * With the guard disabled (`CYCLE_LIMIT` = `u32::MAX - 1`) the test does not finish in 400 s.
* `the_guard_declines_the_answer_after_the_limit_and_resets_on_other_questions` checks the guard's counting and reset rules,
  including other seats' declines in between.
* `past_the_deadline_a_search_playout_stops_with_a_timeout` checks that a playout past the deadline fails with "timeout", and
  that the deadline is restored afterwards.

* The other 24 lib tests of `ti4-engine-search` were also run. Two quick-game pin tests fail (`the_quick_game_through_the_api...`,
  fingerprint `b24497b0e7e3caf8` instead of `fd54dc6c956758bc`; `a_copy_at_every_question...`).
  * They fail the same way on the base commit `e16261d52`, without these changes, so the stale pin predates this branch.

## Results

Build: `/root/deploytmp/hung/bin/mcts_tables` and `replay_extract`.
* Commit `ac93d2b9c`; mcts_tables sha256 prefix `7878bc424446dfb6`.
* Same recipe as `bin-th`: PGO with the int-31 profile `/root/deploytmp/int31/pgo/merged.profdata`, x86-64-v3, release.
* It has **not** been swapped in.

* **Hung tables.** All 12 saved tables (`hung_tables.jsonl`) were run with the generator's flags (`run_like_generator.sh`, 1
  worker).
  * All 12 finish normally, with no error, in rounds 5-8, in 9-34 s each.
  * With `bin-th` they hang: `dve-5069252` and `dvu-5061848` were checked directly, and the other 10 hung in the generator.
* **The deadline alone.** An intermediate build had the guard without per-seat counting. On `dve-5080817` it ended the game at
  exactly 1,200 s with `error` = `"timeout: 1200 s in a decision of seat 3, 1204 decisions, round 5"` and freed the worker.
* **The other 60 ids of `hung.txt`** were recovered from `tables.bak*` and `new*.jsonl` and run with the final build:
  all 60 finish with no error, at most 67 s each and 18 s on average.
  * Many of them were probably innocent. The old global-silence watchdog dropped every table in flight, not only the stuck ones.
* **Identity.** 20 live v5d tables (`/root/deploytmp/hung/ident/tables20.jsonl`) were played by the new build and by `bin-th`,
  with the generator's flags, at bot version 10.
  * The set covers all 7 table types: 14 picked by `ident_pick.py` and 6 with fake-opponent (dve) seats.
  * Result lines: 20/20 identical on every field except timings.
  * Answer-log lines: 20/20 identical.
  * Shard directories: 20/20 byte-identical.
  * `ident_compare.py` now also leaves out the fake-opponent timers (`engine_share`, `eval_share`, `ms_per_search`,
    `sims_per_s`).

## Swap-in (when decided)

1. Copy `/root/deploytmp/hung/bin/{mcts_tables,replay_extract}` to a new directory, never over the running `bin-th`.
2. Restart `gen_v5d.py` from this branch, with `GEN_BIN` pointing at that directory. The new script reads both the old and the
   new `starts.log` format.

Old `starts.log` lines (without a timestamp) are ignored after a restart, because only lines written since the generator's
own start are read.
