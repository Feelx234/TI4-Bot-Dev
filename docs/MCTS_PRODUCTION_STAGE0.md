# MCTS production, stage 0: headroom oracle, value probe, rule-bot knobs, dock leak, exploration tags

Branch `core-mcts-production-stage0` (from `core-mcts-distill-1`). Written 2026-11-10 (Berlin). No heavy gate, no push, no deploy.
Source design: `docs/MCTS_PRODUCTION_OPTIONS.md` on `core-theory-production-options` (recommendation "Stage 0").

Decision of the user (2026-11-10): the afterstate value-head chooser (option B) is built regardless, and the value head is trained for
it afterwards. Stage 0 therefore does NOT gate that decision and cannot end in "stop production search". The oracle (A) and the value
probe (B) are (1) the baseline and the evaluation yardstick of the chooser and (2) a generator of afterstate training data
(`/root/deploytmp/mcts-data/production/oracle/`). The thresholds below are a REPORTING yardstick: how much headroom the oracle sees and
how far the value head's ranking is from it.

## 0. Pre-registered thresholds (written before any result was looked at)

Written before the evaluation set was run; the only play seen so far is one smoke window (seed 1000000, 2 salts) that tested the tool.

* **Unit of analysis**: one production window of the net seat. Value of a bundle in a window = the net seat's final VP (and, second, its
  win share `z`) averaged over the salts. Same salts for every bundle of a window.
* **Winner's-curse control (cross-fit)**: salts 1..K are split into odd and even. The oracle picks the best bundle on one half and is
  scored on the other half against the rule bot's own bundle on that same other half; then the halves swap; the window's gain is the
  mean of the two directions. A window is **better** when that gain is > +0.05 VP, **worse** when < -0.05 VP, else **tie** (the oracle
  picking the rule bundle on the selection half counts as gain 0 for that direction).
* **P(improve)** = share(better) + 0.5 * share(tie), over windows, with a 95 % bootstrap interval over windows (10,000 resamples).
  Mean paired VP gain with its standard error and bootstrap interval; win-share gain likewise.
* **Oracle headroom is "material"** when the mean paired VP gain >= **0.15 VP** AND P(improve) >= **0.55** AND the lower bootstrap bound
  of the mean gain is > 0. Between the two thresholds (one met) it is "marginal"; below both "none seen".
* **Value probe yardsticks** (all computed over the same windows, bundles scored right after the window): (i) mean Spearman correlation
  between the value head's score of the bundles and their mean playout VP; (ii) share of windows where the value head's top bundle is the
  oracle's best bundle (all salts) or ties it (|mean VP difference| < 0.05), against chance (the mean of 1/number of bundles) and against
  the rule bundle's own share; (iii) regret in VP of the value pick against the best bundle, and its paired VP gain and P(improve)
  against the rule bundle on all salts (no winner's curse: the value pick does not look at the playouts). The value head "is already a
  usable chooser" when (iii) gives >= 0.10 VP gain and P(improve) >= 0.52; otherwise the dedicated production fine-tune of section 6 is
  the main route.
* **Rule-bot knobs (C) and dock leak (D)**: 384 paired games each (net seat 64/16 against three rule bots v7, the seeds of the
  net-d1 bench). Report win share with Wilson interval, paired VP difference with SE, P(improve) with bootstrap interval, and the MDE.
  A knob is an **adoption candidate** when the paired VP difference is > 0 and the win-share change is >= 0 (the rule of 2026-11-09:
  cheap positive estimates are adopted); **strong** when the lower 90 % bound of the VP difference is > 0.

## 1. Tools (this branch)

* `prodoracle` (`crates/ti4-mcts/src/bin/prodoracle.rs`): `scan` lists the production windows of a seat in a recorded table;
  `headroom` replays the table to a window (answer tape, exact: the replayed VP matches the table result), enumerates the legal bundles
  (DFS over the window's `produce_unit` questions, multisets, payments and placements by the rule bot), picks up to 10 candidates, plays
  each for K salts and writes one JSON line per bundle plus the afterstate records (v2 features) as a shard. See the header of the file.
* `forkeval` / `playlog` (cleaned copies of the playout-review tools; `forkeval` replays a deterministic tape to a decision, forces one
  answer, re-seeds chance and compares) and `Streams::reseed`, `Position::reseed_chance`, `seats::build_agents`, `seats::play_from`,
  `seats::play_table_wrapped`.
* `ti4_mcts::prodplan`: window detection, bundle enumeration, candidate generator, `ProdAgent` (plays a scripted bundle, explores, logs).
* Exploration tags (E): `--prod-explore EPS --prod-k K --prod-log auto|PATH` in `mcts_selfplay` and `mcts_tables`; section 5.
* Staged rule-bot knobs (C, D), `--bot-set key=value,...`; section 4.


## 2. A and B: headroom oracle and value probe (design as run)

* **Games and windows**: the recorded net-d1 64/16 table games of the distill bench (`/root/deploytmp/distill/tables-d64.jsonl`, seeds
  1000000.., net seat = seat 0, three rule bots v7). A replay of the answer tape reproduces the table result exactly (checked on 12
  tables: identical VP and `z` for all 12). 100 games were scanned (`production-stage0/scan-eval.jsonl`, 389 windows of the net seat);
  the evaluation set is **48 windows, 2 per (faction, round) cell for Sol, Letnev, Xxcha, Jol-Nar x rounds 1-6, 48 different games**
  (`select_eval.py`, fixed seed; `jobs-eval.txt`).
* **Bundles**: the engine's legal window tree is enumerated (DFS over the `produce_unit` questions, multisets, at most 3,000 per window;
  the payments and placements inside the window are the rule bot's). Candidates, at most 10, distinct as multisets: `rule` (the rule bot's
  own build), `save` (nothing; trade goods and planets stay), `all-ground`, `fighters`, `capital` (most resources in dreadnoughts,
  carriers, flagship, war sun), `mid-ships` (cruisers/destroyers), `max-spend`, `max-units`, `cheaper` (largest build costing at most
  60 % of the rule build), `more` (cheapest build costing more than the rule build). All are legal and cost-feasible by construction.
* **Playouts**: each bundle is played K = 16 times; chance is re-seeded with salt 1..16 (the same 16 salts for every bundle of a window,
  also mixed into the search seeds of the net seat); the continuation is the original table's seats: net-d1 at 64/16 plus three rule bots
  v7 (no cheaper continuation was needed), to the end of the game (cap 12 rounds).
* **Value probe**: the position right after the window (the first question after the seat's last window decision) is scored with the
  win head of net-d1 and of the start net (`loop3-mean/gen2`), as the net seat's win probability, for each bundle (salt 1; the window has no
  chance, so the afterstate is the same for every salt). Analysis: `tools/mcts/analyze_production_oracle.py`.
* **Data generator**: the same run writes, per bundle, the afterstate record (v2 features of this build, actor = whoever asks next) with the
  mean continuation outcome as value target (per-seat win share `z`, mean VP) as a standard shard (`oracle/eval/shards/o<seed>-<at>`),
  and a JSON line with every per-salt outcome. The state reference for later re-encoding is (game seed, seat specs, decision index `at`
  of the window start, bundle list): replay the table to decision `at`, play the bundle with `ProdAgent` (`force`), stop at the
  afterstate, encode with any feature version. The 48 evaluation windows (games 1000000-1000099) are the held-out set; the training windows
  come from other games (seeds 1100000+, never the same game id), generated with the exploration tags on so that production varies.
* Directory: `/root/deploytmp/mcts-data/production/oracle/{eval,train}/` (`o<seed>.jsonl`, `shards/`, `eval.done`, `train.done`).

## 3. Cost

One playout from the middle of a net-d1 64/16 game is about 4 s of one core when the box is idle (the box was at load 17 on 8 cores, so
about twice that). A window with K = 16 and 9 bundles is 144 playouts, 10 to 20 minutes of one core: the 48 evaluation windows are about
12 core-hours, 3 to 5 hours at 4 workers. A training window at K = 8 is half of that.

## 4. C and D: staged rule-bot knobs and the dock leak

All knobs are in the staged tuning table (default off in every version, including 7; set with `--bot-set key=value,...` of
`mcts_tables` / `mcts_selfplay`). They act ONLY at the net seat (`tuning::set_gate`: the three rule bots of the table keep the
unchanged bot). Because the net seat's strategic and movement questions are decided by the search, a knob that lives in the rule bot's
action pick only changes the production answers and the search's rollouts of that seat; the dock rule is therefore also implemented as a
seat-level override (below).

| knob | exact rule |
|---|---|
| `prod_tg_pay` (`prod_tg_round`=3) | from round 3 on, a resource bill is paid with trade goods before planets (the pay pick's score for a trade good is -100). Rationale: trade goods are not carried past the game's end; 28 % of spend is in the last two rounds. |
| `prod_ground_cap`=8 | with 8 or more own ground forces on the board a ground force's production weight is x 0.35 (the bot's own x 1.6 bonus applies below 6). |
| `prod_slot_fill` | with resources to spare (`rich`, >= 6), a non-fighter ship's weight per slot is x 1.25, so free slots take capital ships first. |
| `prod_dock_activation` (`prod_dock_spare`=5) | **exact rule**: at the net seat's action menu, when the seat's answer is "pass" or "take the strategic action", and the seat holds at least 1 tactic token and at least 5 spare resources (available resources minus the rule bot's reserve), and it owns a space dock in a system that holds no command token of its own, the answer is replaced by "take a tactical action"; at the activation question that follows, the system with the most own docks (and no own token) is activated, so a production window opens in it (one more window per round: the activated system then holds the seat's token). A rule-bot seat running the knob does the same inside `pick_action`. |

Smoke test (12 tables): the dock rule raises the production windows of the net seat from 4.5 to 8.1 per game; no engine errors.
Bench: 384 paired games (seeds 1000000-1000383), net-d1 64/16 seat 0 against three rule bots v7, variants `base`, `tg`, `gcap`, `slot`,
`dock`, `all3` (`production-stage0/bench/*.jsonl`); analysis `tools/mcts/analyze_production_bench.py base.jsonl tg.jsonl ...`.

## 5. E: exploration tags (verified)

`mcts_selfplay` and `mcts_tables`: `--prod-explore EPS --prod-k K --prod-log auto|PATH` (defaults off).
At each production window of an MCTS seat, with probability EPS (a hash of game seed, decision number and seat, so a game is
reproducible and replayable) the seat plays one of the first K candidate bundles (the list of section 2; the rule bundle is candidate 0,
so a draw of 0 is not an exploration) instead of the rule bot's build; `explored` is true when the drawn bundle is not the rule bundle.
The log (`prodlog.jsonl` next to the shards with `auto`, one JSON line per window) has: `game`, `seat`, `round`, `system`, `decision`
(index of the window's first question: the state reference, replay the game to it), `slots`, `leaves` (number of legal bundles),
`candidates` (name, picks, spent), `rule`, `chosen`, `explored`, `spent`, `costs`, and the seat's `before`/`after` facts (trade goods,
commodities, tactic tokens, VP). Resources before/after are reported as trade goods and spent resources; the planets' resources are
not part of the log.

Check (12 tables of the d64 bench, 2 workers): with the flags off the results (`vp`, `z`) are identical to the recorded results for
12 of 12 tables; with `--prod-log` only (explore off) 12 of 12 are identical; with `--prod-explore 0.5 --prod-k 6` play changes
(1 of 12 identical), 54 windows were logged, 20 explored. No long generation was started.

## 6. The afterstate chooser (option B): plan

**What it is.** At a production window of the net seat, instead of the rule bot's one-unit-at-a-time answer, generate up to 48 candidate
bundles, score the position after each bundle with a value net, and play the best.

1. **Candidate plan generator.** `prodplan::enumerate` gives all legal multisets (cap 3,000; DFS with the payments by the rule bot).
   Prune to at most 48: always the rule bundle and `save`; the nine named types of section 2; then, for coverage, the legal bundles that
   maximise the rule bot's `worth` under a few weight vectors (the faction plan's unit weights, ground-heavy, ships-heavy), deduplicated by
   multiset; drop any bundle that a cheaper one beats in every unit count while leaving the same slots free. A window with 900 multisets
   is thus 48 candidates.
2. **Afterstate evaluation.** Play the bundle on a fork (payments and placements by the rule bot), stop at the position after the window,
   encode, one value forward pass (about 0.12 ms per record; 48 candidates = about 6 ms of net, plus 48 forks and encodings: roughly 20 to
   50 ms per window; 4.8 windows per seat and game = 0.1 to 0.25 s per game, against 4 s of search). Step 1: the value head of net-d1 as is
   (section 7 gives its agreement with the oracle). Step 2: a production fine-tune of the value head on the oracle shards.
3. **Training recipe (step 2).** Data: the afterstate records of `oracle/train` (target: per-seat mean win share of the K continuations and
   the mean VP; features at the afterstate). Loss: the usual value cross-entropy plus a pairwise ranking term over the bundles of one window
   (logistic loss on the difference of the net seat's value for a pair, weight 0.5, label = which bundle had the higher mean VP over the K
   salts; pairs with a mean-VP difference below 0.1 dropped as ties). Start from net-d1, learning rate 3e-5, 2 to 3 epochs, policy head
   frozen. Split BY GAME: the 48 evaluation windows (games 1000000-1000099) are the held-out set; the training games (seeds 1100000+) never
   share a game id with them; a validation slice of 10 % of the training games for early stopping.
4. **Metrics.** (a) top-1 agreement with the oracle winner (equal or tie within 0.05 VP), against chance and against the rule bundle; (b)
   regret in VP of the chosen bundle against the best (all salts); (c) P(improve) and paired VP gain of the chosen bundle against the rule
   bundle on the held-out windows (no winner's curse: the chooser does not see the playouts); (d) Spearman per window. Then the end-to-end
   paired bench: net seat with the chooser against the net seat with the rule bot's production, 384 or more seeds, 64/16, three rule bots
   v7, same seeds; percentages computed directly.
5. **Where it plugs in.** In `ti4_mcts::prodplan::ProdAgent`, which already wraps the net seat and already scripts a window's bundle
   (`force` / the exploration draw): at a window start run the generator, score the candidates with the net (`NetEvaluator` on the fork's
   afterstate, the same encoder as the search), and set the script to the best bundle. A seat spec flag (`prod=chooser`, default off)
   selects it; nothing in the engine or the search changes, the payments and placements stay the rule bot's. The re-encode path (features
   v3) uses (seed, `decision`, bundle) as the state reference.
6. **Cost and effort.** Per window 20 to 50 ms (above). Generator pruning and the chooser flag about 1 day; the fine-tune with the ranking
   loss about 1 day once the oracle data exists; the paired bench is hours of CPU.

The first version (step 1, net-d1's own value head, flag off by default) was NOT built in this pass: the box is saturated (load 17 on 8
cores) and the oracle data has to exist first to calibrate it.

## 7. Results

Pipeline finished 2026-11-10 17:44 (Berlin, T stage end 2026-11-11); A took 23:18-02:06, benches 02:06-02:43.

### A. Headroom oracle (48 windows, 48 games, K=16, 8.1 bundles per window, cross-fit odd/even salts)

| measure | value |
|---|---|
| mean paired VP gain of the oracle's pick over the rule bundle (cross-fit) | **-0.116 VP** (SE 0.071, 95 % boot [-0.258, +0.022]) |
| better / tie / worse (+-0.05 VP) | 16.7 % / 37.5 % / 45.8 % |
| P(improve) | **35.4 %** [25.0, 45.8] |
| win-share gain (cross-fit, tie +-0.01) | -0.031 (SE 0.019); better/tie/worse 14.6 / 45.8 / 39.6 %; P(improve) 37.5 % |
| in-sample best minus rule (winner's curse included) | +0.267 VP |
| pre-registered verdict (>= 0.15 VP and P >= 0.55 and lower bound > 0) | **none seen** |

The in-sample +0.27 VP is selection noise: on held-out salts the picked bundle is worse than the rule bot's own build. With K=16 and 8
bundles, the differences between bundles (typically 0.1-0.3 VP) are inside the playout noise. Every alternative bundle type is on
average WORSE than the rule bundle (all salts, VP minus rule): capital -0.08 (41 % better / 39 % worse), max-units -0.14, more -0.14,
max-spend -0.15, cheaper -0.28, save -0.29, mid-ships -0.31, all-ground -0.32, fighters -0.33. So the rule bot's production is already
a good local optimum against these alternatives; the only type with no real loss is "more capital".

By faction (cross-fit gain, P(improve), 12 windows each): Sol -0.05 / 45.8 %, Letnev -0.09 / 41.7 %, Xxcha -0.15 / 33.3 %, Jol-Nar -0.17 / 20.8 %.
By round (8 windows each): R1 -0.41, R2 -0.41, R3 -0.20, R4 +0.22, R5 -0.07, R6 +0.17 (n too small to read; the late rounds are the
only ones with a positive sign).
Training windows (149 games, 296 windows, 2,351 bundles, K=8, exploration on): cross-fit gain -0.068 VP, P(improve) 40.9 %, the same picture.

### B. Value probe (48 windows, same bundles)

| value head | mean Spearman vs playout VP | top pick = oracle best (or tie) | chance | rule bundle | regret | pick minus rule bundle (all salts) |
|---|---|---|---|---|---|---|
| net-d1 | +0.078 | 29.2 % | 26.7 % | 41.7 % | 0.453 VP | -0.186 VP [-0.335, -0.044], P(improve) 41.7 % [32.3, 51.0] |
| start net (loop3-mean) | +0.007 | 27.1 % | 26.7 % | 41.7 % | 0.471 VP | -0.204 VP [-0.336, -0.083], P(improve) 40.6 % [30.2, 51.0] |

The existing value heads do not rank production bundles: correlation about 0, top pick at chance level, and picking by the value head is
significantly worse than the rule bot's own bundle. (The value heads were never trained on afterstates that differ only in the purchase;
this is the case the production fine-tune of section 6 is for.) The yardstick "usable as is" (+0.10 VP, P >= 0.52) is not met.

### C. Rule-bot knobs (384 paired games, net-d1 64/16 seat 0 vs three rule bots v7, same seeds; base win 22.9 % [19.0, 27.4])

| variant | win | d win share (SE, MDE80) | paired dVP (SE) | 90 % lower | better/tie/worse | P(improve) |
|---|---|---|---|---|---|---|
| `prod_tg_pay` | 24.0 % | +1.0 (2.0, 5.7) | -0.005 (0.098) | -0.167 | 31.8/37.5/30.7 | 50.5 [46.6, 54.4] |
| `prod_ground_cap=8` | 23.4 % | +0.5 (1.4, 4.0) | +0.104 (0.070) | -0.011 | 14.8/72.9/12.2 | 51.3 [48.8, 53.9] |
| `prod_slot_fill` | 23.2 % | +0.3 (0.7, 1.9) | +0.042 (0.028) | -0.004 | 3.1/94.8/2.1 | 50.5 [49.3, 51.7] |
| all three | 23.2 % | +0.3 (2.0, 5.6) | +0.029 (0.102) | -0.140 | 34.4/34.6/31.0 | 51.7 [47.8, 55.7] |

By the pre-registered rule (dVP > 0 and win-share change >= 0): `prod_ground_cap` and `prod_slot_fill` are adoption candidates (small,
not strong: lower 90 % bounds just below 0); `prod_tg_pay` is neutral (dVP -0.005); the combination adds nothing. All are far below the
MDE, so they are "positive-estimate, cheap" changes only, not proven ones. They are consistent with section A: production tweaks move
the result very little.

### D. Dock-activation leak (same bench)

`prod_dock_activation`: win 28.1 % [23.9, 32.8] vs 22.9 %, **d win share +5.2 +- 2.5 (MDE80 6.9)**, paired dVP **+0.271 +- 0.131**
(90 % lower bound +0.056), better/tie/worse 37.0/29.4/33.6 %, P(improve) 51.7 % [47.7, 55.9]. This is the only knob with a lower bound
above 0 (strong by the pre-registered definition) and the largest effect of the stage: +5 points of win share, about 2 SE. The windows
per net-seat game rise from 4.5 to 8.1 (12 tables). The leak the production report named, "too few windows per seat-round", is real and
is worth more than any bundle choice inside a window. (One bench, 384 games: confirm with a second seed block before shipping.)

### E. Exploration tags and window counts

* Flags off: identical `vp`/`z` to the recorded results (12 of 12 tables); `--prod-log` alone also 12 of 12; `--prod-explore 0.5 --prod-k 6`
  changes play (1 of 12 identical), 54 windows logged, 20 explored. Windows per net-seat game: 4.5 (12 tables), 3.9 (100 scanned games).
* Stage T used `--prod-explore 0.3 --prod-k 8`: 149 games, 296 windows, 2,351 bundles with 8 outcomes each, 197 afterstate shards in
  `oracle/{eval,train}/shards`, state references (seed, decision index, bundle) in every line.

### Decision

The user decided that the afterstate value-head chooser is built regardless, so this is a yardstick, not a gate:

* **Headroom inside a window is not visible with this oracle**: the cross-fit gain is -0.12 VP (P(improve) 35 %), and every alternative
  bundle type is worse on average than the rule bundle. Where the chooser can win is at the margin (capital in late rounds, +0.2 VP in R4
  and R6, n = 8 each) and in faction cases the rule bot plays badly, which this 48-window sample is too small to show. Expect the chooser's
  gain per window to be small (<= 0.1 VP), and judge it only on the held-out windows with all 16 salts, never the in-sample best.
* **The off-the-shelf value head must not choose** (Spearman ~0, regret 0.45 VP, significantly below the rule bundle). The production
  fine-tune (section 6, 296 training windows now available, more can be generated) is the only route; the chooser should default to the
  rule bundle and deviate only when the fine-tuned value gap exceeds a margin.
* **Do first (cheap, positive)**: dock activation (+0.27 VP, +5.2 points), then `prod_ground_cap` and `prod_slot_fill`. These are bigger
  than anything seen inside windows. The chooser would then also see the new windows (8 per game instead of 4.5), which raises its value.
* The chooser build has not been started (per instruction).
