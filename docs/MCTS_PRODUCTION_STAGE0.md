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

RESULTS FOLLOW (filled in by the pipeline).
