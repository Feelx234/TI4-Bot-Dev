# Firming the plain turn-horizon plan search (core-mcts-turn-horizon-firming-1, 2026-11-18)

User request (Felix, 2026-11-18): decide whether the plain turn-horizon plan search beats the normal search at equal seconds.

The plain turn-horizon plan search is `fakeopp=1,fakeopp_horizon=turn,fakeopp_blend=0`: fake opponent menus, the W5f prior, and the
W5f value read at the seat's next action menu.

The earlier claim (`docs/MCTS_TURN_HALVING.md` 2b, 960 seeds at load 12-16), for the turn horizon at 128/32:

* minus normal 128/32: +3.2 ± 1.7;
* minus normal 256/64: +0.4 ± 1.7, at 53 % of its time.

## Setup

* **Seeds:** fresh, 2,000,000-2,000,959, independent of the earlier 1,000,000 range. The place is (i / 24) % 4.
* **Seat:** W5f `m=8,gumbel=0,lead=product,hgate=1,reach=1`, S2 flags, against 3 rule bots v10. Every arm has 960 seeds and 0 errors.
* **Binary:** the halving branch's `bin2_mcts_tables`, copied to `/root/deploytmp/horizonfirm/bin_tables`, with `TI4_MCTS_SPEED=1`
  (counts simulations; play unchanged).
* **Resample arm only:** `bin_firm`, this branch. Its key-off games are identical (24/24 lines, every field but the timings and the
  counters).
* **Workers:** two arms at a time, 3 workers each, so the two arms of a pair saw the same load.
* **Load:** the box was NOT quiet. A leaguecheck lane (4-6 workers) and the v5d generation (5 workers) ran alongside. The load was
  about 17 for the 128/32 pair and 9-11 for the later arms (start and end load per arm are in `bench/done`).
* **Timing:** the tables give wall s/game and `cpu_s`, the game thread's CPU time. The two agree within 1 %. The simulations per
  second of the normal arms (1,605-1,675) show at most about 4 % load inflation between pairs.

## 1. Time-matched bench (960 paired seeds per arm)

| arm | s/game (cpu) | sims/game | sims/s | win % | vs normal 64/16 | vs normal 128/32 | vs normal 256/64 | win by 5 / 6 / 7 vs normal 128/32 | VP after r2 / r3 / r4 / r5 vs normal 128/32 | end round |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| normal-search-budget-64-16 | 3.47 | 4,780 | 1,632 | 73.8 | | -4.7 ± 1.9 | -8.3 ± 1.8 | +0.4 / -3.5 / -4.9 | +0.01 / -0.04 / -0.15 / -0.16 | +0.02 |
| normal-search-budget-128-32 | 6.51 (6.46) | 9,490 | 1,605 | 78.4 | +4.7 ± 1.9 | | -3.7 ± 1.7 | | | |
| normal-search-budget-256-64 | 11.80 (11.78) | 18,710 | 1,675 | 82.1 | +8.3 ± 1.8 | +3.7 ± 1.7 | | +0.9 / +4.2 / +3.1 | +0.15 / +0.09 / +0.10 / +0.18 | -0.05 |
| turn-horizon-plain-budget-64-16 | 5.22 (5.20) | 4,180 | 894 | 77.6 | **+3.9 ± 1.9** | -0.8 ± 1.9 | -4.5 ± 1.8 | +3.5 / +7.2 / +2.4 | +0.23 / +0.29 / +0.31 / +0.30 | -0.18 |
| turn-horizon-plain-budget-128-32 | 6.65 (6.60) | 8,370 | 1,370 | 80.2 | +6.5 ± 1.9 | **+1.8 ± 1.8** | **-1.9 ± 1.7** | +6.0 / +6.9 / +3.1 | +0.23 / +0.31 / +0.35 / +0.37 | -0.17 |
| turn-horizon-plain-budget-192-48 | 7.46 | 12,570 | 1,811 | 77.9 | +4.2 ± 1.9 | -0.5 ± 1.9 | -4.2 ± 1.8 | +5.1 / +7.7 / +1.6 | +0.19 / +0.29 / +0.30 / +0.30 | -0.18 |
| turn-horizon-plain-budget-128-32-resample-stored-leaves | 11.63 | 8,450 | 762 | 79.4 | +5.6 ± 1.8 | +0.9 ± 1.9 | -2.7 ± 1.8 | +5.3 / +9.7 / +3.4 | +0.31 / +0.40 / +0.46 / +0.45 | -0.18 |

(± is the paired SE. The VP SEs are 0.05-0.08, and the end-round SE is 0.04.)

**Equal seconds.** The normal search's curve gives about 76.5 % at 5.2 s, 78.6 % at 6.65 s, 79.1 % at 7.5 s and 82.1 % at 11.8 s
(linear interpolation between 64/16, 128/32 and 256/64).

* Turn horizon 64/16 (77.6 % at 5.2 s): about +1 over the curve.
* Turn horizon 128/32 (80.2 % at 6.65 s): +1.8 ± 1.8 over normal 128/32, and about +1.6 over the curve. Pooled with the earlier
  960 seeds (+3.2 ± 1.7) it is about **+2.5 ± 1.2**.
* Turn horizon 192/48 (77.9 % at 7.5 s): about -1 under the curve.
* **Against normal 256/64** (11.8 s): turn horizon 128/32 is -1.9 ± 1.7, at 56 % of the time. That is about where the normal
  search's own curve puts a 6.6 s search (-3.5), so the edge over the curve is about +1.6. The earlier "equals 256/64" (+0.4) does
  not hold on fresh seeds.

**What is robust: VP and tempo.** Every turn-horizon arm is +0.2 to +0.4 VP ahead after rounds 2-5 (4-5 SE each). It wins by round
6 about 7-10 points more often, and its games end about 0.18 rounds sooner. Normal 256/64 gains only +0.1 to +0.2 VP over normal
128/32, but more of that turns into wins.

**Split by game length:** turn horizon 64/16 minus normal 64/16 is -0.7 ± 2.7 where the normal game ended by round 6, and
+7.4 ± 2.6 where it went longer. The 128/32 pair shows the same pattern (-4.9 / +7.1). The split conditions on the reference's
outcome, so it is not causal.

## 2. Why the larger budget is cheap, and what the plan is worth

**Stored leaves are hit again.** The new counters (`rehits_per_search`, `rehit_share`, `leaves_per_search` in the `fakeopp` block)
confirm the explanation:

| arm | sims / fake search | fresh leaves / search | re-hit share | ms / fake search |
|---|---:|---:|---:|---:|
| turn horizon 64/16 | 22.7 | 11.1 | 0.51 | 26.9 |
| turn horizon 128/32 | 45.4 | 15.3 | 0.66 (counted 0.665 = inferred) | 34.1 |
| turn horizon 192/48 | 67.9 | 17.9 | 0.74 | 37.7 |
| resample 128/32 | 45.3 | 45.3 (29.9 resampled) | 0 | 63.8 |

* **Few distinct own-turn leaves:** the own turn has few searched decisions, so the subtree below a root candidate is soon fully
  expanded. Tripling the budget gives only 1.6x the distinct leaves, at 1.4x the search time.
* **Re-hits cost nothing:** a re-hit backs up the stored value again, with no engine time and no forward pass. It moves the
  candidate's q from the mean toward the max over own-turn lines.

**Decomposition (win, ± SE):**
* **The plan itself** (horizon at the next own turn, at equal nominal budget 64/16): +3.9 ± 1.9 win and +0.22-0.46 VP, for +1.75
  s/game (fake searches cost 27 ms against about 17 ms for a normal 64/16 search).
* **Extra effective visits** (turn horizon 64/16 → 128/32 → 192/48): +2.6 ± 1.8, then -2.3 ± 1.7. VP is unchanged across the
  three. Within noise, the budget adds nothing after 64/16.
* **Fresh samples instead of stored values** (resample arm minus cached, 1.75x the time): -0.8 ± 1.7 win, VP +0.08-0.11. Noise
  from one stored sample per leaf is not the bottleneck either.

So essentially all of the measurable benefit is the plan, the own-turn lookahead to the next action menu, and it is already there at
64/16. The cheap re-hits explain why 128/32 costs little more than 64/16, not why it is good. The turn-horizon search therefore does
not scale with budget, while the normal search does: +4.7 per doubling, 64/16 → 128/32 → 256/64.

## 3. What it changes in play (100 paired games, seeds 0-99, plus kind counts over all 960 pairs; normal 128/32 vs turn horizon 128/32)

Tools: `fakeopp_diag` (copied from the diagnosis lane), `pair_report.py`, `bench_summary.py`. Outputs are in
`/root/deploytmp/horizonfirm/diag/`.

* **First divergence:**
  * every pair diverges in round 1;
  * by kind: menu 46, move 18, activation 11, secondary 11, research 9;
  * the dominant change, in 35 of 100 pairs, is a round-1 action menu where the turn horizon takes the Technology strategy action
    and normal takes a tactical action;
  * VP at the end of the divergence round: +0.14 ± 0.05.
* **State, turn horizon minus normal, at the first action-phase question of each round:**
  * round 2: planets +0.8 ± 0.2, resources +1.0 ± 0.3, ground forces +0.7;
  * round 4: ship cost +1.6 ± 0.7 halves, planets +0.75;
  * rivals hold slightly fewer ships and ground forces;
  * neutral planets taken in round 1: 3.25 vs 2.60.
* **Own ship losses on its own turns are about halved** (rounds 2-6), so its attacks are more efficient.
* **Play style (all 960 pairs):**
  * own actions per round: 6.27 vs 8.33 (-2.06 ± 0.05);
  * mostly fewer transactions (trade deals: 0.7-1.3 vs 2.1-2.9 per round from round 2) and fewer tactical actions from round 4;
  * searched questions per round: menu -2.0, move -0.9, activation -0.7, closing +1.7.
* **The lead at the end of each round:**

  | round | turn horizon | normal |
  |---|---:|---:|
  | 2 | -0.31 | -0.60 |
  | 4 | +0.04 | -0.31 |
  | 5 | +0.32 | +0.20 |
  | 7 | -0.37 | -0.06 |

  The late game is weaker.

**Answer:** this is a style change, not a pure efficiency gain. The search front-loads expansion (Technology plus planet grabs) and
trades less. It is ahead through round 5, and part of that lead fades late.

## 4. Verdict and production recommendation

1. **Firmed:** the plain turn horizon is a real gain over the normal search at equal nominal budget: +3.9 ± 1.9 win and +0.2-0.5 VP
   at 64/16.
2. **At equal seconds it is only marginally ahead:** about +1-2 points over the normal curve (+1.8 ± 1.8 on fresh seeds, about
   +2.5 ± 1.2 pooled with the earlier seeds). It does not equal normal 256/64 (-1.9 ± 1.7).
3. **Its benefit is the plan, not the extra visits.** The win does not grow from 64/16 to 192/48, and resampling stored leaves does
   not help. Above about 6.5 s, the normal search is the better use of time.
4. **Strong level (u256):** no. Normal 256/64 is better (+1.9) and scales; the turn horizon does not.
5. **Fast level (c40):** no. The turn horizon's floor is 64/16 at 5.2 s against 3.5 s for normal 64/16, and its fake searches cost
   27 ms each at that budget. It cannot reach c40's seconds.
6. **A mid level at about 6.5 s:** turn horizon 128/32 is the best measured option at that time (80.2 % vs 78.4 %). The edge is
   about 1 SE on fresh seeds, about 2 SE pooled, and the change is cheap. Under the adopt-on-positive-estimate policy it is
   defensible, if a mid level is wanted at all. Keep the default off.
7. **Next idea, cheap to test:** the gain is early tempo and the late game is weaker. A hybrid could use the turn-horizon search in
   rounds 1-4 and the normal search (at a higher budget with the saved time) later.

## 5. Reproduction

* **Bench:**
  * `/root/deploytmp/horizonfirm/bench/run_arm.sh NAME KEYS SIMS [N0 N1]` writes `<arm>.jsonl` and `answers-<arm>.jsonl`;
  * the drivers are `laneA.sh` … `laneD.sh`, and `bench/done` logs the load per arm.
* **Report:** `tools/mcts/turnhorizonfirm/firm_report.py /root/deploytmp/horizonfirm/bench [REF ..]`. It gives the table above,
  pairs against any reference, and the fake-search re-hit counters.
* **Identity:** `tools/mcts/turnhorizonfirm/ident_check.py NEW REF`.
* **Divergence:** `fakeopp_diag --answers A,B > diag.jsonl`, then `tools/mcts/fakeopp_diag/pair_report.py diag.jsonl REF ARM`.
  For kinds per round: `bench_summary.py BENCH REF ARM`.
* **New seat key:** `fakeopp_resample=1` (`crates/ti4-mcts/src/fakeopp.rs`, `Search::resample_leaf`).
* **Build:**
  * `cargo build --release -p ti4-mcts --bin mcts_tables --bin fakeopp_diag`. The bench binaries are in `/root/deploytmp/horizonfirm/`
    (the target directory was deleted);
  * tests: `cargo test -p ti4-mcts --lib halving_tests` (2 pass, `fakeopp_resample` parsing included).
