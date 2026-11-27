# Is determinisation the dominant noise in search targets? (branch mcts-determinisation-noise-1)

Question (2026-11-27): docs/MCTS_BUDGET_TARGETS.md concluded "determinisation noise dominates" the target noise of a search. Its only evidence was that two searches
with different seeds disagree (argmax ~60-65 %), which changes three random streams at once. This study separates them. Run 2026-11-27 22:00 - 2026-11-28 00:30 Berlin,
4 threads, `nice`. Scratch data `/root/deploytmp/determinisation-noise/` (519 MB, 128 reanalyse runs); scripts `tools/mcts/determinisation/`; full tables
`docs/mcts_determinisation_data/analysis_full.md` (every group, every arm, both budgets, with 95 % cluster-bootstrap CIs over the 30 held games).

## Summary (read this first)

1. **Answer: determinisation is the largest single noise source, but it is NOT dominant: about 45 % of the between-search variance. The chance RNG inside the tree is about 37 %, the Gumbel
   root noise about 18 %.** Shapley split over the full 2^3 design of total policy variance (share of the all-streams-varied arm; 256/64: det 0.44 [0.41,0.47], chance 0.36 [0.33,0.39],
   Gumbel 0.20 [0.16,0.23]; 1024/256: 0.46 [0.43,0.48] / 0.38 [0.35,0.41] / 0.16 [0.14,0.18]). Same split for argmax disagreement. By kind the picture is the same: draft det 0.53 / chance 0.47 /
   Gumbel 0.00; move 0.43 / 0.52 / 0.05; closing 0.41 / 0.40 / 0.19; secondary 0.62 / 0.38 / 0.00; menu+activate 0.46 / 0.37 / 0.18 (256/64). The streams interact strongly: the single-factor variances add up to
   163 % of the all-varied one, so "% due to X" depends on the accounting; every accounting we tried (Shapley, removing one factor from the full arm, adding one to the empty arm) gives determinisation 22 % (removing it from the full arm: 0.289 -> 0.225) to 69 % (adding it alone to the empty cell: 0.199 of 0.289), never 100 %.
2. **Varying only one stream already costs a lot of agreement** (pairwise argmax agreement of two searches, 960 rows, 256/64): identical repeat 100 % (control OK) | Gumbel only 90.3 % | chance rng only 81.1 % |
   determinisation only 77.9 % | all three 68.7 %. At 1024/256: 91.5 / 77.4 / 73.5 / 64.9 %. The old "60-65 %" is the all-three number.
3. **Oracle test (search the TRUE hidden state, chance and Gumbel still varied): 75.3 % pairwise agreement vs 68.7 % with sampled determinisations (256/64); 71.0 vs 64.9 % at 1024/256.** Knowing the hidden state removes only
   ~6 pp of the 31 pp disagreement; with the real hidden state the searches STILL disagree on 25 % of the argmax. So 3/4 of the disagreement survives perfect information. Oracle also changes nothing about the
   shape of the problem by kind (closing stays at 53 % agreement even with perfect information: noise-bound by chance rolls and by tiny Q differences, not by hidden information).
4. **Determinisation is a small but real bias, not only noise.** Noise-corrected squared distance between the mean policy of sampled determinisations (16 searches) and the mean policy of oracle searches (8): bias^2 = 0.054 [0.042,0.066]
   at 256/64, i.e. 0.18 [0.14,0.23] of one search's total variance (0.16 at 1024, 0.15 at 128). Argmax of the two means agrees on 79 % of rows (75.7 % at 1024). So the sample average does NOT converge to the oracle; it converges to
   a somewhat different (hidden-information-averaged) target: that is expected and arguably the right target for a player who does not know the hidden state; the cheating target is not what we want to imitate.
5. **K-averaging converges slowly after K ~ 4, and against the deep reference it plateaus at a bias, not at zero.** Mean of K all-varied 256/64 searches vs the mean of 8 independent ones (TV): K=1 0.306, 2 0.234, 4 0.182, 8 0.150 (argmax
   agreement 73 -> 75 -> 78 -> 80 %), the change per doubling shrinks -0.072, -0.052, -0.032 (and from the reference's side the plateau is 1/sqrt(8) noise of the comparison set). Against the uncapped 8192 reference the TV goes 0.434, 0.392, 0.384,
   0.376, 0.373 for K = 1,2,4,8,16 (agree 56.8 -> 59.1 %): nearly all of the gain is in the first doubling or two (the reference itself only has 2 searches and a 64.5 % leave-one-out ceiling).
   At EQUAL total sims (1024): 1 x 1024: TV 0.411, agree 59.0 [56.4,61.2] %; **2 x 512: 0.368, 62.0 [59.5,64.6] %**; 4 x 256: 0.383, 59.3 %; 8 x 128: 0.396, 56.0 %. So K=2-4 is the optimum of this budget; 8 x 128 is already too shallow.
   By kind: draft prefers depth (1 x 1024 agree 72 % vs 4 x 256 62 %, 8 x 128 51 %); menu+activate, closing and move prefer 2-4 searches (closing 37 % -> 43 %).
6. **Recommendation for data generation:** averaging a few independent searches is worth about as much as 2x depth at the same cost: use K = 2 x 512 (or 4 x 256) averaged soft targets for menu+activate, closing and move, keep single deep
   searches for draft. It is not a miracle lever: every independent search redraws all three streams, so the average removes all noise at 1/K, and even the oracle (perfect hidden information) still disagrees with itself on 25 % of argmaxes.
   Gumbel noise (~18 %) is the cheapest to ignore. The root VALUE noise is almost all determinisation (s.d. 0.71 of 0.78 pp).

## 1. The RNG streams of one search (read from `crates/ti4-mcts/src/agent.rs`, `search.rs`)

Per search of a seat (`MctsAgent::search`), by default all derived from `cfg.seed` (the spec seed mixed with game seed and seat in `seats::build_seat`; `mcts_reanalyse --salt/--repeats` XOR a salt into it):

| stream | where | what it drives |
|---|---|---|
| root stream `SearchRng::at(seed, [decision, actor, root])` | `agent.rs` | first the `full` draw; then **(a) determinisation** (`Hidden`: `ti4_engine_search::determinize`, hidden decks redrawn, consistent with the seat's view); then the SAME stream continues as **(c) the Gumbel root noise** (`Searcher::run`: `gumbel(rng) * gumbel_scale` per candidate) |
| node keys `child_key(seed ^ decision*c, actor, 3)` | `agent.rs` `fresh_key`, `search.rs` | **(b) chance RNG**: every node key is derived from the root key; it seeds chance rolls (combat hits etc. sampled from `SearchRng::at(key, ..)`), the rule-bot delegates in the tree (`RuleBotAgent{seed: Some(key)}`) and the fresh-node class draws; also decks drawn in the tree after the root |

So one seed changes all three at once, and the Gumbel draws are not even independent of the determinisation (consecutive draws of one stream). The net is deterministic.
No existing flag separated them. New env knobs (read once, `agent.rs::noise_knobs`; default behaviour unchanged when unset): `TI4_NOISE_SPLIT=1` (the base seed then only drives the `full` draw; determinisation, Gumbel and chance get their own
streams), `TI4_SALT_DET`, `TI4_SALT_GUMBEL`, `TI4_SALT_CHANCE` (u64, each XOR-mixed into its stream only), `TI4_ORACLE=1` (root = `PerfectInformation`: `pos.fork_search()`, the real decks; chance rolls and Gumbel still vary).
Not a pure separation: chance draws inside the tree also include hidden-information draws made after the root (exploration, action-card draws), so "chance" contains some deeper determinisation (see caveats).

## 2. Design

960 rows of the 30 held games of the budget study (`/root/deploytmp/budget-targets/tab/rows.txt`, stratified: menu 200, activate 120, draft 80, secondary 120, closing 120, move 120, other 200), W5f (`reach-w5f`), te cards, no Support trades,
bot v10, `mcts_reanalyse` (full searches, one per run, `--repeats 1 --salt 0`, the same spec as the budget study), 2048-node cap as default (all budgets used here are below it). `TI4_NOISE_SPLIT=1` in ALL arms (so the control cell is the same in all).
Arms (names unique; all other streams held at salt 0): `identical-repeat-control` (2 runs), `determinisation-only-varied`, `chance-rng-only-varied`, `gumbel-only-varied`, `determinisation-and-chance-varied`, `determinisation-and-gumbel-varied`,
`all-three-varied`; oracle versions (true hidden state: `oracle-identical-repeat-control`, `oracle-chance-only-varied`, `oracle-gumbel-only-varied`, `oracle-hidden-state-all-else-varied` = chance+Gumbel varied). 4 repeats per arm at 256/64
and 1024/256 (8 for `all-three-varied`, `determinisation-only-varied` at 256, oracle and `all-three-varied` at 1024; 16 / 8 for the K curve at 256, 8 / 8 at 128/32 and 4 at 512/128). Reference for "mass" and "agree with ref": the budget study's two 8192/2048 uncapped searches.
Metrics per row, averaged over rows, 95 % CI by cluster bootstrap over the 30 games: pairwise argmax agreement of the repeats, pairwise TV, **total policy variance** (sum over options of the variance over repeats; used for the variance split), root value s.d.
Shapley split: the cube cells {} = identical repeat, {D},{C},{G},{DC},{DG} the single/double arms, {CG} = oracle arm (the determinisation fixed at the truth), {DCG} = all-three-varied; value = per-row variance (or disagreement); the share of each factor is its average marginal contribution over the 6 orderings divided by value(DCG).
Analysis: `tools/mcts/determinisation/analyze_noise.py`; runs: `run_arm.sh`, `queue.sh`, `queue2.sh`.

## 3. Results

### 3.1 Per-arm agreement (all 960 rows)

| arm | 256/64 agree % | 256/64 TV | 256/64 variance | 1024/256 agree % | 1024/256 TV | 1024/256 variance |
|---|---|---|---|---|---|---|
| identical-repeat-control | 100.0 | 0 | 0 | 100.0 | 0 | 0 |
| gumbel-only-varied | 90.3 [88.6,91.9] | 0.096 | 0.086 | 91.5 [90.3,92.7] | 0.084 | 0.079 |
| chance-rng-only-varied | 81.1 [79.2,83.0] | 0.187 | 0.172 | 77.4 [75.5,79.4] | 0.226 | 0.216 |
| determinisation-only-varied | 77.9 [76.2,79.6] | 0.219 | 0.199 | 73.5 [71.7,75.3] | 0.265 | 0.254 |
| determinisation-and-chance-varied | 72.9 [71.1,74.6] | 0.273 | 0.252 | see full tables | | |
| determinisation-and-gumbel-varied | 73.0 [71.1,74.9] | 0.269 | 0.246 | see full tables | | |
| all-three-varied | 68.7 [67.3,70.1] | 0.312 | 0.289 | 64.9 [63.4,66.4] | 0.350 | 0.338 |
| oracle-chance-only-varied | 82.2 [80.3,84.1] | 0.178 | 0.164 | 75.9 [73.6,78.0] | 0.239 | 0.230 |
| oracle-gumbel-only-varied | 89.6 [88.4,90.9] | 0.103 | 0.092 | 91.5 [90.2,92.9] | 0.085 | 0.079 |
| oracle-hidden-state-all-else-varied | 75.3 [73.7,77.0] | 0.246 | 0.225 | 71.0 [69.5,72.7] | 0.288 | 0.277 |

Root value s.d. (pp): all-three 0.78 / 0.93 at 256 / 1024; determinisation-only 0.71; chance-only 0.21; Gumbel-only 0.05; oracle all-else 0.26. **The root value noise is almost entirely determinisation** (0.71 of 0.78), unlike the policy:
the value is where the hidden state matters; the policy is dominated by sampling noise in the visit distribution. Reference mass / agreement with the 8192 reference is the same in every arm (56-57 % at 256, 59-60 % at 1024): none of the arms is a better target, they are all equally noisy samples around the same thing.

### 3.2 By kind (256/64, pairwise agreement %: all-three / determinisation-only / chance-only / Gumbel-only / oracle all-else), shares from the Shapley table

| kind (rows) | all-three | det only | chance only | Gumbel only | oracle all-else | Shapley share det / chance / Gumbel |
|---|---|---|---|---|---|---|
| menu+activate (320) | 63.7 | 74.1 | 77.5 | 88.5 | 73.1 | .46 / .37 / .18 |
| draft (80) | 76.9 | 84.5 | 86.0 | 99.2 | 86.5 | .53 / .47 / .00 |
| move (120) | 81.9 | 88.5 | 89.2 | 100.0 | 85.4 | .43 / .52 / .05 |
| closing (120) | 47.6 | 61.3 | 62.2 | 86.2 | 53.4 | .41 / .40 / .19 |
| secondary (120) | 87.6 | 90.0 | 90.8 | 100.0 | 93.5 | .62 / .38 / .00 |

Gumbel noise is irrelevant where there are few candidates (draft, move, secondary: 99-100 % agreement). Closing is the noisiest kind in every arm (oracle 53 %) and nothing helps it but averaging.
Intervals: 80-320 rows per kind, CIs of 3-10 pp; see `docs/mcts_determinisation_data/analysis_full.md`.

### 3.3 Oracle versus sampled (item 2 of the brief)

* Pairwise agreement: oracle 75.3 % vs sampled 68.7 % (256/64); 71.0 vs 64.9 (1024/256). One search against the mean of the others of its own arm: oracle TV 0.239, argmax 78.3 %; sampled TV 0.306, 73.5 %.
  The oracle's own searches therefore still disagree on 22-25 % of the argmax even though all hidden information is known: **the noise is mostly elsewhere (chance RNG in the tree, Gumbel, and the net/tree dynamics), not in the hidden state.**
* Bias (noise-corrected, mean sampled vs mean oracle): bias^2 0.040 / 0.054 / 0.054 at 128 / 256 / 1024 sims, 0.15-0.18 of a single search's variance; argmax of the two means agrees 81.8 / 79.1 / 75.7 %.
  By kind at 256/64 bias^2 / single-search variance: menu+activate 0.24 [0.14,0.38], closing 0.10, draft 0.09 [-0.06,0.27] (noisy), secondary 0.41 [0.08,0.87]. Hidden information does shift the target systematically,
  most on secondary and menu+activate; the oracle mean and the sampled mean are different targets, and the sampled one is the one a non-cheating player should imitate.
* Sampled mean to oracle mean, TV by K (256/64): 0.302, 0.247, 0.205, 0.180, 0.167 (K = 1, 2, 4, 8, 16); the floor is not zero (the oracle mean has 8 searches of noise and the bias above).

### 3.4 K determinisations, equal total simulations

See summary item 5 and `analysis_full.md`. 1 x 1024 / 2 x 512 / 4 x 256 / 8 x 128 against the 8192 reference: TV 0.411 / 0.368 / 0.383 / 0.396, agree 59.0 / 62.0 / 59.3 / 56.0 %, mass 58.5 / 59.1 / 57.9 / 55.5 %.

## 4. Caveats (what the data does and does not show)

1. **"Chance RNG" is not pure dice.** One salt on the node keys changes everything below the root that is sampled: combat hits, the rule-bot seeds at every delegated question, fresh-node class draws, and hidden-information draws made after the root
   (action-card and exploration draws in the tree). Part of "chance" is therefore deeper determinisation. Hence 45 % is a lower bound for "hidden-state randomness" and an upper bound for the root-determinisation proper; the cleanest statement is
   "the root hidden state is about 45 % of the variance, in-tree sampling about 37 %, root Gumbel about 18 %".
2. **Strong interactions.** Single-factor variances add to 163 % of the all-varied one (noise saturates: the search is chaotic, any perturbation moves visits a long way, and two perturbations are not twice as bad). The Shapley numbers split the
   total fairly but are not additive "causes"; the 2^3 cube has one structural substitution: the cell with determinisation fixed and chance+Gumbel varied is the ORACLE arm (true state), not a fixed sampled state.
3. **K-averaging cannot tell dice from hidden states**: each independent search redraws all three streams; a K-average with the SAME dice and different hidden states (or the reverse) would separate them; not run.
4. The oracle sees the true hidden decks including future draws inside the tree (it does not reshuffle them): a cheat, used only as a diagnostic.
5. One net (W5f), one map set (30 games, 960 rows), te cards, a 256/64 and 1024/256 budget; the 8192 reference has only 2 searches (leave-one-out ceiling 64.5 %), so "agree with the reference" is capped.
6. Per-kind groups are small (80-320 rows): interactions and the small bias numbers per kind have wide CIs; the pooled numbers are solid.
7. Variance is measured at the policy output; this study does NOT test whether the noise matters for training (the budget study says it does not move the plateau).
8. The code change is env-gated; the default path is byte-identical in behaviour (not re-verified with a unit test; `identical-repeat-control` = 100 % confirms the new split path is deterministic). No cargo tests were run (box load), only a release build of `mcts_reanalyse`.

## 5. Recommendation

* Training-data generation: **the lever is averaging a few independent searches (K = 2-4 at proportionally lower budget), not deeper single searches and not "more distinct hidden states" per se.** At equal cost 2 x 512 beats 1 x 1024 by 3 pp
  argmax agreement and 0.04 TV; 4 x 256 is about equal to it; 8 x 128 loses. Exception: draft, which wants depth (1 x 1024 72 % vs 4 x 256 62 %).
* Because even the oracle disagrees with itself ~25 % of the time, a hidden-state-only fix (e.g. a more careful determinisation sampler, belief tracking) cannot remove most of the target noise; removing 45 % of the variance at best.
* The root value noise IS determinisation (0.71 of 0.78 pp): if value targets ever need to be sharper, more determinisations per position is the right lever there.
* Next experiments if wanted: (i) K-averaging with hidden states varied but dice shared (and vice versa) to separate dice from hidden states in the average; (ii) train on 2 x 512 soft targets vs 1 x 1024 vs 4x games, at equal cost (the budget study's section-6 test); (iii) a root determinisation
  sampler that stratifies the K hidden states (antithetic / low-discrepancy draws) so K = 2-4 covers the hidden-state space better than independent draws.

## 6. Reproduce
```
# binary: CARGO_TARGET_DIR=/root/deploytmp/determinisation-noise/target cargo build --release -p ti4-mcts --features tools --bin mcts_reanalyse ; cp .../release/mcts_reanalyse /root/deploytmp/determinisation-noise/
bash tools/mcts/determinisation/queue.sh     # 112 runs, ~2 h at 4 threads (resumable)
bash tools/mcts/determinisation/queue2.sh    # the two pair arms (waits for queue.sh)
python tools/mcts/determinisation/analyze_noise.py /root/deploytmp/determinisation-noise/ra /root/deploytmp/determinisation-noise/analysis
```
Knobs: `TI4_NOISE_SPLIT=1 TI4_SALT_DET=n TI4_SALT_GUMBEL=n TI4_SALT_CHANCE=n TI4_ORACLE=1` (`agent.rs`). No new games were played; all rows are the held rows of the budget study (seeds 7,600,000+), so nothing was recorded for training.
