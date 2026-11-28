# Making the generation teacher stronger (branch mcts-generation-improvement-1)

Lane started 2026-11-28 20:50 Berlin. Running log: `/root/deploytmp/generation-improvement/LOG.md`. Generation is paused for this lane.
Status of this document: **interim** (2026-11-28 22:55 Berlin). No teacher improvement is demonstrated yet; the experiments that decide it are running.

## Summary (read this first)

1. **Goal (user):** "improve generation" means a stronger TEACHER: the search (net + MCTS, the seats it plays against, how targets are formed) that
   writes the policy and value targets, not more games of the same kind.
2. **What the existing data says** (no new games; `docs/MCTS_GENERATION_TEACHER_AUDIT.md`, branch `mcts-generation-improvement-existing-data-teacher-audit-1`):
   * The plateau is real with search on: over 209,498 pool tables the best net beats W5f 70.3 % [67.5, 73.0] head to head, but the pool gained
     +0.46 logit 11-21 -> 11-24 and only +0.10 since.
   * **Policy targets are one-hot on noise.** 90.9 % of recorded targets put > 0.99 on one option (entropy 0.040 nats); the search overrides the
     net's own choice on 44 % of records; yet two searches of the same position agree on only 65-69 % of choices, and the chosen root candidate beats
     the next one by only 0.4-2 pp win probability. Cause: `c_scale = 1.0` on min-max-rescaled Q (hard-coded until this lane).
   * A stale weak net (`warm-start-20261121-1200`, fitted strength 17.7 %) holds a pool slot: ~11 % of seats, counted "strong" in training (bug in `netpool_manifest.py`).
   * The adaptive (even-seed) schedule plays ~2.8 pp weaker and is on half of the tables.
   * 36 % of a seat's decisions are searched, 62 % are rule-bot code; the nine new kinds are never searched.
   * Value targets are TD(0.95) over the seat's own root values; the net's round-1 value is worse than a constant against the real outcome.
3. **New tools:** default-off seat keys `cscale`, `cvisit`, `qnorm`, `tcscale`, `kavg` (+`kmul`, `kavgk`, `kpick`), `ens`, `nodes`
   (`docs/MCTS_GENERATION_TEACHER_KNOBS.md`, branch `mcts-generation-improvement-teacher-search-knobs-1`; binary `/root/deploytmp/generation-improvement/bin/`),
   and a balanced head-to-head harness (the older `tools/mcts/budget/mk_h2h.py` layout gives one side the same faction deals: the budget study's head-to-head spread is partly that artefact).
4. **Running:** play strength of every knob (960 games per arm), target regret of ~22 settings against a 16 x 8192 reference, outcome-mixed value targets,
   student data scaling, and the paired-relabel student test (the claim). Results will be added in sections 4-8.
5. **Recommended generation configuration:** none yet. Independent of the outcome: remove `warm-start-20261121-1200` from the pool when generation resumes.

## 1. Definition of teacher strength

A teacher T = (evaluator net(s), search settings per decision kind, opponent/seat mix, target formation). Measures, in order of weight:

1. **Play strength at measured cost.** T in two seats against the current teacher (league-leader net, generator key, plain 256/64) in the other two,
   places x factions balanced every 48 seeds, fresh seeds 8,000,000+, te cards, no Support trades, bot v10. Win share of T's seats (50 % = equal),
   95 % interval; 960 games to screen (s.e. 1.62 pp), 3,840 to claim (0.81 pp). CPU-seconds per game reported.
2. **Target quality on fixed positions.** Regret of T's pick and of T's target (sum of target mass x reference Q loss) against a 16 x 8192 uncapped reference
   on the 960 stratified rows of the budget study; argmax agreement, TV, entropy; cluster bootstrap over the 30 games.
3. **Value-target accuracy** against the realised outcome (Brier / CE by round).
4. **Student test (the claim).** Students trained on T's targets vs on the standard teacher's targets on the SAME positions (paired relabel), training-seed
   replicates and a second independent standard relabel as noise control: student prior regret on the reference rows, held deltas vs W5f on ref4,
   prior-only vs three rule bots v10, prior-only head to head vs the standard student.

"Policy-improvement gap" = (net + search) over the same net prior-only.

## 2. Seeds (8,000,000+; none used before)

| range | use |
|---|---|
| 8,000,000-8,089,999 | teacher head-to-head benches (knob arms 8,012,000-8,018,479; extensions 8,020,000+) |
| 8,090,000-8,090,999 | knob smokes |
| 8,200,000-8,249,999 | student-scaling benches |
| 8,250,000-8,269,999 | outcome-mixed value benches |
| 8,270,000-8,299,999 | paired-relabel student benches |

## 3. Sub-lanes and where their results are

| sub-lane | branch | doc | result file under `/root/deploytmp/generation-improvement/` | state |
|---|---|---|---|---|
| existing-data teacher audit | `...-existing-data-teacher-audit-1` (6e60f01fa) | `MCTS_GENERATION_TEACHER_AUDIT.md` | `existing-data-teacher-audit/` | done |
| teacher search knobs | `...-teacher-search-knobs-1` (a459c7019) | `MCTS_GENERATION_TEACHER_KNOBS.md` | `bin/`, `smoke/` | done |
| teacher head-to-head bench | `...-teacher-head-to-head-1` | `MCTS_GENERATION_TEACHER_BENCH.md` | `teacher-bench/RESULTS.md` | running |
| knob target quality | `...-knob-target-quality-1` | `MCTS_GENERATION_KNOB_TARGET_QUALITY.md` | `knob-target-quality/RESULTS.md` | running |
| outcome-mixed value targets | `...-outcome-mixed-value-targets-1` | `MCTS_GENERATION_OUTCOME_MIXED_VALUE.md` | `outcome-mixed-value/RESULTS.md` | running |
| student data scaling and capacity | `...-student-data-scaling-1` | `MCTS_GENERATION_STUDENT_SCALING.md` | `student-scaling/RESULTS.md` | running |
| paired-relabel student test | `...-paired-relabel-student-test-1` | `MCTS_GENERATION_PAIRED_RELABEL_STUDENT_TEST.md` | `paired-relabel/RESULTS.md` | running |

(Branch names all start with `mcts-generation-improvement`.)

## 4. Results so far

* Harness null arm (leader vs itself, 240 games): 51.2 % +- 6.3.
* Knob smoke, 8 games each (CPU-s per game | one-hot targets | entropy): standard 48 | 90.6 % | 0.041; `kavg=2` 44 | 58.7 % | 0.288; `kavg=4` 40 | 47.4 % | 0.413;
  `cscale=0.1` 57 | 61.5 % | 0.214; `cscale=0.3` 46 | 80.0 % | 0.094; `qnorm=floor0.05` 54 | 74.2 % | 0.151; `tcscale=0.1` 47 | 61.2 % | 0.225 (same play as standard);
  `ens` of 3 nets 79; 1024/256 with `nodes=8192` 212.
* Student scaling, first point: warm from W5f on only 10,000 games gives ref4 policy CE -0.0121 / -0.0126 vs W5f (two subsets) against -0.032..-0.046 for the full ~300k set.

## 5. Open (not yet tested)

Tree reuse across determinisations; the opponent model in the tree (searcher's own net); searching more decision kinds; half budget for Move/Closing;
opponent diversity; reanalysis of old games with the latest nets at scale.
