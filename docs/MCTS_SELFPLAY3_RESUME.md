# MCTS self-play loop 3 (lane selfplay-3): resume

Branch `core-mcts-selfplay-3`. It merges core-mcts-selfplay-2 (60e7aa847), core-bot-xxcha-1 (82e7cf18a), core-mcts-round-1 (8115b112a) and
core-mcts-attnpool-1 (53a9700aa). Not pushed. Live checkout, alpha and cron are untouched. No heavy gate. Page:
https://claude.ai/artifact/8KUZyzWT8DYHbrXDpGQeCe (private). JSON: `/root/deploytmp/mcts-selfplay/loop3-ab-report.json`.

## Code

| piece | where | what |
|---|---|---|
| tree kinds | `ti4-mcts-features/src/kind.rs` | 13 kinds. Added `PeaceAccords` (Strategy.PeaceAccords), `AgentPlanet` / `AgentInfantry` (Ggrocuto Rinn's ready and removal questions; the agent's use is the action-menu option), `Secondary` (Strategy.Follow + CrisisPact; Leadership's follow is its purchase question), `Research` (ResearchTechnology), `Construct` (PlaceStructure). Quash, token splits, payments and waiver details stay with the rule bot |
| features | `encode.rs`, **FEATURE_VERSION 2** | FG gets the kind one-hot (13). FA +41: the planet an option names (resources, influence, skip, legendary, mine / rival / free, exhausted, my infantry, rival ground, remove / keep; the system pointer), the agent's menu option (best own exhausted planet, own / rival exhausted counts), follow options (yes / skip / other, token cost, tokens after, ready resources and influence, exhausted worth, card initiative), research (colour, prerequisites) and structure (PDS / dock). The removal of enemy infantry (RULES_VERSION 37) is not assumed; the columns describe the option as offered |
| round mode | `ti4-mcts/src/round.rs` | MAJOR includes the new kinds |
| bot version | `ti4-mcts/src/seats.rs` | `set_bot_version` / `bot_version_from_args`. `play_table` installs the tuning on the thread, so the core driver (`mcts_eval` `mcts:` agents, `mcts_selfplay`, `mcts_tables`) plays rule bot v7. The lab's `set_bot_version` forwards to it |
| league | `mcts_selfplay --league A,B --league-frac F` | 1-2 seats of an earlier net at a share of the tables; only the learner's seats are recorded (`play_table_recording`); `league_*` numbers in `summary.json` |
| tables | `ti4-mcts/src/bin/mcts_tables.rs` | plays a JSONL list of tables with any seat specs (resumable) |
| ablation evaluator | `eval.rs` `NetValuePrior`; seat `eval=rule-net:PATH[,pw=W]` or `eval=flat-net:PATH` | the net's value with the rule bot's pick (or flat) as prior |
| ladder | `tools/mcts/ti4mcts/ladder.py` | Plackett-Luce (Hunter MM, Breslow ties, winner first, then VP), Elo scale with the rule bot at 0, a weak prior against the anchor, bootstrap 95 % over games |
| trainer | `selfplay_train.py` | `--imit-search-frac` / `--imit-keep-frac` / `--keep-kinds` (default move, closing); per-kind top-1 on whole imitation held shards (`imitation_top1_by_kind`, `_search_kinds`, `_keep_kinds`) and per-kind top-1 vs search |
| loop | `selfplay_loop.py` | `--bot-version`; league (gen 0 always plus a draw of earlier generations, `--league-size`); imitation anneal (`--imit-search` 0.05 falling linearly to 0 over `--imit-anneal` 5 generations, `--imit-keep` 0.05); gate 300 games (`--gate-sprt-stop` optional); `--ladder-tables` (candidate, two of league / rule, one rule bot); bench every `--bench-every`; ladder over gates, tables and benches; promotion = SPRT H1, else the ladder rating above the best's |
| pages | `loop3_page.py` (one loop), `ab_page.py` (the A/B), `rescore_nets.py` (common held set) | |

Tests: ti4-mcts 20 unit + 9 game; ti4-mcts-features 7; ti4-mcts-lab `tests/features.rs` 9 (new: the Xxcha kinds and their columns); ti4-mcts-net
parity (tiny fixture regenerated on v2); Python 21 (ladder fit recovers known strengths, ties, by-kind imitation share). check_layers core / search /
mcts 0, production graph strict 0, lint_core 0 hits, clippy_core 41 = baseline. Clippy on the mcts crates is clean apart from 2 warnings in
`ti4-rule-bot/src/agenda_vote.rs` tests (from xxcha-1).

## Data and run-v3

`/root/deploytmp/mcts-data/v7`: `mcts_dataset --bot-version 7 --first 310000 --games 12000 --workers 2`, 0 errors, 1.96 M records (secondary 269 k,
research 190 k, construct 95 k, peace 33 k, agent planet / infantry 52 k / 24 k). Rule-bot win shares: Sol 37.8, Jol-Nar 24.1, Letnev 22.8, Xxcha 15.4 %.

run-v3 (`/root/deploytmp/mcts-data/run-v3/{mean,attn}`, `train-v3.sh`): d 48, 3 heads, ff 96, 5 epochs, seed 0, 1 thread each, the same 6 held shards.

| | mean | attn |
|---|---:|---:|
| value CE (faction prior 1.361) | 1.054 | 1.073 |
| policy CE / top-1 | 0.508 / 81.9 % | 0.540 / 81.0 % |
| greedy vs 3 v7 rule bots (960 games) | 16.0 % (13.8-18.4), Δ -9.0 ± 3.4 | 12.4 % (10.5-14.7) |

Top-1 by kind (mean): draft 71.6, menu 88.1, activate 67.8, move 89.8, score 94.7, imperial 97.0, secondary 93.4, research 59.1, construct 91.1,
peace 98.0, agent planet 97.7. The greedy net is weaker than run-v2 (21.7 %), because it now also answers secondaries, research and placement.

## Loop 3: mean vs attention pooling (user 2026-11-08)

Two arms (`/root/deploytmp/mcts-selfplay/loop3-{mean,attn}`, `run_arm.sh`) differ only in the pool. Settings: 2 workers, 2 generations,
self-play 20 min (about 300 games, 32/8, Gumbel 1, 15 % rule tables, 35 % league), gate and bench 64/16 with Gumbel 0, gate at most 300 games,
48 ladder tables.

| | mean | attn |
|---|---:|---:|
| bench gen 0 (384 games) | 58.9 % (53.9-63.7) | 50.8 % (45.8-55.7) |
| bench gen 2 | 54.4 % (49.4-59.3) | 57.0 % (52.0-61.9) |
| ladder gen 0 / 1 / 2 | +133 / +158 / +170 | +123 / +155 / +168 |
| value CE vs TD, common held set, gen 0 / 1 / 2 | 1.105 / 1.084 / 1.083 | 1.140 / 1.114 / 1.108 |
| policy CE vs search, same set | 2.017 / 1.290 / 1.266 | 1.974 / 1.295 / 1.268 |

- Cross gate, attn gen 2 vs mean gen 2 (300 games): 46.3 % (40.8-52.0), SPRT H0.
- Paired bench, attn - mean: -8.1 ± 6.9 pts at gen 0, +2.6 ± 6.8 at gen 2.
- Every gate was undecided at 300 games, so every candidate was promoted on the ladder.

Imitation agreement on the search kinds went 81 % -> 69-70 % (intended). On the keep kinds (move, closing) it went 90 % -> 79-82 % (a warning). The
default search decides unit moves too (at half budget), so their search targets outweigh the 5 % imitation share.

Ablation (`loop3-evals/abl-rulenet.json` vs `loop3-mean/gen0/bench.json`: same seeds and places, same value net, equal simulations): the rule bot's
pick as the prior (mass 0.6) gives 48.2 % against the net prior's 58.9 %, paired -10.7 ± 6.2 pts. It also runs at 499 against 1,163 simulations per
second. The net's policy adds real strength.

Reading: attention pooling does not help on self-play targets at this scale; keep mean. Two generations of about 300 games are far too little
self-play for a learning curve; both arms are flat within the noise.

## Next

Run the loop longer on the mean net (many more games per generation, 4 workers when the box allows). Either exclude unit moves from the
imitation anneal, or give them a larger constant share. Consider promoting on a gate plus the ladder only once gates can decide (they need far
more than 300 games for a few points).
