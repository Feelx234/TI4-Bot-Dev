# MCTS te redo: regenerated training games (all bots, several budgets, Support trades off), retrain, bench

Branch `core-mcts-te-redo-1` (from `core-mcts-features-v3`). Not pushed. Run 2026-11-12 (Berlin). Data and results under `/root/deploytmp/te-redo/`.

## 0. Card-set correction (coordinator finding, 15:00 Berlin)

In the bench harness an UNSET `TI4_MCTS_CARD_SET` means `te` (a rule-only run with the env unset reproduces the `=te` games exactly and differs from `=pok`; the budget-build lane's
scratch-v3 reference played with the env unset is game-for-game identical to the `s3-d64` row here). So ALL earlier data and benches (gen-a, gen-b, v7 imitation, the older rows,
the "pok" data of this lane's mix) were already `te`; `docs/MCTS_BOT_PLAN.md` and `docs/MCTS_TE_CARDS.md` call them "pok" (and `MCTS_TE_CARDS.md`'s "pok" rows were the default-env ones, i.e. te; its `=pok` rows were real pok).
Consequence: this redo is a regeneration on the SAME card set (te) with the Support knob ON, more bots and budgets, new seeds. The gain of te-s3 is from more and more varied data under the
knob, not from adapting to a new card set. The only real pok test here is the explicit-`pok` bench row (section 4). Where the setup says "old pok data" below it means old te data, trades on.

## 1. What was taken
* From `core-mcts-te-cards-1`: only `b585f351f` (env `TI4_MCTS_CARD_SET`, seat key `rule=KINDS`, error text with ask/answer, counts in table results); its mcts-bot/server edits dropped (those crates are not on this line).
* From `core-mcts-greedy-1`: only the rule-bot knob `no_support_trade` (rule-bot lib/tuning/holdings, `Position::support_vp`, `set_no_support_trade`/`install_tuning` in `seats.rs`, flag `--no-support-trade`, `support_vp` in table results). `BOT_VERSION` unchanged (knob off in every version, test added). Nothing of the greedy head.

## 2. Generation (`tools/mcts/te_redo/`: `make_tables.py`, `gen.sh`, `gen_stats.py`)
One resumable `mcts_tables` queue (14,000 tables in a seeded shuffle, so any stop leaves every cell at its planned share), `--record` (one feature-version-3 shard per game; replay from seed, place and seats is exact: checked on a pilot game), `TI4_MCTS_CARD_SET` set explicitly to te, `--bot-version 7 --no-support-trade`,
6 workers, 8 h timeout (stopped at 09:29 Berlin), box shared with other lanes (load 6-18; my workers ran un-niced). Map 4pLearnToPlayPoK, Sol/Letnev/Xxcha/Jol-Nar, seeds 2,000,000+ (seed % 24 = the seating, all 24 cycled), net seats at m 8, Gumbel 1, full 0.25.
Table types by seed: solo (one search seat + 3 rule bots v7) 48 %, mixed (four seats each drawn from the cells, rule bot as a cell too) 34 %, self-play (four seats of one cell) 14 %, four rule bots 4 %.
Cell weights (share of search seats; main teachers scratch-v3 and net-gb get the expensive and the round-deep budgets, weaker nets the minority): s3 16/4:4 64/16:10 256/64:12 r64/16:8 r256/64:12; gb 3, 8, 10, 5, 8; d1 64/16:3 256/64:3 r256/64:3; start 16/4:2 64/16:2 256/64:2 r256/64:1 (r = `mode=round`).
Cheap cells give many games, 256/64 and round-deep give the better targets.

Result: **5,057 games (0 errors, 0 unfinished), 542,375 records**, 34 worker-seconds per game, mean 7.26 rounds, Support vp 0 in every game. Games containing the cell / search seats:

| cell | games | seats |
|---|---:|---:|
| d1:256/64 | 268 | 330 |
| d1:64/16 | 246 | 311 |
| d1:r256/64 | 286 | 370 |
| gb:16/4 | 278 | 365 |
| gb:256/64 | 885 | 1236 |
| gb:64/16 | 692 | 905 |
| gb:r256/64 | 693 | 939 |
| gb:r64/16 | 480 | 638 |
| rule | 3317 | 8898 |
| s3:16/4 | 409 | 526 |
| s3:256/64 | 1020 | 1387 |
| s3:64/16 | 869 | 1155 |
| s3:r256/64 | 1033 | 1376 |
| s3:r64/16 | 733 | 978 |
| start:16/4 | 183 | 226 |
| start:256/64 | 178 | 224 |
| start:64/16 | 188 | 237 |
| start:r256/64 | 107 | 127 |

Table types: solo 2,438, mixed 1,706, self 727, rule-only 186 (no records). Round-deep and default searches both record valid full-search targets (docs/MCTS_DISTILL_RESULTS.md).

## 3. Retrain (`train.sh`; arm `te-s3`, init scratch-v3)
Recipe of the features-v3 lane (lr 3e-4, imitation 0.10 / 0.05 of the v7 shards, d48 mean pool, seed 0). Data: te redo 515,351 train records (4,627 games) + old gen-a and gen-b (v3 re-encodes, both te games with trades on) 460,204 records:
53 % redo : 47 % old; whole games held out (every 20th redo game: 243 games; gen-b every 20th: 75; gen-a's old 5 held shards); 6 passes over every record (22,864 steps, 57 min, 2 threads). v7 imitation = old shards (no new imitation data: rule-only games record nothing).
Held (43,296 records of redo + gen-a + gen-b held games) before -> after: policy CE 1.1888 -> **1.1509**, top-1 vs search 49.28 -> 51.61 %, value CE (TD) 1.1011 -> 1.0963, value CE (outcome) 1.0486 -> **1.0347**, imitation top-1 74.52 -> 76.23 %.
(One seed; the held set mixes redo and old games, so part of the CE gain is the data being born under the knob.) The net-gb arm was not run (gb is a v2 net, would need the v3 column expansion).
Net: `/root/deploytmp/te-redo/nets/te-s3/weights.t4w`.

## 4. Bench (`bench.sh`, `analyze_te.py`; te cards, Support knob on for ALL rows, baselines rerun; seeds 1,000,000..1,000,959, 24 seatings, 4 places, 3 rule bots v7, m 8, Gumbel 0; 0 errors, 0 unfinished in every row)
Win share (Wilson); paired share difference +- SE; paired VP difference +- SE; P(improve) [bootstrap 95 %]; s/game (loaded box).

| row | win share | vs | d share | d VP | P(improve) | s/game |
|---|---|---|---|---|---|---|
| te-s3 64/16 | 57.9 % (54.8-61.0) | scratch-v3 | +2.2 +- 2.2 | +0.15 +- 0.09 | 52.4 % [49.9, 54.9] | 8.2 |
| scratch-v3 64/16 | 55.7 % (52.6-58.8) | | | | | 8.7 |
| net-gb 64/16 | 54.1 % (50.9-57.2) | | | | | 7.7 |
| te-s3 64/16 | | net-gb | +3.9 +- 2.2 | +0.23 +- 0.09 | 52.7 % [50.3, 55.2] | |
| scratch-v3 64/16 | | net-gb | +1.7 +- 2.1 | +0.09 +- 0.09 | 51.5 % [48.9, 54.0] | |
| te-s3 256/64 | 67.1 % (64.0-70.0) | scratch-v3 | +0.3 +- 2.0 | +0.03 +- 0.07 | 50.3 % [48.0, 52.5] | 32.7 |
| scratch-v3 256/64 | 66.8 % (63.7-69.7) | | | | | 29.6 |
| net-gb 256/64 | 62.3 % (59.2-65.3) | | | | | 33.8 |
| te-s3 256/64 | | net-gb | +4.8 +- 2.0 | +0.17 +- 0.08 | 53.0 % [50.6, 55.2] | |
| scratch-v3 256/64 | | net-gb | +4.5 +- 2.0 | +0.13 +- 0.08 | 52.1 % [49.7, 54.4] | |

Explicit pok cards (the only real pok test; 240 seeds, knob on, 64/16): te-s3 64.2 % (57.9-70.0), scratch-v3 52.1 % (45.8-58.3); paired d share +12.1 +- 4.4, dVP +0.43 +- 0.18, P(improve) 57.7 % [52.9, 62.5]. Nothing is lost on pok (the large gap is likely partly noise at n=240).
Absolute shares are lower than the older te-cards bench (net-gb about 69 %, trades on) because Support trades are off for every seat now; the net's older edge partly came from the Support trades the rule bots gave away.
JSON: `docs/mcts_data/te_redo_summary.json`.

## 5. Reading and recommendation
te-s3 vs scratch-v3: +2.2 share / +0.15 VP at 64/16 (P(improve) 52.4 %), a tie at 256/64 (+0.3, VP +0.03), cost about equal. Against net-gb: +3.9 / +4.8 share, positive VP at both budgets. By the standing rule (positive point estimate, cost the same)
**adopt te-s3 over scratch-v3** at 64/16; at 256/64 it is a tie. The effect is within noise (MDE about 5.5 points); the gain comes from more and more varied data under the knob, not from a card-set change (section 0).

## 6. Not done
net-gb arm of the retrain; a second training seed; te imitation data (the v7 imitation is the old shards); no per-cell analysis of which cells help the retrain; no Artifact (no UI work).
