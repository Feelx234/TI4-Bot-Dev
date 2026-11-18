# Sequential halving across own turns (core-mcts-turn-halving-1, 2026-11-18)

User request (Felix, 2026-11-18): on top of the fake-opponent plan search (`docs/MCTS_FAKE_OPPONENT_SEARCH.md`, the menu
`docs/FAKE_MENU_SPEC.md`, the diagnosis `docs/MCTS_FAKEOPP_DIAGNOSIS.md` on core-mcts-fakeopp-diagnosis-1), drop really bad lines
early and spend the budget on promising ones, using SEQUENTIAL HALVING ACROSS DEPTH (own turns). Starting point: the turn-horizon
variant (`fakeopp_horizon=turn`, W5f value at the own next action menu) is +1.9 +- 2.6 win at 5.1 s/game against the normal W5f
64/16 search (3.6 s/game); the normal search at 256/64 is +5.4 +- 2.5 at 11.8 s/game. The diagnosis: about 23 simulations per
search, 7-8 visits per root child, pick noise (two search seeds agree on 71 % of the roots against 84 % for the normal search).

## 1. What was built (the design as chosen)

| piece | where |
|---|---|
| seat keys `fakeopp_halving=D[:KEEP[:MARGIN]]`, `fakeopp_halving_pick=score\|value`, `fakeopp_halving_backup=last\|mean`, `fakeopp_halving_crn=1` | `crates/ti4-mcts/src/fakeopp.rs` (`Halving`) |
| the schedule (`run_halving`, `halving_sizes`), line capture at the turn horizon (`note_line`), extension (`extend`) | `crates/ti4-mcts/src/search.rs` |
| counters: the `halving` array of the `fakeopp` block of `mcts_tables` | `FakeStats::halv` |
| root stability tool (copied unchanged from the diagnosis lane) | `crates/ti4-mcts/src/bin/fakeopp_stab.rs`, `tools/mcts/fakeopp_diag/stab_report.py` |
| reports | `tools/mcts/turnhalving/sims_report.py` (sims per game and per second, halving counters), `same_lines.py` (identity) |
| tests | `cargo test -p ti4-mcts --lib halving_tests` (key parsing, stage sizes; 2 pass) |

`fakeopp_halving` turns on the fake-opponent search's turn horizon and the W5f value leaf (`fakeopp_horizon=turn`,
`fakeopp_value=net`, blend 0). It applies only at the seat's action-phase roots, like every `fakeopp` search. The other roots use the
normal search.

* **Root candidates:** Gumbel top-m, the same order as the normal search (`m=8`, `gumbel=0` in the bench spec: no noise, so the
  prior orders them).
* **Stage sizes:** `n_0 = m`, then `n_s = min(n_{s-1}, max(2, ceil(KEEP * n_{s-1})))`, for D stages. At least two candidates reach
  the last stage, so even a two-option root is compared at depth D. For example, `m = 8`, D 3: 8, 4, 2.
* **Budget:** the seat's normal budget (64 full / 16 fast, `Move` / `Closing` half), counted in segments. A segment is one stage-0
  simulation or one extension by an own turn. Every stage gets `budget / D`.
* **Stage 0:** `budget / D / n_0` simulations per candidate. These are exactly the turn-horizon variant's simulations: the tree below
  the candidate covers the rest of the own turn (Gumbel non-root selection), fake opponents follow, and the line ends at the seat's
  next action menu with the W5f value there. The horizon position is kept as the line's end. A line that reaches the round's end
  (status phase done) or the game's end is closed and keeps its value.
* **After each stage:**
  1. Rank the survivors by `g + logit + sigma(completed q)`, with q = the candidate's mean line value at that stage (the normal
     search's root score: the prior stays more than a tie-break).
  2. Early termination: drop every candidate whose mean is more than MARGIN below the best mean.
  3. Keep the best `n_{s+1}`.
* **Stage s ≥ 1:**
  1. Extend every open line of a survivor that reached boundary s-1 by one own turn. The seat's questions are answered by the
     policy's argmax, with fake opponents in between, up to the next own action menu. The value is read there, in one forward pass.
  2. If the stage's budget has a remainder, start new lines round-robin over the survivors: a stage-0 simulation plus s extensions.
* **Pick:** the best final-stage score (default), or the best final mean value with the prior as tie-break
  (`fakeopp_halving_pick=value`).
* **Backup:** a line's value is its value at the deepest boundary it reached (default), or the mean over its boundaries
  (`fakeopp_halving_backup=mean`: less noise, and part of the depth-1 view kept).
* **Common random numbers** (`fakeopp_halving_crn=1`): the j-th line of every candidate is extended with the same random streams
  (fake-opponent draws, dice, delegate seeds), so near-ties are compared on the same luck.
* **MARGIN calibration:** the turn-horizon search's q of one candidate has an sd of 0.011 across search seeds (174 roots × 6 seeds;
  0.015 for the crn-mean variant). A difference of two candidates' means then has an sd of about 0.016-0.021, so MARGIN = 0.04 is
  about 2 sd. The top-two q gap is 0.025-0.03 on average.
* **Not done:** the rule-bot rollout for the extensions. The fake-opponent probe showed it does not save time, because the cost is
  the engine, not the forward passes.

**Key off = identical games.** On 24 tables (seeds 1,000,000-023, W5f 64/16 at place i % 4), this branch's build without the key
gives 24/24 result lines identical to the stored `/root/deploytmp/diversity/bin-int2/mcts_tables` run (every field but `seconds`).
The plain turn-horizon fake seat (`fakeopp=1,fakeopp_horizon=turn,fakeopp_blend=0`) gives 24/24 identical to the fake-opponent
build `bin_mcts_tables5` (every field but `seconds` and the `fakeopp` counters block).

BASELINES_SECTION

PROBE_SECTION

BENCH_SECTION

VERDICT_SECTION
