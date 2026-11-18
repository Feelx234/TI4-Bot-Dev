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

## 2. Equal-seconds baselines of the normal search, and every fake-opponent arm (user 2026-11-18)

**Setup.** Seeds 1,000,000-479, place (i / 24) % 4, W5f `m=8,gumbel=0,lead=product,hgate=1,reach=1`, S2 flags, own split on,
against 3 rule bots v10. The new normal arms use the bench binary `/root/deploytmp/fakeopp/bin_mcts_tables` with
`TI4_MCTS_SPEED=1`, which counts the simulations and leaves play unchanged. They ran with 6 workers at box load 12-16 on 16 cores.
Every win figure is paired against the normal search 64/16 on the same seeds (± SE).

**The judging rule** for every plan-search arm: compare its win with the normal search at the same seconds per game.

Seconds depend on the load. All arms of this lane ran at a load of about 13-15. The reference arms (normal 64/16, 256/64, the
blends) ran earlier at a similar load: 64/16 re-timed on 48 seeds gives 3.3 s, and 256/64 gives 11.4 s.

**480 seeds**

| arm | s/game | sims/game (sims/s) | win | win by 5 / 6 / 7 | VP after r2 / r3 / r4 / r5 | end round |
|---|---:|---:|---:|---:|---:|---:|
| normal search 64/16 (reference) | 3.6 | 4,660 (1,665) | 77.3 | 7.1 / 36.9 / 66.9 | 1.14 / 2.64 / 4.19 / 6.34 | 6.68 |
| normal-search-budget-96-24 | 4.8 | 7,040 (1,656) | -2.1 ± 2.7 | -0.6 / +0.6 / -0.2 | +0.10 / +0.03 / +0.14 / -0.01 | -0.04 |
| normal-search-budget-128-32 | 6.4 | 9,400 (1,606) | +0.0 ± 2.4 | -0.6 / +1.7 / +1.3 | +0.07 / +0.13 / +0.17 / +0.14 | -0.05 |
| normal search 256/64 | 11.8 | 18,100 (1,673) | +5.4 ± 2.5 | +1.9 / +9.0 / +7.7 | +0.16 / +0.26 / +0.41 / +0.45 | -0.13 |
| normal-search-budget-512-128 | 23.8 | 37,100 (1,614) | +7.5 ± 2.4 | +2.9 / +10.2 / +9.6 | +0.32 / +0.31 / +0.53 / +0.57 | -0.17 |
| normal-search-budget-1024-256 | 44.3 | 74,300 (1,715) | +6.5 ± 2.4 | +3.1 / +6.0 / +6.9 | +0.34 / +0.32 / +0.40 / +0.38 | -0.09 |
| fake-opponent turn horizon, plain W5f leaf 64/16 (`blend-lambda-0-turn-horizon`) | 5.1 | | +1.9 ± 2.6 | +3.5 / +7.3 / +5.2 | +0.28 / +0.34 / +0.52 / +0.51 | -0.20 |
| **fake-opponent turn horizon, plain, 128/32** (`turn-horizon-plain-budget-128-32`, this lane) | **6.2** | 45 sims/search | **+5.4 ± 2.6** | +3.3 / +10.4 / +9.2 | +0.32 / +0.35 / +0.56 / +0.64 | -0.19 |
| halving-depth2-keep-half-margin-0.04-crn-mean-backup (best halving arm) | 7.9 | | -0.8 ± 2.7 | +2.7 / +5.2 / +1.7 | +0.31 / +0.29 / +0.42 / +0.39 | -0.15 |
| fake-opponent round search, round-VP leaf (`fakeopp=1`) | 37.0 | | -19.0 ± 2.9 | +1.5 / -4.0 / -12.5 | +0.71 / +0.68 / +0.69 / +0.29 | -0.15 |

**The first 240 seeds** (the round-horizon blends and most screens ran on these; normal 64/16 wins 74.2 % here)

| arm | s/game | win | win by 5 / 6 / 7 | VP after r2 / r3 / r4 / r5 | end round |
|---|---:|---:|---:|---:|---:|
| normal-search-budget-96-24 | 4.7 | +0.4 ± 4.0 | +2.9 / +1.7 / +5.0 | +0.09 / +0.12 / +0.29 / +0.16 | -0.10 |
| normal-search-budget-128-32 | 6.5 | +0.8 ± 3.6 | +2.5 / +6.3 / +5.4 | +0.10 / +0.30 / +0.40 / +0.35 | -0.13 |
| normal search 256/64 | 11.7 | +11.3 ± 3.6 | +6.3 / +12.5 / +14.2 | +0.11 / +0.27 / +0.53 / +0.59 | -0.23 |
| normal-search-budget-512-128 | 24.0 | +9.2 ± 3.6 | +5.0 / +14.6 / +13.8 | +0.30 / +0.40 / +0.65 / +0.73 | -0.23 |
| normal-search-budget-1024-256 (75,000 sims/game, 1,714 sims/s) | 44.8 | +8.8 ± 3.6 | +6.7 / +10.8 / +8.8 | +0.34 / +0.41 / +0.59 / +0.58 | -0.16 |
| fake-opponent turn horizon plain 64/16 | 5.4 | +2.5 ± 3.7 | +7.9 / +12.1 / +7.1 | +0.31 / +0.45 / +0.68 / +0.70 | -0.32 |
| fake-opponent turn horizon plain 128/32 | 6.2 | +6.3 ± 3.9 | +5.8 / +12.5 / +10.8 | +0.25 / +0.39 / +0.70 / +0.76 | -0.20 |
| fake-opponent turn horizon plain 256/64 | 8.2 | +3.3 ± 3.8 | +7.5 / +11.7 / +8.8 | +0.37 / +0.46 / +0.63 / +0.72 | -0.25 |
| round-horizon blend λ 0 / 0.5 / 1 (W5f value at the round's end + λ · 0.05 · VP gained) | 54.4 / 55.9 / 54.2 | -3.8 ± 4.1 / -5.0 ± 4.0 / -5.0 ± 4.0 | +4.2 / +3.8 / -0.8 (λ 0) | +0.11 / +0.18 / +0.30 / +0.28 (λ 0) | -0.16 (λ 0) |

* **The normal search's curve:** the 96/24 and 128/32 budgets do not beat 64/16 (-2.1 and 0.0 on 480 seeds). From 256/64 on,
  every budget is +5 to +11, and 512/128 and 1024/256 are not better than 256/64 (on 240 seeds: +9.2 and +8.8 vs +11.3). The
  search runs at about 1,600-1,700 simulations/s at every budget, so seconds per game scale with the budget.
* **At equal seconds:**
  * about 5 s: the plain turn horizon 64/16 (+1.9) vs normal 96/24 (-2.1), plain +4.0 ahead (not significant);
  * about 6.3 s: the plain turn horizon 128/32 (+5.4 ± 2.6) vs normal 128/32 (0.0); paired directly the plain turn horizon is
    +5.4 ± 2.5 ahead on 480 seeds, and it equals normal 256/64 (0.0 ± 2.4 paired) at about half the time. On 960 seeds (2b):
    **+3.2 ± 1.7** and +0.4 ± 1.7;
  * about 8-10 s: every halving arm (-0.8 to -9.2) is below normal 256/64 (+5.4; 11.8 s);
  * about 54 s: the round-horizon blends (-3.8 to -5.0) are about 13 points below normal 1024/256 (+8.8; 45 s).
**2b. 960 seeds** (seeds 480-959 added with the halving build `bin2_mcts_tables`, whose key-off games are identical to the bench
binary's, for normal 64/16, normal 128/32, normal 256/64 and the plain turn horizon 128/32; `bench/extend*.jsonl`):

| arm | s/game | win vs normal 64/16 | win by 5 / 6 / 7 | VP after r2 / r3 / r4 / r5 | end round |
|---|---:|---:|---:|---:|---:|
| normal-search-budget-128-32 | 6.3 | +1.0 ± 1.8 | +2.0 / +4.8 / +0.9 | +0.08 / +0.19 / +0.20 / +0.20 | -0.09 |
| normal search 256/64 | 11.9 | +3.9 ± 1.8 | +3.0 / +7.0 / +5.2 | +0.15 / +0.29 / +0.33 / +0.32 | -0.12 |
| fake-opponent turn horizon plain 128/32 | 6.3 | **+4.3 ± 1.8** | +4.5 / +9.9 / +6.6 | +0.35 / +0.43 / +0.53 / +0.57 | -0.21 |

Paired directly (960 seeds): the plain turn horizon 128/32 minus normal 128/32 (same seconds) is **+3.2 ± 1.7**. In games where
normal 128/32 needed 7+ rounds it is +7.4 ± 2.6; in games normal 128/32 ended by round 6 it is -1.3 ± 2.2. The plain turn horizon
128/32 minus normal 256/64 is **+0.4 ± 1.7**, at 6.3 vs 11.9 s/game. The 480-seed figures above (+5.4 ± 2.5) shrank with the second
half, which is regression to the mean.

* **Why the plain turn horizon got 2x the simulations for 1.2x the time:** most of its simulations re-hit a horizon leaf that is
  already stored (the own turn has few searched decisions), and that costs nothing (45 simulations per search at 32 ms, against 23 at
  27 ms). At 256/64 (90 per search, 40 ms) it does not gain further (+3.3 ± 3.8 on 240 seeds).

## 3. Offline probe and root stability

**Setup.**
* `fakeopp_probe`: 100 games, 4 action-phase roots each (menu, activation, closing), 380 roots. At each root, the normal search and
  the variant both search. Where their picks differ, both picks are played on to the round's end with the REAL opponents (8 paired
  continuations), and the realized VP gain is compared. As in `docs/MCTS_FAKE_OPPONENT_SEARCH.md` section 5, this is a round-VP
  check only.
* `fakeopp_stab`: the diagnosis lane's 29 fake-arm games, 6 roots each, 6 search seeds per root (174 roots). It measures how often
  two seeds agree on the pick, and the sd across seeds of one candidate's q (in win-probability units for net leaves).
* Outputs: `/root/deploytmp/halving/probe-<arm>/`.

| arm | picks ≠ normal (probe) | realized round VP, pick − normal pick (differing roots) | ms / search | seed agreement (normal: 0.84) | q sd of a candidate |
|---|---:|---:|---:|---:|---:|
| plain turn horizon 64/16 (`/root/deploytmp/fakeopp/probe-turn_horizon_net_leaf`) | 62.1 % | +0.031 ± 0.020 | 28 | 0.715 | 0.011 |
| plain turn horizon 128/32 (stability only; the normal search here also at 128/32: agreement 0.82) | | | 32 | 0.695 | 0.013 |
| halving-depth2-keep-half | 68.7 % | +0.031 ± 0.019 | 47 | 0.641 | 0.021 |
| halving-depth3-keep-half | 67.9 % | +0.002 ± 0.028 (margin) | 55 | 0.595 | 0.026 |
| halving-depth2-keep-half, value pick | 68.9 % | +0.019 ± 0.026 (margin) | 50 | 0.641 | 0.021 |
| halving-depth2-keep-half-crn | | | | 0.680 | 0.021 |
| halving-depth2-keep-half-crn-mean-backup | | | | 0.697 | 0.015 |
| halving-depth3-keep-half-crn-mean-backup | | | | 0.664 | 0.017 |
| halving-depth2-keep-half-margin-0.04-crn-mean-backup | 64.5 % | +0.040 ± 0.019 | 41 | 0.710 | 0.015 |

* **A deeper value is a noisier value.** Every own turn added by an argmax line with random fake opponents and sampled dice
  roughly doubles the spread of a candidate's q across seeds (0.011 → 0.021 → 0.026). It also halves the stage-0 simulations per
  candidate. The pick gets less stable (0.715 → 0.64 → 0.60), not more. Common random numbers and the mean backup recover most of
  it (0.70, q sd 0.015), but not more than the plain turn horizon has.
* **More budget does not stabilise the plain turn horizon** (0.695 at 128/32): its extra simulations mostly re-hit stored horizon
  leaves. Its real-game gain at 128/32 (section 2) probably comes from the wider own-turn subtree (more own sub-decisions visited), not from less noise at the root.
* **The deeper stages change the pick in 21-39 % of searches** (stage-0 best ≠ final pick): 36 % for plain depth 2, 39 % depth 3,
  21 % with crn and the mean backup. The realized round VP of those picks is not better than the plain turn horizon's.

## 4. Real games: the halving screen (240 paired seeds, then 480 for the best)

All arms use the halving build `bin2_mcts_tables`, 6 workers, at load 13-15. Win is paired against normal 64/16 on seeds 0-239.
The plain turn horizon 64/16 (+2.5 ± 3.7 at 5.4 s on these seeds) is the bar.

| arm (seat keys after `fakeopp=1`) | s/game | ms / search | win vs normal 64/16 | win vs plain turn horizon 64/16 | win by 5 / 6 / 7 | VP r2 / r3 / r4 / r5 |
|---|---:|---:|---:|---:|---:|---:|
| halving-depth1-control-turn-horizon (`fakeopp_halving=1`: the schedule and pick without extension) | 5.0 | | -0.4 ± 4.1 | | +5.0 / +6.7 / -0.4 | +0.24 / +0.30 / +0.55 / +0.43 |
| halving-depth2-keep-half-turn-horizon (`fakeopp_halving=2`) | 9.3 | 50 | -5.0 ± 4.2 | -7.5 ± 4.0 | +4.2 / +2.9 / -4.2 | +0.11 / +0.09 / +0.15 / +0.03 |
| halving-depth3-keep-half-turn-horizon (`fakeopp_halving=3`) | 10.2 | 55 | -9.2 ± 4.0 | -11.7 ± 4.0 | +2.1 / -2.5 / -5.0 | +0.22 / +0.05 / +0.15 / -0.05 |
| halving-depth2-keep-half-crn-mean-backup | 9.0 | 49 | -2.9 ± 4.2 | -5.4 ± 4.0 | +7.1 / +9.2 / +2.1 | +0.24 / +0.25 / +0.48 / +0.45 |
| halving-depth2-keep-half-margin-0.04-crn-mean-backup (`fakeopp_halving=2:0.5:0.04`) | 8.1 | 44 | +2.5 ± 4.0 | | +6.7 / +9.6 / +6.3 | +0.30 / +0.35 / +0.53 / +0.54 |
| the same, 480 seeds | 7.9 | 44 | **-0.8 ± 2.7** | **-2.7 ± 2.6** | +2.7 / +5.2 / +1.7 | +0.31 / +0.29 / +0.42 / +0.39 |
| halving-depth2-keep-half-margin-0.02-crn-mean-backup | 7.1 | 38 | -0.4 ± 4.2 | | +7.5 / +9.2 / +5.8 | +0.34 / +0.48 / +0.67 / +0.70 |

**Halving counters** (per search):

| arm | stage-0 simulations | extensions | new lines | stages | pick ≠ stage-0 best |
|---|---:|---:|---:|---:|---:|
| depth 2 | 11.0 | 9.1 | 2.5 | 2.00 | 36 % |
| depth 2, crn, mean backup | 10.9 | 8.9 | 2.5 | 2.00 | 21 % |
| depth 3 | 8.3 | 12.1 | 2.5 | 3.00 | 39 % |
| margin 0.04 | 10.8 | 7.3 | 2.1 | 1.84 (1.13 candidates dropped by the margin) | 21 % |
| margin 0.02 | 10.9 | 5.8 | 1.8 | 1.67 (1.79 dropped) | 19 % |

Errors: 0 in every arm.

* **Depth costs win, monotonically.** The control is -0.4, depth 2 is -5.0, depth 3 is -9.2. With crn and the mean backup, depth 2
  is -2.9. The margin, which ends many searches after stage 0, brings it back to the plain level (+2.5 / -0.8) at 1.5x its time.
* **Against the honest bars:**
  * the best halving arm, 480 seeds at 7.9 s, is -2.7 ± 2.6 vs the plain turn horizon (5.1 s) and -6.3 ± 2.5 vs normal 256/64
    (11.8 s);
  * normal 128/32 is the nearest normal budget in time (6.4 s, 0.0).
  * No halving arm is promising, so none got 960 seeds.

## 5. Verdict

1. **Sequential halving across own turns does not help.** It loses win with every added own turn (depth 2 -5, depth 3 -9 on 240
   seeds). The best variant (depth 2, crn, mean backup, margin 0.04) is -0.8 ± 2.7 at 7.9 s/game. That is below the plain
   turn-horizon plan search at 5.1 s and below the normal search at 256/64. The reason is in the probe:
   * a value read one or two own turns deeper, after argmax own play and random fake opponents, is noisier (q sd ×2-2.5), not more
     informative;
   * the extensions are fresh and therefore expensive;
   * the frozen world grows with every fake turn.
   Dropping lines by a value margin helps only by stopping the search early.
2. **The "early termination" knob** (MARGIN, calibrated at about 2 sd of a candidate difference = 0.04) works as designed (1.1 of
   about 4 candidates dropped per search) but cannot rescue depth.
3. **The plain turn-horizon plan search is the line worth keeping** (section 2b, 960 seeds). At 128/32
   (`fakeopp=1,fakeopp_horizon=turn,fakeopp_blend=0`) it is:
   * +4.3 ± 1.8 over normal 64/16;
   * +3.2 ± 1.7 over the normal search at the same 6.3 s/game (128/32);
   * +0.4 ± 1.7 against normal 256/64 at 53 % of its time (6.3 vs 11.9 s).
   It is the only fake-opponent arm that is ahead of the normal search at equal seconds (1.9 SE, not yet conclusive). Its extra
   budget is cheap because repeated simulations re-hit stored horizon leaves, and 256/64 adds nothing (240 seeds). A time-matched
   pair on a quiet box would firm up the seconds.
4. **Defaults:** off (no key). Key off = identical games (section 1).

## 6. Reproduction

* Build: `cargo build --release -p ti4-mcts --bin mcts_tables --bin fakeopp_probe --bin fakeopp_stab`. The binaries used are in
  `/root/deploytmp/halving/` (`bin1_*`: no crn and backup knobs; `bin2_*`: this branch).
* Bench: `/root/deploytmp/halving/bench/run_arm.sh NAME KEYS SIMS N0 N1 OUT`. Results are in `bench/baseline.jsonl` (normal
  budgets), `bench/halving.jsonl` (fake arms) and `bench/extend.jsonl` + `extend_n256.jsonl` (seeds 480-959). The drivers are `baselines.sh`, `screen1.sh` … `screen6.sh` and `extend960.sh`.
* Reports:
  * `tools/mcts/turnhalving/arms.sh N ARM..` gives the paired summary against normal 64/16 on seeds 0..N-1, merging the fake-opponent
    bench file;
  * `tools/mcts/fakeopp/bench_report.py FILE REF ARM` gives the full table against any reference;
  * `tools/mcts/turnhalving/sims_report.py FILE` gives simulations per game and per second, and the halving counters.
* Probe and stability: `/root/deploytmp/halving/probe.sh NAME KEYS WORKERS`, then `tools/mcts/fakeopp/probe_report.py` and
  `tools/mcts/fakeopp_diag/stab_report.py`.
* Identity: `/root/deploytmp/halving/ident/`, `tools/mcts/turnhalving/same_lines.py`.
