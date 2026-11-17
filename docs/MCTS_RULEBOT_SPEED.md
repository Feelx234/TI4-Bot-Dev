# Rule bot and search segment: speed review (2026-11-17, branch `core-mcts-rulebot-speed-1` off `core-mcts-diversity-1`)

Scope: the rule bot (`crates/ti4-rule-bot`, its typed view `crates/ti4-rule-bot-typed`, called through
`ti4_engine_search::agent::RuleBotAgent`) and the search "segment" (`Searcher::derive`: fork, engine step to the next tree question,
the rule bot's answers to the questions that are not searched, render, drop). Light work only: 2 cores at nice 10, 20 tables, no
bench, no heavy gate, nothing pushed. Work files: `/root/deploytmp/rulebotspeed/` (`incl.py`, `cc.py`, `tree.py` over the existing
stacks, `run.sh`, `attr.sh`, `runs/`); the build directory `/root/deploytmp/rulebotspeed-target` is deleted.

## Answer first

* Six exact changes in the rule bot are in: **9.1 % fewer instructions per game in the release build (855.6 G -> 777.8 G on 20 tables), about 8 % less CPU (6.1 -> 5.6 s per game, two runs each)**. The games are the same: 20 W5f tables
  (64/16 against 3 rule bots v9, S2 flags) have identical result lines, answer logs and all 400 shard files against the branch point.
* All six remove work the bot repeated inside ONE decision on an unchanged view. No value is kept from one decision to the next,
  so no position key is needed.
* What is left is larger but not small or not provably exact: the plan context of the backward planner, built once per production
  question (5.6 % of a game); the rollback snapshots of the engine drivers (about 3.5 %); the ability registry rebuilt after a leader
  status change in every fork (2.5 %). They are ranked in section 3.

## 1. Where the time goes

Source: the stacks of `docs/NET_REVIEW.md` section 1 (`/root/deploytmp/netreview/pfp64.txt`: release build with frame pointers,
W5f at 64/16 against 3 rule bots v9, 4 tables, 36,944 samples), read again by function. No new profile was taken. Shares are
inclusive and in percent of a game's CPU; "segment" is inside `Searcher::derive`, "real" is the real game outside the search.

Rule bot (24.0 % of a game in `RuleBotAgent::pick`: 14.7 segment + 8.2 real + 1.0 elsewhere in the search):

| function | share | what it is |
|---|---:|---|
| `backward::verdict` -> `PlanCtx::new` | 10.1 | the backward planner's context: every system's step (`steps`) and prepared step (`prep::prepared` 5.1: `SysCase::new` 1.8, `tech_preps` 1.6), `activation_value` 2.6. Callers: `planner::Bias::of` 5.6 (each production question), `objectives::pick` 1.8, `objectives::values` 1.3, `pick_strategy_card` 1.1 |
| `objectives::pick` | 5.8 | the objective layer (activation, strategy card, research) |
| `objectives::goals` | 3.4 | 2.7 of it from `holdings::keep`, asked at every question |
| `movable_for` | 3.1 | `rift::prune` 2.1 (a greedy loop of `activation_value_with`), `movable_into` 1.0; up to four times per system and decision |
| `SeenView::model_system` | 2.8 | the string model of a system, rebuilt at every `View::system` (1.6) and once per hull in `movable_into` (1.2) |
| `live::render_asking` | 2.8 | the question as the product shows it, the bot's input (`Typed::new_at` 1.7, a clone of the core 0.4) |
| `agenda_vote::Ctx::build` | 2.75 | the table as data, built 3 to 6 times in one agenda decision |
| `answers::pick_with` | 2.7 | mostly agenda planets and votes (the line above) |
| `Seen::revealed_objective_progress` | 2.0 | objective progress (another 2.9 in the encoder) |

Engine step (`Position::resume` 26 % inclusive in the segment, of which the rule bot's own time is not part):

| function | share | what it is |
|---|---:|---|
| `Driver::settle` | 13.1 | the window drivers: turn flow 3.2, tactical 2.5, invasion 2.2, combat 1.1 |
| `CoreState::clone` | 4.7 | self time 3.4; from `Driver::settle` 1.0, `AdapterFacts::arm_plays` 0.7, `live::advance` 0.5, `advance_job` 0.4, `render_asking` 0.4, `Position::fork` 0.3 |
| `drop_in_place<CoreState>` | 2.7 | the same snapshots dropped |
| `Sx::emit` -> `Resolver::run_window` | 3.9 | reaction windows (self 1.0) |
| `env_with_plays` | 2.7 | 2.45 is the rebuild on a key miss (`AbilityTable::registry` 2.2) |
| `action_menu::sources` | 1.4 | the action menu's options |
| `combat_live::combat_texts_in` | 1.2 | combat texts minted at every run (`space_cannon_kinds` 0.6) |
| `reaction_slot::playable` | 1.1 | 0.9 is the lazy play facts (`plays::play_facts`) |

The time of the engine step is spread: no single function above 3.5 % of a game is left after lane A (`docs/MCTS_SPEED_A.md`).

## 2. What was implemented (all exact, default on)

Measured with a build of this branch and of the branch point (`gate` profile, `-C target-cpu=x86-64-v3`, frame pointers), 2 workers on
cores 14,15 at nice 10, flags `--bot-version 9 --no-support-trade --rule-leadership-multi --record --answer-log`,
`MCTS_RECORD_FEATURES=5`. The per-item numbers are user-mode instructions of 4 tables with the one item switched off (a
temporary switch, not committed), in percent of the run with all of them off; they do not add up exactly because the items overlap.

| # | item | saving (% of a game) | exact? | effort | status |
|---|---|---:|---|---|---|
| 1 | `agenda_vote`: the table (`seats`, `techs`, remaining rounds) of `Ctx::build` is a function of the view, not of the asking seat: kept for the decision (`Rc`), shared by the seat's own verdict, every seat's forecast ballot and the planet pick | 2.7 | yes | 45 lines | done |
| 2 | `prep::prepared`: the research facts of `tech_preps` (`research_source`, `upgrades`, Gravity Drive researchable) once per call, not once per system | 1.8 | yes | 30 lines | done |
| 3 | `movable_for(seat, system)` kept for the decision (`steps` asks four times per system: `activation_value`, `reach`, the spare ship, `fight_probability`; then `SysCase::new` and `objectives::values`) | 1.6 | yes, `TI4_RULEBOT_MEMO=verify` | 40 lines | done |
| 4 | `SeenView`: each system's string model built once per view (`OnceCell` per system); `movable_into` borrows it instead of building the system per hull | 1.4 | yes | 15 lines | done |
| 5 | `holdings::keep`: a question with no card play and no purge returns before the goal list is asked for (the filter would keep every option) | 1.0 | yes | 5 lines | done |
| 6 | `activation_value(seat, system)` kept for the decision | 0.2 | yes, verify mode | 30 lines | done |
| | **all six, 20 tables** | **9.1 instructions (release), 9.8 (gate)** | yes | | done |

How the memos stay exact. `backward::with_verdict_memo` (lane A) already opens a scope per decision on the view the decision is made
on. Each scope now has a number that is never reused (`memo_scope_at`); the new memos keep a value only under the number of the open
scope and only for the view at the scope's address, so an imagined view, a string view in a test and the next decision compute as
before. The view cannot change while the decision borrows it, and the kept functions read the view, the seat, the system and the
tuning only (no movement memory, no dock or reaction-slot memory: checked by reading, and for items 3 and 6 by the verify run).
The browser build has no scope and computes everything as before.

Checks:

* 20 tables (`b960-w5f-0..19`, seeds 1,000,000..19, the net seat on each place five times): result lines (vp, z, round, counts,
  finished, factions, records, win, vp_t, acts_total), answer-log lines and 400 shard files (decompressed) identical between the
  branch point and this branch, in the `gate` build and in the `release` build (`/root/deploytmp/speed-a/bench/cmp.py`).
* `TI4_RULEBOT_MEMO=verify` on the same 20 tables: every reuse of items 3 and 6 recomputed and compared, no difference, games identical.
* Each item off in turn on 4 tables: games identical every time.
* Targeted tests: `cargo test -p ti4-rule-bot --lib agenda_vote backward:: rift::` (96 pass, with two new ones in
  `backward::holdings`: the early return of `keep`, and the scope numbers of `memo_scope_at`), `-p ti4-rule-bot-typed` (pass);
  `cargo check -p ti4-wasm --target wasm32-unknown-unknown` compiles with no new warning. No heavy gate.
* Not checked: 256/64 tables, all-net tables, the PGO binary, the string view (the memos are off there by construction: its
  observation is not at the scope's address).

Totals on the 20 tables (instructions are the same to 0.03 G between runs of one binary; CPU and cycles move with the load of the box):

| build | binary | instructions | cycles | CPU s (20 games) |
|---|---|---:|---:|---:|
| release (thin LTO, x86-64-v3) | branch point | 855.6 G | 408.9 G, 418.6 G | 120.4, 123.4 |
| | this branch | 777.8 G (**-9.1 %**) | 387.9 G, 374.2 G (-7.9 % of the means) | 114.8, 110.0 (**-7.8 %**) |
| gate (no LTO, frame pointers) | branch point | 1,309.8 G | 680.2 G | 199.7 |
| | this branch | 1,181.1 G (-9.8 %) | 586.6 G (-13.8 %) | 173.3 (-13.2 %) |

The live generator binary is PGO + x86-64-v3; it was not rebuilt here (the profile of 2026-11-15 would have to be refreshed), so its
gain is expected near the release figure, not measured. The rule bot in the real game (7.7 % of a game) takes the same code, so the
saving covers both the segment and the three rule seats.

## 3. Proposals, ranked by saving x safety (not implemented)

The savings here are read off the profile of section 1 (the share of the work that would go away), not measured.

| # | item | saving (% of a game) | exact? | effort | status |
|---|---|---:|---|---|---|
| 7 | Rollback snapshots of the drivers: `Driver::settle` clones the whole core before every run and drops it after (`live::advance`, `advance_job`, the aftermath chain do the same). Take the snapshot only for a run that can put a nested question, or make the clone cheaper (the slices that are plain vectors today behind `Cow`, as the board chunks are) | about 3.5 (clone 2.4 + drop 1.2 in the drivers) | yes | days; engine core | proposed |
| 8 | `View::system` returns an owned `SystemState`: 61 call sites clone the kept model (item 4). A borrowed accessor (`system_ref`) on the trait removes the clone | about 1 | yes | 1 day (two view implementations, call sites) | proposed |
| 9 | `render_asking` wraps a clone of the core in an `Rc` for every rendered question (`render::Position`); borrow it | 0.7 | yes | 1 day (a lifetime on `render::Position`) | proposed |
| 10 | `AdapterFacts::arm_plays` clones the core for the lazy play facts at every driver call; arm only when a seat holds a card whose reaction window reads them (Reveal Prototype) | 0.8 | yes if the condition is the one `reaction_slot::can_matter` reads | 1 day | proposed |
| 11 | `env_with_plays`: the template is one entry per `Render`; after a leader status change (an agent exhausted or readied) every fork rebuilds the registry. Keep several entries, shared by the forks of one game | up to 2.4 | only if the ability ids minted into a fork's code table get the same numbers in every fork: needs an audit of `Render::ability_id_memo` and `set_table_codes` | 2 days | proposed |
| 12 | The verdict of the production questions (`planner::Bias::of`, 5.6): one production asks unit by unit and builds `PlanCtx` each time. (a) Lazy: the bias is not read when the question ends at the agent option, the opening rule or "done". NOT exact as it stands: `verdict` leaves the movement memory (`remember`: gather steps and piles) that later decisions read. (b) Keep the verdict over the questions of one production: needs an exact digest of what `PlanCtx` reads | 3 to 5 | (a) no; (b) only with a position digest | (b) days | proposed |
| 13 | `rift::prune`: the greedy loop evaluates `activation_value_with` for every candidate ship in every round (O(k^2) fleets) | 1 to 2 | only with a proof that the incremental value equals the full one | days | proposed (lane A left it for the same reason) |
| 14 | `Seen::revealed_objective_progress` (5.0: encoder 2.9, rule bot 2.0): the rows of the real board kept in the `Seen` of a position, shared by the encoder and the bot | 1 to 2 | yes | 1 to 2 days | proposed |
| 15 | No render in the search: the bot needs the rendered question (ids, payloads), and rendering mints codes into the position's table, so skipping it changes the code numbers (`Position::rendered` doc). A typed rule bot that reads the core question would save 2.8 | 2.8 | decisions yes, positions (code numbers, hash) no | weeks (D3) | not recommended now |
| 16 | Copy-on-write `Position::fork` | 0.6 (the fork itself is cheap already; the clones are in the drivers, item 7) | yes | - | closed by the number |

Order I would take: 7 (the largest exact one, engine core, needs its own lane and the replay check), then 8 + 9 + 10 (about 2.5 %
together, mechanical), then 14. Item 12 is the largest in the rule bot and should wait for an exact position digest
(`docs/NET_REVIEW.md` speed item 6 needs the same digest).
