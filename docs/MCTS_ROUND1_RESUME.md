# MCTS round-deep search (experiment): resume

Branch `core-mcts-round-1`, cut from `core-mcts-selfplay-2` (`60e7aa847`). Not pushed, not deployed. User decision 2026-11-08: a
search that branches only on major decisions, next to the default search. No heavy gate (by the brief): targeted tests only.

## 1. What there is

| piece | where | what |
|---|---|---|
| depth statistics (both modes) | `crates/ti4-mcts/src/search.rs` `Stats::depth`, `Depth`, `Stats::depth_by`, `Stats::depth_json` | per backed-up simulation: major decision nodes, all decision nodes, chance nodes, engine steps (answers) on the line, whether the value came from the horizon / the game's end; split by root (major / move) and full / fast; root visit entropy (nats and / ln K), root candidates; `Node::steps` holds a node's segment length. `mcts_eval` reports it as `search.depth` |
| major set | `crates/ti4-mcts/src/round.rs` `MAJOR`, `is_major` | every tree kind but `Move`: Draft, Menu (tactical / strategic / pass / component actions), Closing, Activate (hard-filtered), Score, Imperial. The one place that says so |
| round mode | `Config::round: Option<RoundCfg>` (`None`: the default search, unchanged code path and streams) | `play_on`: minor (`Move`) questions answered by the evaluator's top candidate (`minor=policy`) or the rule bot (`minor=rule`); the small asks, production stay rule bot; rolls sampled from the node-keyed search stream except rolls of >= `chance` dice (chance nodes; default none); the horizon (`horizon=round`) = the first tree question of a later round than the root's (after status + agenda: the next strategy phase), a positionless terminal valued by the evaluator's 4-seat vector (`Node::horizon`). `leaf=policy`: a new major node backs up the value of a greedy line (every decision by the policy's argmax) to the horizon or the end |
| selection | `RoundCfg::select`, `RoundCfg::widened` | root unchanged (Gumbel-top-m + sequential halving, `m`); below the root PUCT `q + c * p * sqrt(1 + N) / (1 + n)` with `p = softmax(logits / temp)` over the top-k candidates by prior, widened by one at `N >= 2k, 4k, 8k, ...` |
| agent | `crates/ti4-mcts/src/agent.rs` | round mode: a major root gets the round search (fresh tree, not kept); a `Move` root the default search (same `m`, sims), so the agent plays whole games as before |
| spec | `crates/ti4-mcts/src/seats.rs` | `mcts:...,mode=round,k=4,c=1.0,temp=1.0,horizon=round,leaf=net,minor=policy,chance=0` (round keys refused without `mode=round`) |

## 2. Tests

`round::tests` (major set, widening / top-k selection, chance threshold, spec keys); `tests::the_round_search_branches_only_on_major_decisions_and_goes_deeper`
(4 real major questions: no minor node in the tree, minor questions answered, 0 failed expansions, invariants, deeper than the default
search at the same budget: major depth mean 6.5-12.5 vs 1.7-3.1, the game untouched); `tests::the_round_search_is_deterministic_and_policy_leaves_reach_the_horizon`;
`games::round_mode_seats_play_whole_games_deterministically` (1 and 4 round seats, whole games, no error, replay, determinism);
`seat_specs_parse` extended. `cargo test --profile gate -p ti4-mcts`: 20 unit + 9 game tests, ~35 s.

## 3. Results (`/root/deploytmp/round1/bench`; page https://claude.ai/artifact/2AkfSWgJfEe26w4S3mSQxV, built by `/root/deploytmp/round1/page/build.py`)

`mcts_eval`, one search seat vs three rule bots, small d48 net (`run-v2/small-d48`), 60 seeds = 240 games per row (24 seeds = 96 at
256/64), all 24 seatings, paired; budget = equal simulations, which was also about equal wall clock (round mode 24.4 vs 27.2 ms per
search at 64/16; 91 vs 122 ms at 256/64).

| row | win share | Δ vs default, same budget (paired) | full-search major depth mean / max | ms / search |
|---|---:|---:|---|---:|
| default 64/16 (today) | 61.3 % (55.0-67.2) | | 3.79 / 21 (fast 2.21) | 27.2 |
| round m=2, k=4, temp 0.25 | 44.6 % | -16.7 ± 7.6 | 5.89 / 32 | 24.9 |
| round m=2, k=2 | 46.2 % | -15.0 ± 8.0 | 5.92 / 32 | 24.5 |
| round m=4 | 56.2 % | -5.0 ± 7.8 | 5.23 / 32 | 25.0 |
| round m=8, temp 0.25 | 61.3 % | +0.0 ± 7.1 | 4.97 / 32 (fast 2.45) | 24.4 |
| round m=8, temp 1 | 64.6 % | +3.3 ± 7.8 | 4.04 / 27 | 25.5 |
| round m=8, minor=rule | 60.0 % | -1.2 ± 7.4 | 4.99 / 32 | 23.7 |
| round m=8, chance=6 | 60.4 % | -0.8 ± 7.2 | 4.97 / 32 | 24.3 |
| default 256/64 | 65.6 % | (+2.1 ± 12.0 vs 64/16) | 6.37 / 38 | 121.6 |
| round m=8 256/64 | 66.7 % | +1.0 ± 10.7 | 7.92 / 51 | 91.0 |
| round leaf=policy 8/2, m=8 (96 games) | 40.6 % (31.3-50.6) | -22.9 ± 13.8 vs default 64/16 | 35.0 / 86 (87 % end at the horizon) | 115.2 |

Reading: today's search sees ~4 major decisions ahead (full) / ~2 (fast). Round mode deepens lines by ~1.2-1.5 majors; depth stays
capped by the simulations per root candidate. Narrowing the root to buy depth loses strength. At m=8 round mode ties the default
search; no row is significantly better. Round mode is ~12-35 % cheaper per simulation (no move nodes), untested at equal wall clock
with the extra simulations. Greedy policy lines to the round end cost ~40 ms per simulation (vs ~1 ms).

## 4. Checks

`check_layers.py` core / search / mcts: 576 / 12 / 16 files, 0 violations; `check_production_graph.sh`: 0 violations, 0 failed controls
(strict); `lint_core.sh`: 578 files, 0 hits; `clippy_core.sh`: ok, engine warnings 41 = baseline; `cargo clippy -p ti4-mcts -p ti4-mcts-lab --all-targets`:
no warning in these crates.

## 5. Open

* Equal wall clock with round mode's cheaper simulations (~+25 % sims at 256/64); a larger budget (1024/256) where depth may start to pay.
* Round trees are not reused (the real line leaves them at every sampled roll and policy move); reuse could add the simulations back.
* The root's sequential halving spreads the budget; a root that keeps m=8 for the halving but gives the winner more deep simulations is untested.
* `leaf=policy` is too expensive at this budget; a cheaper greedy line (value net every N majors) is untested.
