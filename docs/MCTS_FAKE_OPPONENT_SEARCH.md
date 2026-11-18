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

Seat keys: `fakeopp=1`, `fakeopp_kother`, `fakeopp_leadtac`, `fakeopp_follow`, `fakeopp_followtac`, `fakeopp_followinfl`, `fakeopp_w=t:s1:s2:o:p`, `fakeopp_policy=uniform|table|PATH`, `fakeopp_horizon=round|turn`,
`fakeopp_roll=policy|rule`, `fakeopp_value=gain|margin|net` (defaults and calibration in `docs/FAKE_MENU_SPEC.md`).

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

## 4. Real-game bench, 480 paired seeds (gate b)

`/root/deploytmp/fakeopp/bench/` (`bench.jsonl`; `tools/mcts/fakeopp/bench_report.py bench.jsonl normal fakeopp`): net seat W5f
64/16 `lead=product,hgate=1,reach=1`, S2 flags, own split on, against 3 rule bots v10, seeds 1,000,000-479, place (i / 24) % 4; arm
"normal" = the default search, arm "fakeopp" = the same seat with `fakeopp=1` (first build: uniform fake menu, the token defaults
before the student lane's calibration: primary +3 free +1.25 bought, follow 0.85 x 2.8), the same binary, interleaved. 0 errors.

| metric | normal search | fake-opponent search | fake - normal (+- SE) |
|---|---:|---:|---:|
| **win %** | 77.3 | 58.3 | **-19.0 +- 2.9** |
| win by round 5 / 6 / 7 | 7.1 / 36.9 / 66.9 | 8.5 / 32.9 / 54.4 | +1.5 +- 1.7 / -4.0 +- 2.7 / -12.5 +- 3.0 |
| win in games the reference ended by round 6 (203) / later (277) | 87.2 / 70.0 | 63.5 / 54.5 | -23.6 +- 4.0 / -15.5 +- 4.1 |
| final VP | 9.28 | 8.74 | -0.54 +- 0.11 |
| VP after round 2 / 3 / 4 / 5 | 1.14 / 2.64 / 4.19 / 6.34 | 1.85 / 3.32 / 4.88 / 6.63 | **+0.71 / +0.68 / +0.69** / +0.29 (+- 0.07-0.12) |
| VP gained per round, rounds 1-5 | 1.249 | 1.317 | +0.068 +- 0.023 |
| end round | 6.68 | 6.54 | -0.15 +- 0.05 |
| s/game | 3.6 | 37.0 | x10.4 |

Fake-search counters: 174 action-phase searches per game, 23.0 simulations and 208 ms per search (111 simulations/s against about
1,500 for the normal search), 5.3 own turns per simulation, 90.4 % of the simulations reach the round's end (the rest the game's
end), its mean-value pick differs from its own halving pick in 3.6 %.

**What the proof of concept shows.** Planning the own turns to the round's end against random fake opponents does what it optimises:
the seat is +0.7 VP ahead after rounds 2-4 and gains +0.07 VP per round over rounds 1-5 (the offline probe's +0.05 per differing
root). But it loses the games: -19 win points (6.6 SE), -24 in short games. The lead melts after round 4 and the final VP are lower.
The leaf value "VP gained this round" is myopic: it buys this round's points with what wins later rounds (the value net's long-term
view is gone: no value forward pass anywhere), and the frozen opponents never punish it. At equal simulations it costs 10x the time
per game, so the equal-time comparison (the normal search at 256/64, queued) can only widen the gap. The 960-seed extension is not
needed for this verdict (the 480-seed difference is 6.6 SE) and is not run unless asked.

## 5. Equal time, calibration, cheap variants (probe on the same 380 roots)

**Equal time.** The normal search at 256/64 on the same 480 seeds and binary (arm "normal256"): win +5.4 +- 2.5 over 64/16 at 11.8
s/game (64/16: 3.6 s; the fake-opponent search at 64/16: 37.0 s). So at equal or less time than the fake-opponent search the normal
search gains 5 win points where the fake-opponent search lost 19.

**Offline probe per variant** (`/root/deploytmp/fakeopp/probe-<name>/`; realized VP over the round from paired forks with the real
opponents, per differing root; a probe on round VP favours myopic picks, so for net-valued leaves it is a sanity check only):

| variant (seat keys) | picks differ | fake - normal realized round VP | margin | ms / search | sims/s |
|---|---:|---:|---:|---:|---:|
| first build (uniform, old token defaults) | 55.3 % | +0.051 +- 0.022 | +0.049 +- 0.027 | 253 | 91 |
| uniform, recalibrated tokens (`fakeopp=1`) | 55.0 % | +0.045 +- 0.021 | +0.042 +- 0.027 | 225 | 102 |
| empirical table policy (`fakeopp_policy=table`) | 54.2 % | +0.047 +- 0.019 | +0.041 +- 0.026 | 217 | 106 |
| rule-bot rollout for own later decisions (`fakeopp_roll=rule`) | 55.5 % | +0.040 +- 0.019 | +0.012 +- 0.025 | 215 | 107 |
| next own turn horizon, W5f value leaf (`fakeopp_horizon=turn,fakeopp_value=net`) | 62.1 % | +0.031 +- 0.020 | -0.023 +- 0.029 | 28 | 819 |
| the same with the rule-bot rollout | 59.5 % | +0.029 +- 0.021 | -0.021 +- 0.029 | 29 | 793 |
| round horizon, W5f value leaf (`fakeopp_value=net`) | 71.8 % | +0.030 +- 0.018 | +0.022 +- 0.024 | 298 | 77 |

Planned vs realized (round-VP leaves): the search predicts 1.42-1.44 VP for its pick, the real opponents allow 1.31-1.33 (optimistic
by about 0.11 VP) for both the uniform and the table opponent; the table policy does not change the advantage or the bias.

* Calibration matters little here: uniform vs the student lane's table, and the old vs recalibrated token gains, move the probe's
  advantage by less than its SE.
* The rule-bot rollout is NOT cheaper (215 vs 225 ms per search): the cost is the engine (the opponents' rule-bot answers, the own
  turns' engine segments, the status phase), not the forward passes. The forward-pass output cache already exists in the evaluator;
  rollout positions rarely repeat.
* The only real saving is the horizon: stopping at the own next action menu makes the search 8x cheaper (28 ms per search, twice the
  normal search's 14 ms) and needs a value at the horizon (the W5f value: the plain "oracle-horizon" plan search).

## 6. Real opponents instead of the fake menu: the cost (user question 2026-11-18)

Seat key `fakeopp_opp=real`: the same round search (own nodes, W5f prior, own rollout, same horizons and leaves) with the other seats
playing their REAL turns by the rule bot (the default search's delegate) inside the forks. Probe on the first 20 games (75 roots);
the fake menu re-measured on the same roots with the same build (`tools/mcts/fakeopp/probe_cost.py`):

| variant | ms / search | sims/s | own turns / sim | own questions below the tree / sim | delegate answers / sim | end at the round's end | time in evaluator / engine |
|---|---:|---:|---:|---:|---:|---:|---:|
| normal search 64/16 | 14-17 | about 1,500 | | | | | |
| fake menu, round VP leaf | 259 | 100 | 6.4 | 16.0 | 26 | 96 % | 44 % / 57 % |
| real opponents, round VP leaf | 906 | 29 | 6.6 | 16.3 | 92 | 97 % | 19 % / 81 % |
| real opponents, round VP leaf, rule-bot own rollout | 709 | 37 | 5.2 | 14.1 | 85 | 96 % | 1 % / 99 % |
| fake menu, next-own-turn horizon, W5f leaf | 29 | 887 | 0.6 | 1.9 | | 100 % (horizon) | |
| real opponents, next-own-turn horizon, W5f leaf | 109 | 238 | 0.5 | 1.9 | 25 | 100 % (horizon) | 14 % / 86 % |

Real opponents cost 3.5x the fake menu per simulation (about 160 s per game at 64/16 against 37), the opponents' real turns being 80 %
of the time. On these 20 games the probe's advantage is within noise either way (real opponents, round VP leaf: +0.031 +- 0.045
per differing root; fake menu on the same roots -0.008 +- 0.055); the planned-minus-realized bias of the round-VP leaf drops from
+0.18 (fake menu) to +0.13 VP (real opponents): removing the frozen world removes about a third of the optimism (the rest: the
search's selection bias on a max over noisy means).

## 7. The blended leaf (user 2026-11-18: "blend the VP gain with the value net")

`fakeopp_blend=LAMBDA`: leaf = W5f value at the horizon (one forward pass; the game's end: the outcome) + LAMBDA x 0.05 x VP gained
in the simulation, per seat. Scale: 0.05 win probability per VP = the least-squares slope of the final win on the VP margin to the
best rival at the end of rounds 2-5 in the 960 reference games of the bench (0.037 / 0.054 / 0.060 / 0.075), so LAMBDA = 1 counts a
VP gained in the simulation once more at its empirical win value on top of the net (which already sees the VP). Root pick: mean U,
prior as the tie-break. Key off: 24/24 identical again on the newest build (`/root/deploytmp/fakeopp/ident5/`).

**Turn horizon (the own next action menu): real games, 480 paired seeds vs the normal search 64/16 (same seeds and binary class).**

| arm | win | win by 5 / 6 / 7 | VP after r2 / r3 / r4 / r5 | final VP | s/game |
|---|---:|---:|---:|---:|---:|
| normal search 64/16 (reference) | 77.3 | 7.1 / 36.9 / 66.9 | 1.14 / 2.64 / 4.19 / 6.34 | 9.28 | 3.6 |
| blend-lambda-0-turn-horizon (plain W5f leaf) | **+1.9 +- 2.6** | +3.5 / **+7.3 +- 2.9** / +5.2 +- 2.8 | +0.28 / +0.34 / +0.52 / +0.51 | +0.15 | 5.1 |
| blend-lambda-0.5-turn-horizon | +1.3 +- 2.6 | +1.9 / +7.5 +- 2.9 / +3.8 | +0.35 / +0.44 / +0.62 / +0.50 | +0.12 | 4.9 |
| blend-lambda-1-turn-horizon | -1.5 +- 2.7 | +0.0 / +2.7 / +0.8 | +0.42 / +0.42 / +0.53 / +0.39 | +0.02 | 5.2 |
| normal search 256/64 (equal-or-more time reference) | +5.4 +- 2.5 | +1.9 / +9.0 / +7.7 | +0.16 / +0.26 / +0.41 / +0.45 | +0.24 | 11.8 |

* At the turn horizon the VP gained inside a simulation is small (0.13 VP per leaf: the status phase is mostly past the horizon), so
  the blend changes little (98 % / 97 % the same root picks as LAMBDA 0 in the probe) and what it changes goes the wrong way.
* The plain plan search (W5f prior over own decisions to the own next turn, fake opponents in between, W5f value there) is the first
  variant of the line that is not worse: wins come earlier (by round 6 +7.3 +- 2.9), VP run ahead by about 0.5 from round 4, the win
  is +1.9 +- 2.6 (not significant) at 1.4x the time of 64/16. The normal search at 256/64 is still better per game (+5.4) at 2.3x
  the plan search's time.
* Round-horizon blends (LAMBDA 0, 0.5, 1; 240 paired seeds each, about 40 s/game) are running (`/root/deploytmp/fakeopp/blend_round.sh`).
