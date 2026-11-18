# Firming the plain turn-horizon plan search (core-mcts-turn-horizon-firming-1, 2026-11-18)

User request (Felix, 2026-11-18): decide whether the plain turn-horizon plan search beats the normal search at equal seconds.

The plain turn-horizon plan search is `fakeopp=1,fakeopp_horizon=turn,fakeopp_blend=0`. It uses fake opponent menus, the W5f prior,
and the W5f value read at the seat's next action menu.

Earlier claim (`docs/MCTS_TURN_HALVING.md` 2b, 960 seeds, measured at box load 12-16):

* the plain turn horizon at 128/32 minus the normal search at 128/32: +3.2 ± 1.7;
* the plain turn horizon at 128/32 minus the normal search at 256/64: +0.4 ± 1.7, at 53 % of its time.

STATUS: interim. Part of the bench was still running at the hand-off. The final numbers come from
`tools/mcts/turnhorizonfirm/firm_report.py /root/deploytmp/horizonfirm/bench`.

## Setup

* **Seeds:** fresh, 2,000,000-2,000,959, independent of the earlier 1,000,000 range. The place is (i / 24) % 4.
* **Seat spec:** W5f `m=8,gumbel=0,lead=product,hgate=1,reach=1`, S2 flags, against 3 rule bots v10.
* **Binary:** the halving branch's `bin2_mcts_tables`, copied to `/root/deploytmp/horizonfirm/bin_tables`. Every arm runs with
  `TI4_MCTS_SPEED=1`, which counts simulations and leaves play unchanged.
* **Workers:** arms ran two at a time with 3 workers each, so both arms of a pair saw the same load.
* **Load:** NOT quiet. A leaguecheck lane (6 workers) started about 2 minutes after the first pair, so the load was about 17 on 16
  cores throughout. Uptime is logged at the start and end of every arm in `bench/done`.
* **Timing:** besides wall seconds, the tables report `cpu_s`, the game thread's CPU time. It is less sensitive to the load, and it
  matched the wall time within 1 % here.

## 1. Time-matched bench (960 seeds per arm)

| arm | s/game (cpu) | sims/game | sims/s | win vs normal 128/32 | win by 5 / 6 / 7 | VP after r2 / r3 / r4 / r5 | end round |
|---|---:|---:|---:|---:|---:|---:|---:|
| normal-search-budget-128-32 | 6.51 (6.46) | 9,490 | 1,605 | (78.4 %) | | | |
| turn-horizon-plain-budget-128-32 | 6.65 (6.60) | 8,370 | 1,370 | **+1.8 ± 1.8** | +6.0 ± 1.3 / +6.9 ± 2.1 / +3.1 ± 2.0 | +0.23 / +0.31 / +0.35 / +0.37 (± 0.05-0.08) | -0.17 ± 0.04 |
| normal-search-budget-256-64 (101 of 960 at hand-off) | 12.5 | 18,640 | 1,580 | +6.9 ± 5.1 | | | |
| turn-horizon-plain-budget-64-16 (214 of 960 at hand-off) | 5.31 | 4,170 | 880 | +0.9 ± 3.8 | | +0.37 / +0.21 / +0.20 / +0.11 | -0.17 |

Not yet run at the hand-off: turn horizon 192/48, normal 64/16 (`laneD.sh`), and turn horizon 128/32 with resampled stored leaves
(`laneC.sh`).

* **Same seconds, fresh seeds:** the plain turn horizon at 128/32 is +1.8 ± 1.8 over the normal search at 128/32 (6.65 vs 6.51
  s/game). That is half the earlier +3.2. Pooled over both 960-seed sets it is about **+2.5 ± 1.2**.
* **Early VP is the robust part:**
  * VP is +0.23 to +0.37 after every round from 2 to 5, each 4-5 SE;
  * win by round 5 is +6.0 ± 1.3;
  * games end 0.17 rounds sooner.
* **The win split by the reference game's length** repeats the earlier lane's pattern. Where normal 128/32 needed 7+ rounds, the
  turn horizon is +7.1 ± 2.6; where it ended by round 6, the turn horizon is -4.9 ± 2.5. The split conditions on the reference's
  outcome, so it is not causal.
* **Against normal 256/64:** -5.9 ± 4.6 on the 101 seeds finished so far, at 6.65 vs 12.5 s. The earlier "equal to 256/64" is not
  confirmed yet.

## 2. Why the larger budget is cheap: stored leaves are hit again

The new counters (`rehits_per_search`, `rehit_share`, `leaves_per_search` in the `fakeopp` block; build `bin_firm`) show the
following:

* **Turn horizon at 128/32:** 45.4 simulations per fake search, of which 15.3 are fresh leaves. **66 %** of the simulations end at a
  leaf that is already stored (the horizon or the game's end). Those re-hits back the stored value up again at no engine or net cost.
  The counted share (0.665) equals the share inferred from `1 - leaves / sims`.
* **Turn horizon at 64/16:** 22.7 simulations per search, 11.1 fresh leaves, a re-hit share of 51 %.
* **Cost:** doubling the budget adds 38 % fresh leaves, and the fake search goes from 27 to 34 ms (+25 %).
* **What the re-hits do:** the own turn has few searched decisions, so its subtree is soon fully expanded. Extra visits then
  concentrate on the best own-turn line, and the root's q moves from the mean toward the max over own-turn plans. The extra budget
  sharpens the plan; it does not add new information.
* **Planned decomposition:** compare the resample arm (`fakeopp_resample=1`: every re-hit plays its last stretch again with a fresh
  random stream, about 2.1x the search time, 13.4 s/game on a 6-game check) with the cached arm.
  * If the resample arm wins about as much: the caching is a free speed-up, and the gain is the plan itself.
  * If it wins more: noise is the bottleneck.
  * TH 64/16 vs normal 64/16 (both pending) gives the plan effect at equal nominal simulations.

Key off = identical games: on 24 tables, `bin_firm` without the key gives 24/24 lines identical to `bin_tables` (every field but
seconds, cpu_s, fakeopp and speed).

## 3. What it changes in play (100 paired games, seeds 0-99, normal 128/32 vs turn horizon 128/32)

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
* **Own losses on its own turns are about halved** (rounds 2-6), so its attacks are more efficient.
* **Play style (all 960 pairs):**
  * own actions per round: 6.27 vs 8.33 (-2.06 ± 0.05);
  * mostly fewer transactions (trade deals: 0.7-1.3 vs 2.1-2.9 per round from round 2) and fewer tactical actions from round 4;
  * searched questions per round: menu -2.0, move -0.9, activation -0.7, closing +1.7.
* **Late game is weaker:** the lead at the end of round 7 is -0.37 vs -0.06.

**Answer:** this is a style change, not a pure efficiency gain. The search front-loads expansion (Technology plus planet grabs),
trades less, and is ahead in VP through round 5. It loses some of that late.

## 4. Verdict (interim) and production recommendation

* **Equal seconds:** the plain turn horizon at 128/32 is ahead of the normal search at 128/32. The gain is consistent in VP (rounds
  2-5, 4-5 SE). In win it is +1.8 ± 1.8 on fresh seeds and about +2.5 ± 1.2 pooled, which is positive but under 2.5 SE.
* **Against normal 256/64:** "equals 256/64 at half the time" is not confirmed (-5.9 ± 4.6 on 101 seeds so far). The 256/64 arm's
  completion decides it.
* **Recommendation:**
  * do not replace the strong level (u256) on this evidence;
  * for the fast level (c40, about 64/16-class seconds), the turn horizon at 64/16 costs 5.3 s vs about 3.5 s for normal 64/16, so it
    is not a same-seconds swap either;
  * per the evaluation policy (adopt on a positive estimate for cheap changes), it is a candidate for a mid level at about 6.5 s if
    such a level is wanted. Keep the default off.

## 5. Reproduction

* **Bench:**
  * `/root/deploytmp/horizonfirm/bench/run_arm.sh NAME KEYS SIMS [N0 N1]` writes `<arm>.jsonl` and `answers-<arm>.jsonl`;
  * the drivers are `laneA.sh` … `laneD.sh`, and `bench/done` logs the load.
* **Report:** `tools/mcts/turnhorizonfirm/firm_report.py /root/deploytmp/horizonfirm/bench [REF ..]`.
* **Identity:** `tools/mcts/turnhorizonfirm/ident_check.py NEW REF`.
* **Divergence:** `fakeopp_diag --answers A,B > diag.jsonl`, then `tools/mcts/fakeopp_diag/pair_report.py diag.jsonl REF ARM`.
* **Build:**
  * `cargo build --release -p ti4-mcts --bin mcts_tables --bin fakeopp_diag` (target `/root/deploytmp/horizonfirm-target`);
  * tests: `cargo test -p ti4-mcts --lib halving_tests` (2 pass, `fakeopp_resample` parsing included).
