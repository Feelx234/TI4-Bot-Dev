# MCTS speed: the game core (2026-11-17, branch `core-mcts-core-speed-1` off `core-mcts-diversity-1`)

Scope: the engine side of a search game: core state (`ti4-engine-core` state and containers), step/apply (`driver`, `kernel`), the
legal-option windows, fork/clone/drop of positions (`ti4-engine-search`), the live `Env` (`ti4-engine` = `crates/ti4-engine-next`),
state hash and render. The rule bot is another lane (`core-mcts-rulebot-speed-1`): no rule-bot file is touched here. Light work only
(1-2 cores, nice 10, 4-table profiles, 20-table checks; no bench, no heavy gate, nothing pushed). Work files:
`/root/deploytmp/corespeed/` (`run.sh`, `prof.sh`, `ab.sh`, `cmp.py`, `kinds.py`, `core.py`, `callers.py`, the stacks `pbase.txt` /
`pn2.txt`, the result folders `out/`); the target dir is deleted.

## Answer first

* The core (every sample without a rule-bot or an evaluator frame) is 35 % of a W5f 64/16 game. Inside it the engine call
  (`Position::call`) is 21.7 %, the clones and drops of `CoreState` 6.4 %, the rebuild of the live `Env` 2.5 %, the play facts 1.2 %.
* Five exact changes are in: **-2.5 % instructions, about -5 % cycles and CPU per game** (pairs of alternating runs: -4.4 to -5.4 %),
  the segment between two tree questions **365 -> 325 us per simulation (-11 %)**, simulations per second of search time **+6 %**
  (1,403 -> 1,491). 20 tables (5 per seat) are byte-identical to the base binary: result lines and answer logs.
* What is left in the core is mostly the rollback design of the drivers: every engine call clones the state 4 to 6 times. The clone
  is now cheaper (4.1 -> 2.9 % of a game, drop 2.3 -> 1.3 %); removing the clones is a large change (section 3, items 6-8).
* Render and state hash cost nothing in a search (0.0 % inside searches; `state_hash` is not called). Allocation in the core is
  2.1 % spread over more than 40 call sites, none above 0.1 %.

## 1. Profile

Method. W5f at `sims=64/16,m=8,gumbel=0,lead=product,hgate=1,reach=1` against 3 rule bots v9, S2 flags, tables
`b960-w5f-{0,25,50,75}` (one per seat), one worker, nice 10, box at load 14-17. Build of this branch's base with symbols and frame
pointers (`-C target-cpu=x86-64-v3 -C force-frame-pointers=yes`, release profile, no PGO), `perf record -g` at 1,999 Hz, 34,086
samples. The top-down split of `docs/NET_REVIEW.md` is reproduced (segment 43.2 %, engine step 20.2 %, fork/clone 5.3 %, drop 2.2 %).
The split by decision kind comes from a profiling-only patch (not committed): `MctsAgent::search` calls itself through one
`#[inline(never)]` function per tree kind (`kind_marker_<kind>`, each with a distinct body so that the linker does not fold them), and
`kinds.py` reads the kind from the stack. Rows are inclusive and overlap (a clone inside `settle` counts in both).

Share of the game's CPU, percent of all samples, base binary:

| function | all | menu | activate | move | score | secondary | other kinds | outside search |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| all samples of the kind | 100 | 26.3 | 15.8 | 9.9 | 6.3 | 11.5 | 15.3 | 14.9 |
| **core: no rule-bot and no evaluator frame** | 35.41 | 9.12 | 6.56 | 5.01 | 1.51 | 3.04 | 5.15 | 5.02 |
| engine call (`Position::call`) | 21.71 | 5.94 | 4.49 | 3.22 | 0.93 | 1.97 | 2.85 | 2.31 |
| &nbsp;&nbsp;`Driver::settle` (run an op, snapshot, roll back) | 12.61 | 3.37 | 2.97 | 2.02 | 0.48 | 1.00 | 1.51 | 1.26 |
| &nbsp;&nbsp;`advance_aftermath` (combat, invasion) | 6.50 | 1.75 | 1.96 | 1.64 | 0.00 | 0.20 | 0.35 | 0.60 |
| &nbsp;&nbsp;`advance_ask` (turn menus) | 4.83 | 1.55 | 0.58 | 0.50 | 0.06 | 0.56 | 1.11 | 0.47 |
| &nbsp;&nbsp;`advance_job` (turn flow) | 4.83 | 1.37 | 0.65 | 0.49 | 0.32 | 0.62 | 0.91 | 0.48 |
| &nbsp;&nbsp;`advance_tactical` | 4.31 | 1.27 | 1.26 | 0.60 | 0.00 | 0.32 | 0.42 | 0.45 |
| &nbsp;&nbsp;`Resolver::run_window` (event windows; self 1.2) | 3.14 | 0.90 | 0.80 | 0.57 | 0.11 | 0.20 | 0.30 | 0.27 |
| &nbsp;&nbsp;movement ask (`SeatReach::new`, `search_path`) | 1.58 | 0.38 | 0.44 | 0.29 | 0.00 | 0.08 | 0.16 | 0.23 |
| &nbsp;&nbsp;`advance_secondary` / strategic | 1.53 | 0.33 | 0.01 | 0.03 | 0.02 | 0.41 | 0.47 | 0.26 |
| &nbsp;&nbsp;production options (`rules::production`) | 1.51 | 0.46 | 0.26 | 0.12 | 0.03 | 0.21 | 0.24 | 0.20 |
| &nbsp;&nbsp;play facts (`LazyPlays`, `play_facts`) | 1.21 | 0.34 | 0.26 | 0.25 | 0.03 | 0.09 | 0.12 | 0.13 |
| &nbsp;&nbsp;status and scoring windows | 0.65 | 0.12 | 0.12 | 0.11 | 0.19 | 0.01 | 0.00 | 0.09 |
| `CoreState::clone` (self 3.2) | 4.14 | 1.18 | 0.73 | 0.52 | 0.18 | 0.44 | 0.65 | 0.44 |
| `CoreState` drop | 2.27 | 0.51 | 0.38 | 0.31 | 0.12 | 0.22 | 0.37 | 0.35 |
| `Env` build (`env_with_plays_uncached`) | 2.51 | 1.00 | 0.49 | 0.24 | 0.30 | 0.07 | 0.33 | 0.07 |
| combat texts minted per run (`combat_texts`) | 1.18 | 0.30 | 0.19 | 0.17 | 0.06 | 0.10 | 0.22 | 0.15 |
| determinise | 1.20 | 0.31 | 0.11 | 0.18 | 0.03 | 0.16 | 0.40 | 0.01 |
| ask of the open window at a run's start | 1.01 | 0.25 | 0.20 | 0.15 | 0.00 | 0.12 | 0.20 | 0.09 |
| `Position::fork` | 0.52 | 0.16 | 0.10 | 0.06 | 0.01 | 0.09 | 0.10 | 0.00 |
| position and tree drop | 0.51 | 0.07 | 0.08 | 0.11 | 0.01 | 0.01 | 0.09 | 0.15 |
| allocator self inside the core samples | 2.55 | 0.72 | 0.51 | 0.32 | 0.10 | 0.26 | 0.37 | 0.28 |
| for scale: rule bot (other lane) | 24.34 | 4.55 | 2.66 | 1.17 | 3.28 | 2.15 | 1.19 | 9.33 |
| for scale: evaluator (encode + net) | 40.25 | 12.67 | 6.57 | 3.71 | 1.52 | 6.35 | 8.93 | 0.50 |

Read by kind:

* **Activate and move** are core-heavy: 42 % and 51 % of their own samples are core. The simulation after an activation or a move
  plays the tactical action to its end (movement, combat, invasion): `advance_aftermath` + `advance_tactical` are half of their core
  time, and each of those calls takes the rollback snapshots.
* **Score** is expensive because of the rule bot, not the core: 3.28 of its 6.3 points are rule bot (the delegated status phase and
  the next round's strategy picks), the core is 1.5.
* **Menu** has the largest absolute core time (9.1 points) only because it has the most simulations.

Inside `CoreState::clone` (`perf annotate`): the function is field by field, 2.7 KB of state moved and about 50 atomic reference
counts after this lane's change (about 150 before: 25 board chunks, 8 players, up to 64 + 64 texts of the two code-table suffixes);
37 % of its time sits behind the `lock inc` instructions, 56 % in the moves. `Pending` is a deep clone inside it (0.84 %).
An engine call clones the state in `advance_job` (a fresh job), `advance` (the rollback of the call), `arm_plays` (the play facts'
position), `Driver::settle` (once per op of its loop) and `suspend` (the remembered question): 4 to 6 clones and as many drops per call.

## 2. Changes made (all exact)

| # | change | where | saving, % of a game's cycles | why it is exact |
|---|---|---|---:|---|
| 1 | The ability-id memo is shared with a warm fork instead of starting empty | `Render::fork_warm`, `Render::ability_id_memo` (`crates/ti4-engine-next/src/render/mod.rs`) | 2.1 (`Env` build 2.51 -> 0.40) | An id in the memo is `Render::code(text)` of the parent, and the fork's code table continues the parent's, so interning the text again in the fork returns that code and changes nothing. The fork read an empty memo before: every fork whose line changed a leader's status (the `Env` key) formatted and interned about 300 ids again |
| 2 | The play facts are not computed for a reaction card that does not read them | `reaction_slot::can_matter` (`ti4-engine-core`) | 0.55 | The PDS and space dock forms (`own`) are read by Infiltrate alone (`reaction_can_matter_with`); the facts are a pure function of the position the call started from (`LazyPlays`), so not asking for them changes no later read |
| 3 | The roster of the play facts is read without computing them: `Plays::roster()` at 21 call sites | `kernel/ability.rs`, `driver/turn/*`, `driver/windows/*`, `driver/agenda/close.rs`, `rules/*` | 0.3 | The provider's facts carry the roster of `PlaysSource` (its documented contract, already used by `AdapterFacts::provider_roster`), and `None` altogether when there is none; a value already computed is read as before. Test `the_roster_of_the_facts_is_read_without_computing_them` compares both by pointer |
| 4 | The suffix of a code table is shared by clones (`Shared<Vec<..>>`) | `containers/interner.rs` | 2.2 together with 5 (clone 4.14 -> 2.92, drop 2.27 -> 1.31) | Copy on write: `intern` copies the suffix before it pushes; codes, `==`, `extends` and the `Debug` text (which `state_hash` prints: `len`, `local`) are unchanged. `Texts::compact` is never called outside tests, so every clone copied up to 64 `Arc`s per table and every drop released them |
| 5 | The board's two chunk tables and the seat table are shared by clones (`Shared<[Cow<..>; N]>`) | `containers/chunked.rs`, `state/players.rs`, new `containers/shared.rs` | see 4 | Copy on write at the table and then at the cell; `Debug` and `==` read through. 33 counts per clone and per drop become 3; the first write after a clone pays what the clone paid before |

Per-item savings are the difference of the two profiles (base and changed binary, same tables), scaled by the evaluator's samples,
which no change touches. They sum to 5.2 %, the measured cycle saving is about 5 %.

The browser build keeps the old layout: `Shared<T>` is the value inline for `wasm32` and the fork's memo starts empty there (the
same split as lane A's `intern_hinted`), because the raw size budget has no margin. The cargo output of `ti4-wasm`
(`wasm-release`, before `wasm-opt`, which is not installed in this worktree) is 8,188,223 bytes against 8,188,438 at the base
(-215; gzip -84). A first version without the split was +2,155 bytes.

Tried and dropped: **eight `Env` templates per `Render`** instead of one. The key is the leader statuses of all seats, which take
many combinations: the misses went from about 1,330 to 1,009 in 4 games, and with change 1 a miss costs 75 us instead of 300 us, so
the extra templates were worth 0.17 %. Not worth a change to a path the live game also runs.

## 3. Speed-ups ranked (saving x safety)

| # | item | saving, % of a game | exact? | effort | status |
|---|---|---:|---|---|---|
| 1 | Ability-id memo shared with warm forks | 2.1 | yes | hours | **done** |
| 2 | Code-table suffix, board chunk tables and seat table shared by clones | 2.2 | yes | hours | **done** |
| 3 | Play facts not computed for cards that do not read them; roster without the facts | 0.85 | yes | hours | **done** |
| 4 | Cold slices behind one copy-on-write cell each: `Decks` (152 B, 9 counts), `CardZones` (5 counts), `Objectives`, `AgendaState`, `StrategyState`, `ExploreState`, `TradeState` (1.6 KB of the 2.7 KB, about 25 of the 50 counts). The slice accessors exist (`decks()` / `decks_mut()`); about 200 direct field uses must go through them | 1 to 1.5 | yes (same argument as 2) | 1-2 days | proposed |
| 5 | `Pending` shared per field (`stack: Vec<Window>` 160 B each, `staged: Vec<EventRec>` 232 B each, the resolver state): a deep clone today | 0.8 | yes | 1 day (many writers) | proposed |
| 6 | Fewer clones per call: `advance`'s rollback copy and the first snapshot of `settle` are the same position; `arm_plays` could take that copy instead of its own; `advance_job` + `advance` nest two rollbacks | 0.5 to 1 | yes if every error path is kept | 1-2 days, careful | proposed |
| 7 | One `AbilityTable` per call instead of a clone per driver and per run (`Env` clone in `begin_run`, `table_at`): the per-call facts (`plays`, `combat`) in a side struct, the table behind one `Arc` | 0.5 | yes | 1-2 days | proposed |
| 8 | Rollback without a snapshot: an undo journal of the writes of one op, or snapshot only the slices an op's footprint writes (the footprints exist for the lends). This is what removes the clones and drops for good | 3 of the remaining 4.2 | yes in principle | weeks, every write path | doc only |
| 9 | The question of the open window is derived at the start of a run and again by the call that answers it (`ask_ask`, `ask_tactical`, `ask_aftermath`: 1.0 %); keep it with the position as the nested question is kept (`Asked`) | 0.5 to 1 | yes if keyed by the position | days | proposed |
| 10 | Movement question: `SeatReach::new` per ask (1.6 %). The encoder's reach cache (`ti4-mcts-features` `reach_cache`, key `ReachFacts`) answers the same route search; a shared cache in the core serves both | 1 here, more in the encoder | yes with the existing key (`TI4_REACH_CACHE=verify`) | 2-3 days, shared with the net lane | proposed |
| 11 | Combat texts minted at every run (1.0 %): only a run that opens a combat or a space cannon window reads them. Lazy minting changes the order in which codes are minted, so code numbers, the materialised position and `state_hash` change | 0.8 | **no**, unless all texts are minted once at the game's start (then a format change of old positions) | days | doc only |
| 12 | `Resolver::run_window` (3.1 %, self 1.2 %): per event every registered ability's condition runs; a per-seat mask "holds a card of this timing" would skip most reaction slots | 1 | yes only if the mask is derived from the same condition | days | proposed |
| 13 | `Env` built per changed leader status (0.4 % left): build the registry per seat and join | 0.3 | yes | days | doc only |
| 14 | Smaller records: `EventRec` 232 B, `Payload` 216 B, `Window` 160 B, `Invasion` 472 B are moved by value (libc `memcpy` is 4.2 % self time in the core samples) | 1 to 2 | yes | large (the payload is used everywhere) | doc only |
| 15 | Allocation: 2.1 % allocator self time in the core, over more than 40 sites; the largest (`Vec` growth in `registry`, `Sx::emit`, `Log::push`) are 0.05 to 0.1 % each | under 0.5 | yes | not worth it site by site | rejected |
| 16 | Render and hashing in a search | 0 | | | nothing to gain: the delegated rule bot's render is 1.7 % and belongs to its lane; `state_hash` (a `Debug` print) is not called in a search game |

A 5 % speed-up is worth about +0.3 win points if spent on simulations (`docs/NET_REVIEW.md` section 2): this lane is for
generation throughput and latency, not for strength.

## 4. Measurements

Binaries: `base` = `core-mcts-diversity-1` head (`8df658160`) with the kind-marker patch; `n3` = this branch's head, no patch. Both
`x86-64-v3` with frame pointers, release profile. One worker, nice 10, `perf stat -e instructions:u,cycles:u`, runs alternating.
The box was loaded, so instructions are the deterministic number and the cycle pairs the honest one.

| 20 tables (`t20.jsonl`: b960-w5f ids 0-4, 24-28, 48-52, 72-76; 98,488 simulations) | base | n3 | change |
|---|---:|---:|---:|
| instructions | 674.1 G | 657.3 G | -2.5 % |
| cycles, pair 1 / pair 3 (pair 2 ran beside a test build) | 294.0 / 308.1 G | 278.8 / 294.6 G | -5.2 / -4.4 % |
| CPU seconds per game, pair 1 / pair 3 | 4.24 / 4.44 | 4.01 / 4.31 | -5.3 / -3.0 % |
| search wall per simulation, pair 1 | 713 us | 671 us | -5.9 % |
| of it the segment (engine + rule bot) | 365 us | 325 us | -10.9 % |
| of it the evaluator | 347 us | 345 us | |
| simulations per second of search time, pair 1 | 1,403 | 1,491 | +6.2 % |

4 tables, 4 alternating pairs (base against the same changes with the marker patch): instructions 115.00 -> 111.94 G (-2.7 %),
cycles median 49.6 -> 46.9 G (-5.4 %), CPU 14.19 -> 13.42 s (-5.4 %).

Segment per simulation by kind (`TI4_MCTS_SPEED=1`, 20 tables, pair 1; the evaluator's time is unchanged in every kind):

| kind | simulations | base, us | n3, us | change |
|---|---:|---:|---:|---:|
| menu | 31,792 | 363 | 327 | -10 % |
| activate | 13,264 | 456 | 402 | -12 % |
| move | 8,992 | 608 | 533 | -12 % |
| score | 3,472 | 874 | 787 | -10 % |
| secondary | 16,272 | 256 | 233 | -9 % |
| closing | 7,688 | 306 | 272 | -11 % |
| draft | 7,344 | 149 | 130 | -13 % |

Profile after (30,375 samples against 34,086): core 35.4 -> 30.5 % of the samples, engine step in the segment 20.2 -> 16.8 %,
fork/clone 5.3 -> 4.1 %, position drop 2.2 -> 1.1 %.

## 5. Exactness

* **20 tables against the base binary** (5 per seat): every field of the result lines except the timing ones (`cpu_s`, `seconds`,
  `speed`) and every answer-log line byte-identical (`cmp.py`; 103,237 bytes of answer logs, 98,488 simulations on both sides).
  Checked for the final binary and for both intermediate ones; a second base run is identical to the first.
* The answer-log format, the replay path and the core's determinism are untouched: no rule, no order of evaluation and no stream
  changes; the changes are representation (4, 5), a memo carried over (1) and values not computed that nothing reads (2, 3).
* Tests (targeted, no heavy gate): `cargo test -p ti4-engine-core --lib` 506 passed (new: `containers::shared`,
  `a_clone_shares_the_suffix_and_a_new_text_stays_in_its_lineage`, `a_clone_shares_the_chunk_table_until_a_write`);
  `cargo test -p ti4-engine --lib -- live::plays live::env render::` 30 passed (new:
  `the_roster_of_the_facts_is_read_without_computing_them`); `cargo test -p ti4-engine-search --lib` 15 passed, 2 failed, and the
  same 2 fail at the base: `the_quick_game_through_the_api_is_the_product_quick_game` and
  `a_copy_at_every_question_of_the_quick_game_resumes_identically` compare the quick game's fingerprint with a constant
  (`QUICK_FINGERPRINT` `fd54dc6c956758bc`) that `core-mcts-diversity-1` no longer plays. Both sides of this lane give the same
  fingerprint `b24497b0e7e3caf8` (a chain over the state hash of every step, with and without a fork at each of 3,000+ questions),
  which is one more identity check; the stale constant is not this lane's to change (it belongs with the rule-bot change that moved it).
* `cargo build -p ti4-wasm --target wasm32-unknown-unknown --profile wasm-release` builds, 215 bytes smaller than the base.
  Not run: `wasm-opt` and `scripts/wasm-size-gate.mjs` on the shipped file, the server build, PGO.

## 6. Notes for the other lanes

* Shared code that is hot and was left alone: `CoreRules::search_path` (route search: 5.8 % under the encoder, 0.9 % in the
  segment; the rule bot calls it too), `Position::rendered` (the delegated rule bot's question, 1.7 % in the segment),
  `advance_to_tree_decision` / `RuleBotAgent` in `ti4-engine-search/src/agent.rs` (not touched).
* Changes 2 and 3 also run in the live game and in the rule seats' steps (outside a search the play facts were 0.13 %).
* The generator's PGO profile predates these changes; refresh it when the branch is merged (`build_pgov3.sh`).
