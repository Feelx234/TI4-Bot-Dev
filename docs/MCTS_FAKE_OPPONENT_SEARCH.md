# Fake-opponent round search: proof of concept (core-mcts-fake-opponent-search-1, 2026-11-18)

User design (Felix, 2026-11-18): a tree search that plans the net seat's own turns to the end of the round, every opponent turn
condensed into ONE fake-menu choice (tactical, strategy 1, strategy 2, other, pass), opponents choosing at random, the leaf value the
exact VP gained by the end of the round (after the status phase's scoring). No training: W5f is the prior at own nodes. Background:
`docs/STUDY_TURN_ABSTRACTION_SEARCH.md` (the review). The menu: `docs/FAKE_MENU_SPEC.md` (shared with the enemy-menu student lane).

## 1. What was built

| piece | where | notes |
|---|---|---|
| the fake menu: legality, opponent policy hook `fake_menu_policy`, Leadership token bookkeeping, `play_fake_turn`, `answer_fake_seat` | `crates/ti4-engine-search/src/fake.rs` | search crate only |
| the engine toggle: `Position::fake_begin(own)` (per-fork, off by default), `Position::fake_turn(opt)` | `crates/ti4-engine-search/src/position.rs` (end of file), `FakeBook` carried by `fork` | NO `ti4-engine-core` change (see below) |
| the search mode `fakeopp=1` | `crates/ti4-mcts/src/fakeopp.rs` (config, tree rule, counters), `search.rs` (`play_on` hook, exact leaf value, mean-value root pick), `agent.rs` (action-phase roots only, no tree reuse), `seats.rs` (seat keys) | default off |
| result lines | `mcts_tables`: a `fakeopp` block per `fakeopp=1` seat (absent otherwise) | |
| offline probe | `crates/ti4-mcts/src/bin/fakeopp_probe.rs`, `tools/mcts/fakeopp/probe_report.py` | |
| bench report | `tools/mcts/fakeopp/bench_report.py` | |
| tests | `crates/ti4-engine-search/src/fake_tests.rs` (5 targeted tests) | |

**Implementation level.** The solo dummy seats (`dummy.rs`) answer the real menu, so a dummy's card runs its real primary (forced
parts by the rule bot) and its filler tactical action puts a command token on the board. The spec wants neither, so the fake turn is a
small additive API on the search crate's `Position` that uses existing public core pieces only: at a fake seat's clean action menu
(a question asked at a step's start, in a search fork with the fake menu on),

* `tactical`: the seat's tactic pool -1, then the core's own end-of-turn job (`TurnJob::End`: Minister of War, end-of-turn windows,
  fleet sweep, the turn passes on in initiative order);
* `other`: the same without the token;
* `strategy1/2`: the core's own follower window (`driver::windows::strategic::secondary_of`) for that card with the SEARCHING seat as
  the only follower, opened on the pending stack; the window asks the searching seat the real follow question (eligibility, token
  cost, the real secondary with real effects), exhausts the card when it closes and finishes the action (`TurnJob::Finish`: the
  closing menu, which a fake seat answers "end turn"). No primary, no other follower;
* `pass`: the real pass option.

Then the step machine restarts from the boundary (`begin_step`). A position in play never takes a fake turn (`fake_turn` refuses
outside `Mode::Search`, without `fake_begin`, for the searching seat, or off a clean menu); no rules version change, no change of a
shipped path, replays and answer logs of real games untouched.

**The search** (`fakeopp=1`, only at the seat's searched roots in the ACTION PHASE; every other root as before):

* own questions are tree nodes as in the default search (the default tree rule), prior = W5f (one forward pass per node);
* a fake seat's action menu, closing menu and follow questions are handled by the fake menu (opponent option drawn from
  `fake_menu_policy`: uniform over the legal options; draws from the node's search stream: deterministic); its other questions
  (combat answers, scoring in the status phase, ...) go to the rule-bot delegate as in the default search;
* every combat roll is sampled (no chance nodes): the tree holds own decisions only;
* every new node's line runs to the horizon: the own seat's later questions by the policy's argmax (`fakeopp_roll=policy`, default;
  `rule`: the rule bot), the real status phase, horizon = the first question of the agenda phase or of the next round (or the game's
  end);
* leaf value: the seat's VP there minus at the root (`fakeopp_value=gain`, default; `margin`: VP minus the best rival's); no value
  net anywhere; the node's own estimate (`v_hat`, used for unvisited children) is its first line's value; backup = mean;
* decision: the visited root candidate with the best mean value, ties by the prior (not the Gumbel halving's score; the halving still
  schedules the simulations); no tree reuse.

Seat keys: `fakeopp=1`, `fakeopp_kother`, `fakeopp_leadbuy`, `fakeopp_follow`, `fakeopp_followbuy`, `fakeopp_w=t:s1:s2:o:p`,
`fakeopp_roll=policy|rule`, `fakeopp_value=gain|margin` (defaults and calibration in `docs/FAKE_MENU_SPEC.md`).

## 2. Key off = identical games

24 tables (seeds 1,000,000-023, net seat W5f 64/16 at place i % 4, rule bots v10, S2 flags, own split on), this branch's plain
release build against the stored PGO build `/root/deploytmp/diversity/bin-int2/mcts_tables`: **24/24 result lines identical** (every
field but `seconds`). Targeted tests: `cargo test -p ti4-engine-search --lib fake_tests` (5 pass).

## 3. Offline probe: frozen-world plan ranking on recorded roots (gate a)

`fakeopp_probe` (`/root/deploytmp/fakeopp/probe1/`, 100 games, seeds 1,000,000-099, net seat W5f 64/16 `lead=product,hgate=1,reach=1`
at place (i / 24) % 4 against 3 rule bots v10, S2 flags; 4 action-phase roots per game spread over the game, kinds menu, activation and
closing): at each root a fresh normal search and a fresh fake-opponent search (default keys); where they differ, both choices played on
to the end of the round with the REAL opponents (8 paired continuations, chance reseeded by salt on both arms, the net seat continuing
with the normal search). 380 roots (8 lost to a replay code-table divergence of the first probe build, fixed: the probe now renders
every question as the replay does).

| | value |
|---|---|
| the fake-opponent search picks another option | **55.3 %** (menu 57 %, activation 63 %, closing 46 %; round 1 29 %, later rounds 45-64 %) |
| realized VP gained over the round, differing roots (210) | normal pick 1.264, fake pick 1.314: **+0.051 +- 0.022** per differing root (fake better 56, worse 50, equal 104) |
| realized margin to the best rival at the round's end | **+0.049 +- 0.027** |
| the fake search's predicted gain of its pick vs realized with real opponents | 1.42 vs 1.31 (optimistic by 0.11 VP: the frozen world) |
| cost per search at equal simulations (23.0 per search on average) | normal 15 ms (1,492 sims/s), fake **253 ms (91 sims/s): 16x dearer per simulation** |
| depth | 5.8 own turns per simulation (the whole rest of the round), 15.6 own questions answered below the tree per simulation; 90.4 % of the simulations end at the round's end, 9.6 % at the game's end; fake turns per simulation 2.3 tactical, 1.6 / 1.4 cards, 2.7 other, 2.5 passes |

Reading: on these roots the round-end-VP plan with random enemy menus picks, more often than not, another option than the normal
search, and its picks gain slightly more VP over the round when the real opponents play (+0.05 VP per differing root, 2.3 SE; about
+0.03 per root over all roots). The frozen world is optimistic by about 0.1 VP. The simulation is NOT cheaper: every simulation plays
the rest of the round (about 16 own questions with a forward pass each, the opponents' rule-bot answers in combat, the status phase), so
it costs about 16 times a normal simulation; the normal search's 64/16 budget makes the fake search about 250 ms per action-phase
search on average.
