# MCTS solo line (core-mcts-solo-1)

User idea (Felix, 2026-11-13): one actual bot against three DUMMIES that do nothing but activate systems and play strategy cards, with the dummies' behaviour learned from real
games, and a TIME objective: minimise the time until the actual seat's 10th VP. First stage (user, same day): ONE faction, ONE starting position (Sol at place 0), speaker as the seed
draws it. Later: the four factions x four places (24 seatings), then two actual seats on opposite homes against two dummies.
Nothing here changes a bot version or a product rule; every switch is off by default (`dummy(...)` seat spec, `--trace-play`, `--time-gamma`).

## What was built

| piece | where |
|---|---|
| fractional-round CLOCK, win stamp, per-round counters, VP-milestone clocks | `crates/ti4-engine-search/src/dummy.rs` (`Clock`), kept by `Position` (copied by `fork`; hooks `clock_pre`/`clock_post` in `position.rs::resume`) |
| dummy seat (draft, card timing, pass timing, filler tactical actions, extra tokens) | same file (`answer`, `Tables`, `DummyCfg`), called from `RuleBotAgent::decide` (so the search's forks answer dummy seats the same way) and `default_tree` (a dummy's questions are never tree nodes) |
| seat grammar `dummy(src=net|rule,tables=PATH,timing=table|flat|asap,tokmin=N,tok=+N,follow=0|1,dseed=N)` | `crates/ti4-mcts/src/seats.rs` (`DummySpec`) |
| trace of real games (`--trace-play`: draft picks, every own action-menu answer, round-start token pools, secondaries followed) and result fields `win`, `vp_end`, `vp_t`, `speaker`, `homes`, `dummy` counters | `mcts_tables`; trace -> tables: `tools/mcts/solo/make_tables.py` (committed tables `tools/mcts/solo/tables_{net,rule}.json`) |
| solo tables / report / factor breakdown | `tools/mcts/solo/make_solo.py`, `solo_report.py`, `solo_factors.py` |
| time target for the recorder (`--time-gamma G`) | `Recorder::finish_time` (`selfplay.rs`) |

## The clock

`t = (round - 1) + f`, f in [0, 1), computable for ANY position from counters the position keeps (so a net can be trained to predict it):

| phase | f | why |
|---|---|---|
| strategy | 0.00 - 0.08 = 0.08 x (draft picks made / 8) | small, fixed slice |
| action | 0.08 + 0.72 p; p = a / (a + N_r / 4) with a = the seat's own non-pass action-menu answers (tactical, strategic, component) this round, p = 1 once the seat has passed | the actual seat's own progress, monotone, no table needed; N_r = mean such answers per seat-round (468 rule-bot games: 5.1, 5.3, 5.7, 6.0, 6.1, 6.2 for rounds 1-6) |
| status | 0.86 (the scoring comes first: objectives, then token gain, ready, ...) | a win here is stamped 5.86, e.g. for round 6 |
| agenda | 0.96 | |

A win is stamped at the moment the 10th VP is gained (the position's `finished` flag after the answer): `win = {seat, round, phase, acts_round, acts_total, t}`. Second clock (cross-check): the
seat's cumulative own non-pass actions (`acts_total`, also `acts_total` per seat in every result line). `vp_t[seat]` holds the clock at which the seat first reached VP level 1, 2, ... (kept for every
game up to the seat's final VP, the dense uncensored labels of the milestone clocks).

## Dummy behaviour (what is passive, what is learned)

* Draft: from the table of real games, per round (1..6+, thin cells pooled) and the pick's place in the round's draft (0..7), the rate at which real seats took each card when it was available (smoothing +0.2/+2; back-off r|p -> p -> r -> all when the cell saw < 30 offers). Source parameter `src=net` (default: te-s3 and ck3 4-net games) or `rule`.
* Card play and pass: each (seed, seat, round) draws a PASS turn P from the table of the round (>= 3) and a PLAY turn per card from the card x round table, restricted to turns < P. The dummy takes filler tactical actions until a card is due, plays cards at their turns, passes at P. Extra tactical tokens (`tokmin`, default: topped up to 10 at every round start, `tok=+N` adds N more) make sure tokens never decide the timing: THE PASS TABLE decides how many tactical actions a dummy takes, so the table's action phase has the length of real games.
* Filler tactical action: a uniformly random legal activation (the old bench activated an empty system and moved nothing; here the engine's legal list decides), no movement ever (`Done`), nothing built, no combat unless the actual seat's units sit there (then the engine's own combat questions go to the dummy: the rule bot answers the forced ones).
* Everything optional is declined: scoring (dummies score nothing; VP of the dummies are reported), Imperial's point, votes (abstain), secondaries (`follow=0`), technologies, builds. Forced questions without a decline option (token splits, Politics' speaker, hand-limit discards, hit assignment) stay with the rule bot.
* Dummy draws are hashes of (game seed or `dseed`, seat, round, what, index), NOT positions in a sequence, so two different nets on the same seed face the same dummy picks / play turns / pass turns when the situation is the same.
* Search: inside forks the dummy answers as above (not as a max^n rival): the search seat knows the dummies are passive. Their components never enter the value that is maximised.

## Learned tables (traces of real games, one pass logs picks, card plays, passes)

Source: `mcts_tables --trace-play`; rule tables from 480 rule-bot games (seeds 7,000,000+), net tables from 160 four-net games (te-s3, 64/16, `lead=product`, seeds 7,100,000+; the planned ck3 batch was cut for time, so "net" = te-s3). Conditioning: draft by (round 1..6+, pick place 0..7) with back-off; card play turn by (card, round) with back-off; pass turn by round only. NOT conditioned on tokens at round start (a dummy's pool is a fiction), on faction or VP rank (cells too thin: 160 games x 4 seats = 640 seat-rounds per round); the trace carries tokens, VP and the passed-seat count, so `make_tables.py` can be extended. Full printouts: `python3 tools/mcts/solo/make_tables.py --report <results>`.

Mean own turn (1-based, passes included) at which a seat passes, by round 1..6+ (n = 640 per round for nets):

| source | r1 | r2 | r3 | r4 | r5 | r6+ |
|---|---|---|---|---|---|---|
| rule bots | 6.14 | 6.34 | 6.73 | 6.96 | 7.07 | 7.01 |
| net seats (te-s3) | 7.52 | 8.60 | 8.42 | 8.83 | 9.32 | 9.47 |
| dummies in the pilot (net tables) | 7.45 | 8.60 | 8.26 | 8.01 | 8.32 | 8.50 |

Mean tactical actions before the pass: real net seats 4.5, 5.6, 5.4, 5.8, 6.3, 6.5; dummies 4.5, 5.6, 5.3, 5.0, 5.3, 5.5 (the dummies match in rounds 1-3 and are 0.8-1.0 short in rounds 5-6: the table's turn cap of 12 and the pooled round-6 cell). Nets pass about 1.5-2 turns later than rule bots (they use more tactical tokens).

Mean own turn a card is played at (net seats): Warfare 2.1 in round 1 (rule bots 1.5, 1.05 in round 2), Technology 2.6 / 3.2 / 3.4 in rounds 1-3, Leadership 3.2-4.5, Construction 3.2-5.2, Imperial 5.2 / 6.0 / 5.0 / 4.6 (rule bots 2.2 / 1.7 from round 3 on: the rule bot plays Imperial first, nets late), Diplomacy 4.9-6.6, Politics 5.4-7.0, Trade 4.5-6.3. So the realistic timing differs from the old pooled rule most for Imperial, Warfare and Technology.

Net draft (share of the round's first picks, then second picks; nets):

| round | first picks | second picks |
|---|---|---|
| 1 | Leadership .25, Technology .25, Construction .17, Imperial .17, Warfare .13 | Diplomacy .33, Trade .29, Warfare .16, Construction .10, Imperial .11 |
| 2 | Leadership .25, Technology .25, Construction .21, Imperial .19 | Diplomacy .22, Trade .29, Warfare .26, Politics .09 |
| 3 | Leadership .23, Imperial .24, Construction .22, Technology .22 | Trade .27, Warfare .24, Politics .22, Diplomacy .14 |
| 4-5 | Leadership .22, Imperial .25, Construction .24, Technology .19 / .10, Politics .08 / .16 | Trade .29, Warfare .27 / .23, Politics .22 / .12 |
| 6+ | Imperial .25, Leadership .23, Politics .22, Construction .22 | Trade .26, Technology .26, Diplomacy .19, Warfare .19 |

Rule bots: Warfare/Construction/Leadership first in rounds 1-2 (.25 each), Imperial (.25) from round 2, Technology second in round 2, Diplomacy/Politics/Trade second picks; Diplomacy is almost never a first pick for rule bots (0.00-0.01) and Technology becomes a late first pick (.19-.20). The nets prefer Technology early and drop Warfare after round 2.

## Variance decomposition (Sol at place 0, te-s3 64/16 `lead=product`, 100 games per row, seeds 9,000,000+24i)

| experiment | what varies | SD of t_win | games for SE 0.1 |
|---|---|---|---|
| (a) dummy randomness only | 5 fixed game seeds x 20 dummy keys (`dseed`) | 0.81 | 66 |
| (b) engine randomness only | 100 game seeds, dummy key fixed (`dseed=77`) | 0.85 | 72 |
| (c) both (default keying) | 100 game seeds | 1.04 | 108 |

The two sources are of the same size (variances 0.66 and 0.72 against 1.08 together: they overlap, a changed dummy changes which engine draws are used). Within the single cell, the speaker offset (actual place minus the speaker) explains R^2 = 0.057 (offsets 0..3: 5.81, 6.29, 5.96, 6.46; SE 0.2, n 21-29): not significant. Faction and position are constant in this stage, so their R^2 (`solo_factors.py` prints them for the multi-cell runs) wait for the widening. Engine chance streams (`ti4_chance::Domain`, 22 independent ChaCha8 streams `SHA-256(seed || name)`): Dice, Objectives, Agendas, ActionCards, Secrets, Relics, Galaxy, Exploration, Map, Speaker, Fracture, Neuraloop, YssarilHero, Direct, DeckA, DeckB, RetryProbe, SeatingFactionAssignment, SeatingLobbyDraw, WideRoster, KeleresVariant, YinAscendant. Decks are shuffled once per seed, so two nets on the same seed see the same objective, agenda, action card and exploration orders; what differs is the number of draws taken from a stream.

Common random numbers: dummy draws are keyed by (seed, seat, round, kind, index), not by sequence. Two different nets on the same 100 seeds (te-s3 vs ck3): the dummies' draft picks are identical in 95 % of the picks whose available set is equal (1935 / 2036), their pass turns in 92 % of the (round, seat) cases (1634 / 1781). The paired difference of mean t_win (te-s3 minus ck3) is -0.019 with SD 1.06 (SE 0.106), against sqrt(2) x 1.04 = 1.47 unpaired: pairing cuts the SD by 28 % (correlation between the two nets' times 0.15), i.e. about 110 paired games for a difference SE of 0.1 (about 215 unpaired).

Switching randomness off (research option, not implemented, default realistic): the engine resolves action cards, exploration and relic effects although the search does not branch on them. A switch would need an engine flag (empty action-card deck, exploration with only empty/zero-effect cards); both change realism (action cards are tempo plays, exploration gives resources/influence/fragments/VP-relevant relics) and neither exists today. Not measured: the variance split above says half of the noise is the dummies and half the engine; the engine half is dice, decks and exploration, and a deck-fixed rule (same decks for every game of the bench: fix the Objectives/ActionCards/Exploration seeds) would remove the deck part without changing the rules. Decision for now: keep everything on, pair by seed, 100-110 paired games per comparison on this cell, stratification only matters when the cells widen (24 seatings x 4 places: equal seeds per cell by construction of the seed cycle).

## Pilot (te-s3, 64/16, lead=product, Support off, te cards, Sol place 0, seeds 9,000,000+24i, 100 games per row, 0 errors, 0 capped)

| dummy setup | mean t_win (SE) | quartiles | by t<=6.0 / 6.5 / 7.0 | win phase (status / action / agenda) | mean actions to win |
|---|---|---|---|---|---|
| net tables, table timing (main row) | 6.14 (0.10) | 5.36 / 5.86 / 6.86 | .54 / .62 / .87 | 63 / 34 / 3 | 35.4 |
| net tables, flat (pooled) timing, the old bench's idea | 6.23 (0.08) | 5.86 / 6.36 / 6.86 | .48 / .67 / .89 | 63 / 37 / 0 | 36.1 |
| net tables, asap (cards first, no delay) | 6.32 (0.09) | 5.78 / 6.36 / 6.86 | .47 / .56 / .82 | 65 / 32 / 3 | 30.6 |
| rule-bot tables | 5.88 (0.09) | 5.36 / 5.86 / 6.47 | .64 / .75 / .95 | 64 / 35 / 1 | 33.3 |

Realistic timing vs flat: +0.09 +- 0.13 (not significant at 100 games); vs asap -0.18 +- 0.14; rule-bot dummies are 0.27 +- 0.14 faster than net dummies (they take Imperial first and play shorter rounds; the mechanism was not isolated). The realistic table is therefore the default; the noise floor says a 0.1-round effect needs about 100 paired games.

VP of the actual seat at the end of rounds 1..8 (main row): 0.1, 1.4, 3.3, 5.4, 7.6, 9.1, 9.8, 10.0. Clock at which the seat first reaches VP level 1..10 (mean): 1.79, 2.37, 2.88, 3.42, 3.91, 4.38, 4.78, 5.17, 5.71, 6.11. The distribution of the win round: 4: 1, 5: 16, 6: 37, 7: 33, 8: 10, 9: 3. Win slot mass (validates the slot design below): status phase 63 %, action phase 34 % (of these, 31 of 34 are the seat's FIRST action of the round, i.e. Imperial's primary or a Mecatol-style point on the first action; 27 of 100 with exactly one action done), agenda phase 3 %. So almost no mass sits late in the action phase: the action phase needs only the first slot ("my next action"), then "later actions this round" with little mass, then the status slot. Dummy sanity (main row, 100 games): dummies score 0.04 VP on average (maximum 2, a Support-free incidental point), do 9,573 filler activations (about 5 per dummy and round) and pass 1,645 times; 189 passes and 41 card plays happened without a tactical option (tokens or legal systems out), 0 errors.
Also: dummies' card sets vs real seats (share of seat-rounds holding the card): Leadership .28 / .25, Diplomacy .28 / .25, Politics .23 / .25, Construction .27 / .25, Trade .24 / .25, Warfare .25 / .25, Technology .19 / .25, Imperial .26 / .25 (dummies / real net seats; the actual seat takes Technology in 44 % of seat-rounds, hence the dummies' lower Technology share).

## Fractional clock vs integer rounds

With integer rounds the 100 games above fall into 6 classes (4..9); the clock separates the 63 status-phase wins (x.86) from the 34 action-phase wins (x.0-x.5) inside the same round, which changes the mean by 0.3-0.4 rounds against the integer win round (mean win round 6.44 vs mean clock 6.14 in the main row, because action-phase wins land at the start of a round).

## Time objective: what was implemented, what is design only

Implemented now (no network change): the recorder's `--time-gamma G` (`Recorder::finish_time`): the value target of every recorded decision of the solo seat is the DISCOUNTED VICTORY `G^(t_win - t_now)` for the seat (clock in rounds; censored games: `G^(cap + 2 - t_now)`), the other three seats share the rest (the 4-seat softmax head is kept; the search seat's component is what the search maximises, dummies are no tree nodes). Maximising `E[G^T]` is a risk-seeking proxy of minimising `E[T]` (G = exp(-1/tau); tau 1.5 rounds, G 0.67 is the default; for small spread the two orders agree), it needs no Rust forward-pass change and is trained by the unchanged trainer. The target of a decision is the outcome only (no TD bootstrap, which would mix in win-probability values).

Design only (approved by the user, NOT implemented, needs a new head in `ti4-mcts-net`, the .t4w exporter and the trainer): phase-aligned event slots and a censoring-aware discrete-time hazard head.
* SLOTS relative to the position: A1 "my next action", A2 "my following actions this round", S0 the current round's status phase (scoring), then per later round one action slot and one status slot, up to the 12-round cap (strategy and agenda phases carry no slot: the pilot's win mass is 63 % status, 34 % action (mostly the first action), 3 % agenda: the agenda slot could be merged into the status slot). From a position inside the status phase A1 and A2 are empty. A slot has the same meaning from every position; only the first slots are truncated.
* Head: hazard `h_s = P(win in slot s | no win before s)`; loss of an observed win in slot s: `-log h_s - sum_{j<s} log(1-h_j)`; a seat censored at the end of slot s_c (another seat won, or the cap): `-sum_{j<=s_c} log(1-h_j)`; never drop censored seats and never treat the cutoff as the win time. Survival curve, P(win by the next status phase), P(win within 2 rounds) derive from the hazards. A small second head predicts the position inside action slots (expected share of the action phase elapsed at the win; status slots have the fixed breakpoint .86, agenda .96), else the training average per slot. Expected remaining time `E[T] = sum_s P(win in s) x (expected clock offset of the slot's win)`.
* Auxiliary VP-milestone clocks: for each seat, the clock at which it reaches VP level k (k = 1..10), observed in EVERY game up to the seat's final VP (only levels above the final VP are censored): dense, uncensored labels (the result lines carry `vp_t` already). The 10-VP clock is the victory time.
* Censoring by setup: solo: only the 12-round cap (0 of 500 pilot games capped; the head is fully observed). Two actual seats: the seat that loses the race is censored at the winner's win clock; the objective is the MINIMUM victory time over the actual seats, always observed; derive it from the per-seat survival curves assuming independence (check the assumption on the 2-seat data: the opposite seats interact only at the centre). Bias check (to run on the pilot data when the head exists): predicted survival by slot vs the empirical one, against the naive "drop censored games" (keeps only the fast ones) and "use the cutoff as the win time" (makes every loser look as fast as the winner).

## Phase 3 (2 actual seats, design)

Opposite homes on 4pLearnToPlayPoK: the preview's four slots are (q, r) = (1, 2) [Jord, the Sol slot, place 0], (3, -2) [place 1], (-1, -2) [place 2], (-3, 2) [place 3]; by hex distance place 0 is opposite place 2 (distance 6) and place 1 opposite place 3 (distance 6), all four are at distance 3 from Mecatol Rex, the nearest other home of each slot is at distance 4. (Assumes place p = preview seat p+1; checked against the home tile ids per place of the result lines, which follow the faction.) `make_solo.py` already builds the table (`ACTUAL2_SPEC`: second actual seat at place + 2, dummies at the other two); `mcts_tables` needs nothing new (win stamp of whoever wins; per-seat `vp_t`). Open questions: what two searching seats do to each other (they are not threatened by the dummies; interaction at the centre and Mecatol, whether the search should model the other actual seat as a max^n rival (the default: it is a tree seat) or as passive), the objective (the minimum time over both seats; both seats optimise "time until either reaches 10": a cooperative race, or each seat its own time).

## Caveats

* The dummy runs in the forks as a fixed policy (it is not a rival): predictions of the dummy's reactions (e.g. it never defends) are exact where the real dummy is deterministic by its hash keys, and the key includes the game seed, so the search forks see the same draws as the real game for the same (round, seat, kind).
* Net tables come from te-s3 (not ck3); the tables are fixed, so a stronger actual seat does not change the dummies.
* `--no-support-trade` and `--rule-leadership-multi` are on in every row; the dummies decline all trades.

## Phase 2: generation, time-value net, one distillation round (Sol place 0 cell)

Batch 1: 509 solo games, te-s3 64/16 (`gumbel=1 full=0.25 lead=product`, seeds 20,000,016+24i), `--record --time-gamma 0.67` (feature version 3), 0 errors: mean t_win 6.07 (SE 0.04), quartiles 5.36 / 5.86 / 6.86, 0 capped; 17,629 training records in 484 games (25 games held out). Data: `/root/deploytmp/solo/gen1` (results copy `docs/mcts_data/solo/gen1.jsonl`), 7 s per game, 6 workers.

Training (`/root/deploytmp/solo/train.sh`, the unchanged `selfplay_train` warm-started from te-s3, solo data only, 4 passes, lr 3e-4, 30 s on 4 threads; new env knobs `TI4_W_VALUE`, `TI4_W_VP` in the trainer, default unchanged):

| net | what | held value CE vs the time target | paired bench (200 seeds, 9,000,000+24i, the same dummies) |
|---|---|---|---|
| te-s3 (old) | win-probability value | 2.18 | t_win 6.048 (quartiles 5.36 / 5.86 / 6.86), by 6.0 / 6.5 / 7.0 = .61 / .70 / .91, 35.7 actions |
| t1: policy + time-discounted value | `--time-gamma 0.67` targets | 1.23 | 6.737: **+0.689 (SE 0.086) slower**, P(faster) = 0.000; by 6.0/6.5/7.0 = .30/.42/.69; VP at round ends 0.1 0.7 2.1 3.9 6.0 8.0 (old 0.1 1.5 3.4 5.5 7.7 9.3) |
| t1p: policy only (value and VP weights 0) | same data | n/a | 6.038: -0.010 (SE 0.072), P(faster) = 0.55; by 6.0/6.5/7.0 = .63/.72/.88; 32.5 actions |

Finding: with 509 games a value head retrained on the time target is clearly WORSE as a search leaf than the old win head (the value was trained on 100k+ games; the earlier notes already said the value head needs 20-50k games), while the policy-only distillation changes nothing measurable (the policy cannot be improved by 17.6k records of the old net's own search). So at this data size time-to-victory did NOT improve; the second distillation round (500-1,000 games with the new net) was not run, because both new nets are at best equal to the old one and the better one (t1p) differs from te-s3 only by 25 s of training. Not adopted. What would be needed: (1) the time information as an ADDED head or a blend (win value kept; `winw`-style mixing) instead of replacing the value, so the leaf quality of the old head is kept; (2) several thousand solo games for the time head (7 s per game: 5,000 games = 1.6 h on 6 workers); (3) the slot/hazard head of the design above, whose loss is censoring-aware. The old win-probability value is not useless in solo: te-s3 wins in 6.05 rounds on the cell.

Per speaker (old net, 200 games): speaker 5.83 (n 46), one place after 6.04 (58), two after 6.19 (55), three after 6.11 (41); SE about 0.13: the speaker plays first in the draft and is about 0.2-0.35 rounds faster, borderline.

## What the first cell says

* One Sol game against three realistic dummies ends at t = 6.05 +- 0.07 (200 paired games; SD 1.0): status-phase win 63-66 %, action phase 30-34 % (mostly the first action of a round), 3-4 % agenda. 100 % of 509+ games finish by round 9 (no cap).
* The noise floor is high: SD 1.0 per game, about 108 games per SE 0.1, 110 paired games for a paired difference with SE 0.1 (pairing cuts 28 %). Dummy and engine randomness each carry about half of the variance.
* Dummy realism: pass turns match real net seats in rounds 1-3 (within 0.15), 0.5-1.0 turns short in rounds 4-6; the timing table vs the flat old rule changes the mean by only 0.09 +- 0.13, the source of the tables (net vs rule games) by 0.27 +- 0.14.
* Next: widen to the 24 seatings x 4 places only after the user decides; `make_solo.py` without `SOLO_STEP` / `SOLO_PLACE` does it (24 seatings x 4 places, 96 games per full cycle, `solo_factors.py` for the factor tables and R^2).

## Reproduce

```
cargo build --release -p ti4-mcts --bin mcts_tables
python3 tools/mcts/solo/make_tables.py tools/mcts/solo/tables_net.json <results with trace>     # tables from --trace-play games
SOLO_STEP=24 SOLO_PLACE=0 python3 tools/mcts/solo/make_solo.py T.jsonl NAME 100 "mcts:net=W.t4w,sims=64/16,m=8,gumbel=0,lead=product" "dummy(src=net)" 9000000
TI4_MCTS_CARD_SET=te mcts_tables --tables T.jsonl --out R.jsonl --workers 4 --bot-version 7 --no-support-trade --rule-leadership-multi [--trace-play] [--record DIR --time-gamma 0.67]
python3 tools/mcts/solo/solo_report.py R.jsonl; python3 tools/mcts/solo/solo_paired.py OLD.jsonl NEW.jsonl; /root/mcts-venv/bin/python tools/mcts/solo/solo_factors.py R.jsonl
```
