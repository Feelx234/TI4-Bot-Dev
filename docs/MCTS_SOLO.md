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

## Phase 3: two actual seats on opposite homes against two dummies

Setup: 4pLearnToPlayPoK, te cards, the dummies as in the solo line (`dummy(src=net)`), two searching seats (any seat spec, here P1 + `time=neg,tw=0.5`). The opposite pairs of the map: the preview's four home slots are (q, r) = (1, 2) [place 0, the Jord/Sol slot], (3, -2) [place 1], (-1, -2) [place 2], (-3, 2) [place 3]; places 0 and 2 are at hex distance 6, places 1 and 3 at distance 6, all four at distance 3 from Mecatol Rex, adjacent homes at distance 4. So there are two pairings, (0, 2) and (1, 3) (the pair is symmetric: swapping the two searching seats of one pairing is the same table), and the dummies sit on the other two places (1, 3 or 0, 2). The faction at each place follows the seed (24 seatings), so one pairing over the 24-seed cycle puts every faction pair (except a faction against itself) on opposite homes. `make_solo.py ... ACTUAL2_SPEC` builds such a table (second actual seat at place + 2); `solo2_report.py` reads the result.

What the two seats are optimising (decision, no change to the search): each seat maximises ITS OWN time to victory (the existing leaf, a selfish race: the clock of a seat is its own clock; the game ends at the first win; the other seat's component is not ignored in the win head, because the win head of the 4-seat softmax already knows the other seat can win). The alternative objectives, a cooperative "time until EITHER wins" for both seats, is the minimum of the two victory times; it is always observed (the game ends then) and would be used as the bench metric, not as a training target: the metric of a pairing is the clock of the game's end (`win.t`), reported together with who won and the loser's VP.

Censoring in this setup: the loser's victory time is censored at the clock of the winner's win (it only survived up to there). The recorder already handles it (`TlGame.win = None` for the losing seat: the hazard loss uses the survival up to the end slot); the heads are never trained on the loser's cutoff as a victory time. Per-seat survival curves give the minimum: `P(game over by slot s) = 1 - S_A(s) S_B(s)` if the two seats' times are independent (the opposite homes interact only at the centre, Mecatol and the contested objectives). The independence check (`solo2_report.py`): the seats' solo runs on the same seeds give the marginals F_A, F_B; the two-seat game's empirical P(game over by t) is compared with `1 - (1 - F_A)(1 - F_B)` and with the paired minimum of the two solo times on the same seed. A dependence (the seats slowing each other down: shared objectives, the centre) shows as a two-seat game that ends later than the independent prediction; a negative dependence (a seat taking the VP the other needs) the same way; racing for the same public objective can also make one seat faster.

Open questions for the two-seat line: whether the seats fight over Mecatol/the centre (the dummies never do; the two searching seats are tree seats modelling each other as max^n rivals); whether a faction pair matters (Sol against Letnev on opposite homes is not Sol against Xxcha); and whether a seat should model the other as a rival or as passive (the default here is the rival, as in the 4-seat games the nets were trained on).

### Two-actual-seat pilot (200 games, 0 errors)

Net P1 + `time=neg,tw=0.5` (64/16, `gumbel=0`, `lead=product`) on BOTH actual seats, places (0, 2) for the first 24 seeds of each 48-seed block and (1, 3) for the others (seeds 9,700,000+i, the faction pair follows the seed), the other two places `dummy(src=net)`; the same seeds as solo runs of the same net at each of the two places (400 solo games) for the independence check (`solo2_report.py`). Results: the time of the first win has mean **6.83** (SE 0.08), quartiles 5.86 / 6.86 / 7.86, share by 6.0 / 6.5 / 7.0 = .32 / .38 / .67 (45 of 200 wins in the action phase); the first actual seat (lower place) wins 46 %; the loser ends with 5.58 VP on average. The solo runs of the same net on the same seeds win at 5.53 (place p) and 5.58 (place p+2).

Independence: NOT given. If the two seats' victory times were independent, P(game over by t) = 1 - (1 - F_A)(1 - F_B) with the solo marginals: .61 / .77 / .95 / .98 by t = 5.0 / 5.5 / 6.0 / 6.5, and the paired minimum of the two solo times on the same seed averages 5.09; the two-seat games reach only .07 / .13 / .32 / .38 and end at 6.83. The two seats slow each other by about 1.7 rounds (the first actual seat's VP at the end of rounds 1-5: 0.2, 1.2, 2.4, 3.7, 4.9, against 0.2, 2.1, 4.2, 6.3, 8.5 alone): a strong negative dependence (the strategy cards both want, the shared board, the fights between two searching seats that treat each other as max^n rivals; the cause was not separated). So the minimum-time head cannot be derived from two independent per-seat survival curves; the per-seat heads of the solo line (trained with only dummies around) would also be miscalibrated in this setup, and the two-seat setup needs its own data (the recorder already writes the loser as a censored seat) before a time objective makes sense there. The first two-seat numbers to beat: first win at 6.83 with P1 + time leaf on both seats.

### Two-seat line: state (halted by the user for the time-head family work)

Diagnosis of the slowdown (60 pilot games with `--trace-play`, the first actual seat in the two-seat game against the same seat alone, same seeds): VP at the end of rounds 1-6 0.13 / 1.33 / 2.52 / 3.87 / 5.04 / 6.52 against 0.13 / 2.00 / 4.28 / 6.23 / 7.74 / 8.45; planets controlled 4.5 / 6.9 / 8.1 / 9.4 / 10.3 / 10.7 against 5.6 / 8.3 / 10.2 / 12.2 / 13.5 / 15.4 (already 1.15 planets fewer after round 1, before any contact: the opposite homes are 6 hexes apart); own actions per round 6.0 / 8.3 / 8.2 / 9.4 / 8.5 / 9.1 against 5.3 / 5.9 / 5.0 / 5.0 / 4.9 / 6.6 (more actions, fewer points); tactical tokens at the round start 3.2 / 1.5 / 2.2 / 2.2 / 2.4 against 3.3 / 2.1 / 2.8 / 3.3 / 3.4; combat questions answered per round 0.0 / 0.5 / 1.2 / 1.5 / 2.5 / 5.4 against 0.0 / 0.2 / 0.2 / 1.2 / 1.5 / 0.7 (the two searching seats do fight each other from round 3 on, hard in round 6); strategy cards per game (all rounds) Leadership 1.98 vs 0.63, Diplomacy 1.70 vs 0.70, Construction 1.87 vs 1.07, Technology 1.57 vs 1.13, Imperial 1.55 vs 2.27, Politics 1.27 vs 1.58: the other actual seat takes the cards the first one would take alone (Imperial first of all) and the first seat's draft shifts to the leftovers. So: card competition from round 1 (fewer planets already after round 1), then fights over the centre; the seat acts more and scores less. Not separated: the share of each cause.

Data and code so far (halted): 744 two-seat games with net F + `time=neg,tw=0.5` on both seats (places (0,2) / (1,3), seeds 70,000,000+i, `/root/deploytmp/solo/gen2s`, the labels now carry the game-end slot and offset: tl columns 18, 19), the first-win head (`u1`/`u2`, Rust `Out.time2`, PyTorch `Config.time2`, parity 1.3e-5, `time_train --two`, `tw2=` leaf term) written and tested on 609 games (first-win head held NLL 1.766, mean remaining 2.95 vs 3.16 true, MAE 0.71); no bench of the two-seat heads yet.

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

## Phase 2b: the slot-hazard time head, added on top of te-s3 (user decision: do not replace the value head)

Built (commit 82cd99bc8): `Config.time` / tensors `t1` (3d -> 64), `t2` (64 -> 44) on `[readout h, actor seat token]` in `tools/mcts/ti4mcts/model.py` (weights format unchanged; the Rust loader finds the head by the tensor name `t1.weight`), `Out.time` in `crates/ti4-mcts-net` (parity with PyTorch on 41 real records: max abs difference 3.3e-6, limit 1e-4; `export.write_fixtures` writes `out_time.npy`, `tests/parity.rs` checks it), labels `tl.npy` (18 columns per recorded decision: win slot, event flag, clock offset of the win, phase, VP, clock, round, own actions, the ten milestone remainders) written by `mcts_tables --record DIR --time-labels`, training `python -m ti4mcts.time_train` (frozen trunk, heads only; per-game weight min(1, 10 / records of the game); `--games N` learning curve; `--cut T --naive aware|drop|cutoff` censoring test), search use `mcts:net=...,time=gamma|neg,tw=W,tgamma=0.67,tscale=8` (`NetEvaluator`: the actor's component of the leaf becomes `(1 - W) win + W time_value`, the others keep their ratios; the dummies never enter).

Head outputs (44 numbers): 17 hazard logits `h_s = P(win in slot s | no win before)` over A1 (my next action), A2 (my following actions this round), the current status phase (agenda merged), then action and status of each of the next 7 rounds, "beyond" = the remaining survival; 17 expected clock offsets of a win in each slot (the within-slot position head); 10 VP-milestone remaining times (observed in every game up to the seat's final VP, Huber loss). Loss of an observed win at slot s: `-log h_s - sum_{j<s} log(1 - h_j)`; a censored seat survives up to its censoring slot: `-sum_{j<=c} log(1 - h_j)`; slots A1/A2 are empty from the status phase on. `E[T] = sum_s P(win in s) offset_s`, `E[gamma^T] = sum_s P(win in s) gamma^offset_s` (exact, `eval::time_summary`, hand-checked in `tests/solo.rs`).

Calibration (1,595 te-s3 64/16 solo games, seeds 20,000,016+24i, 59,120 recorded decisions, every 10th game (160) held out; epoch chosen on the held NLL, so the held numbers are slightly optimistic):

| slot | A1 | A2 | status now | Act+1 | Stat+1 | Act+2 | Stat+2 | Act+3 | Stat+3 | Act+4 | Stat+4 |
|---|---|---|---|---|---|---|---|---|---|---|---|
| predicted P(win by end of slot) | .009 | .012 | .105 | .177 | .301 | .364 | .477 | .533 | .644 | .701 | .814 |
| empirical | .012 | .014 | .122 | .175 | .284 | .348 | .464 | .522 | .632 | .692 | .806 |

(full table to slot 16 in `docs/mcts_data/solo/time_head_full_report.json`; differences stay below 0.02 everywhere). Held NLL 1.574 (509 games: 1.610), predicted mean remaining time 2.95 vs true 2.98 rounds (MAE 0.55, correlation 0.92).

Censoring: the games are almost uncensored (cap only), so the loss was tested by administrative censoring (the labels rewritten as if every game stopped at clock 6.0: 47 % of the records censored), trained three ways and scored on the UNCENSORED held labels: censoring-aware hazard loss: mean abs calibration error over slots 2-8 0.021; dropping the censored records: 0.084; taking the cutoff as the victory time: 0.086. Both naive treatments overestimate P(win by slot) by 8-10 points (the survivors are the fast games / the losers look as fast as the winners); held NLL 1.68 vs 2.42 / 2.45.

Search bench (te-s3 with the time head, 64/16 `lead=product`, the same 200 paired seeds 9,000,000+24i, dummies as before; old net = 6.048):

| leaf | mean t_win | diff vs old (SE) | P(faster) | quartiles | by 6.0 / 6.5 / 7.0 | win slot: status+agenda / action first (own action 1) / action later |
|---|---|---|---|---|---|---|
| old win value | 6.048 | | | 5.36 / 5.86 / 6.86 | .61 / .70 / .91 | 141 / 51 / 8 of 200 |
| win + 0.25 x E[gamma^T] (gamma .67) | 5.747 | -0.301 (0.069) | 1.00 | 5.36 / 5.86 / 6.36 | .73 / .81 / .94 | 117 / 74 / 9 |
| win + 0.5 x E[gamma^T] | 5.676 | -0.372 (0.071) | 1.00 | 4.86 / 5.86 / 6.36 | .73 / .84 / .96 | 119 / 68 / 13 |
| time term only (weight 1.0) | 6.520 | +0.472 (0.104) | 0.00 | 5.55 / 6.36 / 7.36 | .45 / .55 / .72 | |
| **win + 0.5 x (1 - E[T] / 8)** | **5.507** | **-0.540 (0.067)** | 1.00 | 4.86 / 5.36 / 5.86 | .83 / .89 / .98 | |

The time head with weight 0 reproduces the old net's games exactly (40 of 40). The time term helps as an ADDITIONAL leaf (win value kept), mixed in about half, and hurts as the only leaf (the old value is a better position judge, the time head only tells how fast it ends): the lesson of phase 2 holds. The negative-expected-time variant is the fastest so far. Learning curve of the heads on the frozen trunk (held NLL): 509 games 1.610, 1,595 games 1.574.

### Scaling the data (Sol place 0 cell), the distillation round, and the 4 x 4 widening

Generation rate: te-s3 64/16 solo with recording, 6 workers beside the diversity loop: about 47-50 games/min (2,800-3,000 per hour); the shards are 107 KB per game (0.17 GB per 1,600 games). Bulk data are 64/16 games because the time labels describe the speed of the PLAYER that generated them. A transfer test showed the head carries over to a faster player: the head trained on the 3,000 old games (te-s3) was scored on 1,190 games of the later time-leaf player (mean t 5.56): predicted mean remaining time 2.67 vs true 2.60 rounds, per-slot P(win by slot) within 0.00-0.03 (slot 6: .529 / .535, slot 9: .763 / .790, slot 11: .899 / .925: it is conservative, the faster player wins a little earlier than the head expects).

Learning curve of the frozen-trunk heads (fixed held set = every 10th of the first 3,000 games, 300 games, 11,249 decisions; the first row is a different 160-game held set):

| training games | held NLL | MAE of the remaining time | bench (200 paired seeds, win + 0.5 x (1 - E[T]/8)) |
|---|---|---|---|
| 509 | 1.610 | 0.548 | not run |
| 1,500 | 1.591 | 0.541 | 5.507 (1,595 games; -0.540, SE 0.067) |
| 3,000 | 1.570 | 0.535 | 5.536 (-0.512, SE 0.070); gamma 0.5: 5.560 (-0.488); neg 0.75: 5.615 (-0.433, SE 0.077) |

The held NLL improves slowly with the data (a trunk frozen on win-probability training limits the heads) and the bench does not move (differences of 0.03 against a paired SE of 0.07). So stages B (10,000) and C (25,000 games, about 3 and 8.5 hours of generation) were NOT run: the curve is flat in the bench, and what is left to gain needs a tuned trunk, not more labels for the same trunk. Calibration of the 3,000-game head on its 300 held games: every slot within 0.004 of the empirical share (slot 4: .289 / .286, slot 8: .652 / .651, slot 12: .936 / .936).

One distillation round (the user's step 4): 1,176 games with the best search (A3000 heads, `time=neg,tw=0.5`, 64/16, `gumbel=1`; mean t 5.56, quartiles 4.86 / 5.36 / 5.86, 0 errors, 36 actions to win). Retrained: (1) heads on old + new games: 5.554 (-0.494, SE 0.067), no change; (2) the policy fine-tuned on the new games' search targets (value and VP weights 0, 4 passes, 87 s: `TI4_W_VALUE=0 TI4_W_VP=0`, net P1) and the heads retrained on its trunk (held NLL 1.529, mean remaining 2.85 vs 2.85): P1 WITHOUT the time term 5.875 (-0.173, SE 0.076, P(faster) 0.99; the search's distilled speed alone), P1 WITH `time=neg,tw=0.5` **5.473 (-0.574, SE 0.075, P(faster) 1.00)**, quartiles 4.86 / 5.36 / 5.86, by 6.0 / 6.5 / 7.0 = .88 / .92 / .98, 29.6 actions to win (old 35.7), win slot status 115 / action 79 / agenda 6. The best variant is P1 + negative expected time with weight 0.5; its advantage over the one-stage heads (5.51-5.55) is inside the noise, the advantage over te-s3 is 0.5-0.57 rounds in the cell.

Widening to the 24 seatings x 4 places (480 paired games, seeds 9,500,000+i, 30 per faction x place cell, the same net P1 + `time=neg,tw=0.5` whose heads were trained on the Sol place-0 cell only): te-s3 6.024 -> 5.643, **-0.381 (SE 0.052, P(faster) 1.00)**, by 6.0 / 6.5 / 7.0 .59 / .68 / .88 -> .76 / .81 / .94, quartiles 5.36 / 5.86 / 6.86 -> 4.86 / 5.49 / 5.86, actions to win 32.2 -> 29.6. Paired difference by faction: Sol -0.62 (0.10), Letnev -0.55 (0.09), Jol-Nar -0.27 (0.11), Xxcha -0.09 (0.11); by place 0 / 1 / 2 / 3: -0.29 / -0.53 / -0.40 / -0.31 (SE 0.10-0.11). The net generalises to the other seats but gains least where it was not trained (Xxcha, Jol-Nar): the heads would need cells of their own.

Cheap games as extra volume: 582 games of te-s3 at 16/4 (rate about 150 games/min, 3x the 64/16 rate; mean t 6.45, slower than the 64/16 player's 6.07, 24k records) train heads that calibrate on the STRONG player's 300 held games (the same held set as above): held NLL 1.604 (509 strong games: 1.610, 3,000 strong games: 1.570), mean remaining 2.92 vs 2.96, per-slot P(win by slot) within 0.007 (slot 2: .121 / .118, slot 6: .468 / .466, slot 10: .819 / .823, slot 12: .931 / .936). So 16/4 games are usable as cheap volume for the time heads; they were not needed since more strong games did not move the bench.

Adopted: net P1 (`/root/deploytmp/solo/tt/P1/weights.t4w`, te-s3 with the policy fine-tuned on the time-search games and the time head on top) played with `mcts:net=...,sims=64/16,m=8,gumbel=0,lead=product,time=neg,tw=0.5`: 5.473 against 6.048 on the Sol place-0 cell (-0.574, SE 0.075) and 5.643 against 6.024 on the 16 cells (-0.381, SE 0.052), both positive point estimates (user rule), P(faster) 1.00. Not done: the min-time head for the two-actual-seat setup (design only above), the independence check of the per-seat survival curves, stages B and C of the data plan, trunk fine-tuning with the time loss, per-faction head cells.

Variance breakdown (OLS on dummies, 480 games each; the home tile follows the faction, so "position" is the map slot = the place index):

| factor | te-s3 (R^2) | P1 + time (R^2) |
|---|---|---|
| faction | 0.007 (Jol-Nar 5.88, Letnev 6.08, Sol 6.07, Xxcha 6.07) | 0.042 (Sol 5.45, Letnev 5.53, Jol-Nar 5.61, Xxcha 5.98) |
| place (map slot) | 0.013 (0: 6.08, 1: 6.18, 2: 5.94, 3: 5.90) | 0.009 (5.79 / 5.65 / 5.54 / 5.59) |
| speaker offset (place minus speaker) | 0.008 (5.91 / 5.99 / 6.12 / 6.10) | 0.007 (5.59 / 5.77 / 5.69 / 5.57) |
| all three | 0.028, residual SD 0.99 | 0.060, residual SD 0.96 |

The time-to-victory of one game is almost all noise (R^2 3-6 %, SD 0.96-0.99, about 95 games for an SE of 0.1 unpaired); with the time term Xxcha is the slowest faction (5.98 against 5.45-5.61, R^2 0.042). The faction x place cells (30 games, SE 0.15-0.25) are too thin to read (Xxcha at place 2: 6.41, Sol at place 1: 6.57 for te-s3). Stratification: the seed cycle gives every (seating, place) the same number of games already; for a bench of two nets on the same seeds nothing more is needed, and 480 paired games resolve a difference of 0.15 (SE 0.05).

## Follow-up 1: trunk fine-tuning with the time loss (net J1)

`python -m ti4mcts.time_joint` (`tools/mcts/ti4mcts/time_joint.py`): the whole net is trained on the 4,275 solo games (te-s3 64/16 and the time-leaf distillation games, resharded with the labels, every 10th game held out) with policy CE on the search's improved policy + the censoring-aware time loss + an ANCHOR: KL(win head of the frozen te-s3 || win head) + MSE(VP head) with weight 2 (the solo outcome is always a win, so the win and VP heads cannot be trained on it; they are held to te-s3 by distillation); lr 1e-4, 3 epochs, 3 threads, about 6 minutes. Held numbers (15,952 decisions, 4,275-game pool): time NLL 1.542 -> 1.520, mean abs error of the remaining time 0.508 -> 0.503, policy CE vs the solo search 1.072 -> 1.046, win-head KL to te-s3 0.0114 (P1) -> 0.0006.

Guards: (a) on 12,103 held decisions of the 4-player te games, te-s3 / P1 / J1: value CE vs the outcome 0.9587 / 0.9714 / 0.9533 (the win head is intact, J1 is even slightly better than te-s3), policy CE vs the 4-player search 1.159 / 1.245 / 1.257 and top-1 0.513 / 0.476 / 0.474 (the solo fine-tune moves the policy away from the 4-player search targets, P1 as much as J1); (b) 4-player strength, the net seat (64/16, `lead=product`, no time term) against three rule bots (240 games, seeds 1,000,000+i, place rotating): win share te-s3 0.562 (SE 0.032), J1 0.546 (SE 0.032), mean VP 8.56 / 8.23: no measurable drop (difference -0.016, SE about 0.045).

Bench (200 paired Sol place-0 seeds, `time=neg,tw=0.5`): J1 **5.472** against P1 5.473 (-0.001, SE 0.068, P(faster) 0.51) and te-s3 6.048 (-0.576, SE 0.072): unfreezing the trunk does not help (the frozen-trunk heads already hold what the trunk offers); J1 is not adopted over P1 (no gain, a slightly lower 4-player win share).

## Follow-up 2: the other factions and places, a shared head with faction context (net F)

Generation: 2,404 solo games with the time-leaf player (net P1, `time=neg,tw=0.5`, 64/16, `gumbel=1`, recorded with labels), seeds 60,000,000+i, the 24-seating cycle over the places: 150 games in each of the 16 faction x place cells (mean t of the cells 5.28-6.99; the slowest is Xxcha at place 2, 6.99; Sol 5.30-5.66, Letnev 5.35-5.72, Jol-Nar 5.28-5.65), at 47 games/min. Training: ONE shared head with faction context (the head reads `[readout, actor seat token]`, and the seat token carries the faction embedding), frozen trunk P1, on the Sol-cell games (gen2, gend) plus these 2,404 games (240k decisions, every 10th game held out, 23.6k held decisions). Held by faction (calibration error = mean abs gap of P(win by slot) over slots 2-10): faction 28 (Sol, 17.5k decisions) 0.006, faction 10 0.010, faction 15 0.022, faction 31 (Xxcha) 0.028 with the remaining time under-predicted by 0.17 (3.09 vs 3.26); NLL 1.528 / 1.674 / 1.638 / 1.808; overall NLL 1.576, MAE 0.530. Per-faction heads were not trained: the shared head already calibrates within 0.03 everywhere.

Bench, 480 paired games on the 16 cells (seeds 9,500,000+i, 30 per cell), time-leaf `neg 0.5`: net F **5.550** against P1 (Sol-trained heads) 5.643 (-0.093, SE 0.049, P(faster) 0.97) and te-s3 6.024 (-0.474, SE 0.050, P(faster) 1.00); by 6.0 / 6.5 / 7.0 .78 / .86 / .95 (te-s3 .59 / .68 / .88), 28.2 actions to win (te-s3 32.2). Paired difference to te-s3 by faction: Sol -0.67, Letnev -0.62, Xxcha -0.31, Jol-Nar -0.29 (SE 0.10-0.11; P1 had Xxcha -0.09, Jol-Nar -0.27); by place 0 / 1 / 2 / 3: -0.37 / -0.66 / -0.43 / -0.43. Mean t by faction: Sol 5.40, Letnev 5.45, Jol-Nar 5.59, Xxcha 5.75. Variance: faction R^2 0.023, place 0.011, speaker offset 0.025, all three 0.060, residual SD 0.87 (76 games for an SE of 0.1).

## The time-head family: milestone hazards, relabelling, 4-player heads

**Milestone hazard head** (user decision: keep the 10 VP-milestone heads, reshape them like the main hazard head). New head `m1` (3d -> 64), `m2` (64 -> 153) on `[readout, actor seat token]` (`Config.mile`, Rust `Out.mile`, `MILE_OUT`; the old regression outputs of `t2` stay, old nets load): for each VP level k = 1..9 a hazard `h_{k,s} = P(level k reached in slot s | not before)` on the SAME 17-slot grid as the main head (A1, A2, status now, action/status of the next 7 rounds), the within-slot offsets shared with the main head (`E[T_k] = sum_s P_{k,s} offset_s`), level 10 = the main win hazard (tied by construction, no extra outputs). Censoring: a seat that ended below level k is censored from its record to the game's end (it survives up to the slot before the game's last slot); levels at or below the current VP are masked. Consistency: a no-crossing penalty `sum_s relu(F_{k+1}(s) - F_k(s))` (F = P(reached by the end of slot s); level 10 from the main head, weight 2). Parity Rust vs PyTorch on 41 real records with the head: max abs difference 7.6e-6 (limit 1e-4). Trained on the solo data (true labels, 1,500 games, frozen te-s3 trunk): held mean milestone NLL 1.130, no-crossing penalty 0.0004; per-slot hazard calibration (predicted vs empirical, censoring-aware): level 3 slots 2 / 4 / 6 .309 / .455 / .670 vs .284 / .444 / .696, level 9 slots 2 / 4 / 6 / 8 / 10 .130 / .162 / .229 / .321 / .513 vs .134 / .162 / .240 / .336 / .502; main head .110 / .133 / .200 / .258 / .381 vs .109 / .138 / .183 / .263 / .379 (`docs/mcts_data/solo/M_solo_report.json`).

**Relabelling tool** (`tools/mcts/ti4mcts/relabel.py`, no replay): the 4-player shards of te redo, gen-a, gen-b and diversity all carry feature version 3 with glob columns `round`, `phase_Strategy/Action/Status/Agenda`, `seats_passed`, `actor_is_active` and the seat block's `vp` (VP / 10, actor-relative, `rel0..3` in the meta map it to absolute seats); the diversity games (gen to gen-q4, about 12,900 games, 395k records in gen-q3 alone) join to their result lines by seed (final VP, `finished`, `round`). From a game's records the labels are derived: the winner is the seat with 10 VP, every other recorded seat is censored at the winner's win moment; each seat's VP track gives its milestone moments; points gained after a seat's last record come from the result line's final points. Two approximations: (a) the seat's own action count is unknown, so same-round action-phase events fall in slot A1 (A2 is never labelled); (b) only 25 % of the decisions are recorded (full searches), so the last record can be far from the end: the winning moment's round comes from the result line and its PHASE is SAMPLED from the empirical conditional share of status-phase wins given (rounds between the last record and the end, the last record's phase), `relabel_table.json`, estimated on the 3,099 solo games where the truth is known (same round after an action-phase record: 72 % status, 28 % action; one round later: 96 % action phase); milestone moments are sampled uniformly over the action/status cells between the seat's two surrounding records. Validation on 400 solo games (true labels known): the relabelled win-slot distribution matches the true one (slot 2 / 4 / 6 / 8 / 10 / 12: 1,379 / 1,720 / 1,907 / 1,814 / 1,729 / 1,200 relabelled against 1,551 / 1,698 / 1,824 / 1,761 / 1,708 / 1,201 true), mean offset 3.09 against 3.01 (record-level agreement is low, 41-45 %: the labels are right in distribution, not per record, which is what the hazard loss needs).

**4-player heads on the frozen te-s3 trunk** (`python -m ti4mcts.time_train4 --source relab`): 394,776 records of 3,474 diversity games (gen-q3, rule/net/greedy seats of every kind, Support off), every 10th game held out (39k records), per-seat per-game weights min(1, 10 / records), main hazards + offsets + 9 milestone hazards + no-crossing: held main NLL 0.852 (most records are of seats that lose, hence censored), milestone NLL 1.39, no-crossing 0.0003; main hazard per slot (predicted vs empirical, at-risk records 7k-36k) slots 2 / 4 / 6 / 8 / 10 / 12: .033 / .054 / .066 / .093 / .124 / .205 vs .032 / .054 / .064 / .085 / .113 / .184; level 3: .108 / .149 / .237 / .267 / .366 vs .108 / .145 / .209 / .288 / .355; level 6: .050 / .066 / .090 / .123 / .163 vs .048 / .055 / .076 / .107 / .152; level 9: .024 / .041 / .057 / .067 / .106 vs .026 / .034 / .040 / .054 / .076 (level 9 over-predicted by 0.01-0.03 in the late slots: the relabelled levels near the end are the least certain). Files: `docs/mcts_data/solo/M4b_report.json`.

**4-player time leaf** (net seat 64/16 `lead=product` against three rule bots, Support off, 240 paired seeds 1,000,000+i with the place rotating, te cards; the heads M4 on the te-s3 trunk, the leaf `win + tw x (1 - E[T]/8)`): te-s3 win share 0.562 (SE 0.032, own win clock 6.57, game end 6.76); **tw 0.25: 0.650 (SE 0.031), paired +0.087 (SE 0.044)**, own win clock 6.73 (156 wins against 135), game end 6.81; tw 0.5: 0.446 (SE 0.032), paired -0.117 (SE 0.044). So a small time term raises the win share in the 4-player game and a large one costs it (speed against rule bots is not free: the seat rushes and gets beaten); the game's end clock barely moves (the rule bots set the pace). Second seed set (240 seeds 2,000,000+i, te-s3 win share 0.554, SE 0.032, own win clock 6.71, game end 6.85): tw 0.25: **0.608** (paired +0.054, SE 0.044, own win clock 6.63, game end 6.77); tw 0.15: 0.562 (paired +0.008, SE 0.045, game end 6.62, own win clock 6.52). Over the 480 seeds tw 0.25 gives a win share of 0.629 against 0.558 for te-s3 (+0.071, SE about 0.031, P(better) about 0.99); tw 0.15 does nothing measurable and tw 0.5 hurts (-0.117): a narrow useful band around 0.25 (positive point estimate, adopted as the 4-player time-leaf default for further tests, not shipped; BOT_VERSION unchanged). Not yet tested: a 4-player time head trained on more games or with the trunk tuned, and the time leaf against net opponents.

### Sharpness of the 4-player time-leaf optimum, waste, other opponents, heads on all diversity games

Win share of the net seat (te-s3 trunk, M4 heads, 64/16 `lead=product`, 3 rule bots, Support off, te cards), paired by seed against te-s3 without the time term; P(improve) is the normal-theory probability that the true paired difference is positive (`tools/mcts/solo/solo4_cmp.py`):

| arm | seeds | base | new | paired diff (SE) | P(improve) |
|---|---|---|---|---|---|
| tw 0.15 | 240 (block 2M) | 0.554 | 0.562 | +0.008 (0.045) | 0.57 |
| tw 0.20 | 480 (blocks 1M + 2M) | 0.558 | 0.592 | +0.033 (0.030) | 0.87 |
| tw 0.25 | 480 (blocks 1M + 2M, the blocks it was chosen on) | 0.558 | 0.629 | +0.071 (0.031) | 0.99 |
| tw 0.25 | 480 NEW block (seeds 3,000,000+) | 0.633 | 0.598 | -0.035 (0.031) | 0.12 |
| tw 0.30 | 480 (blocks 1M + 2M) | 0.558 | 0.548 | -0.010 (0.033) | 0.38 |
| tw 0.50 | 240 (block 1M) | 0.562 | 0.446 | -0.117 (0.044) | 0.00 |
| tw 0.25 + waste=both,wpen=0.02 | 480 (1M + 2M) | 0.558 | 0.583 | +0.025 (0.032) | 0.78 |
| tw 0.25 + waste vs tw 0.25 alone | 480 | 0.629 | 0.583 | -0.046 (0.029) | 0.06 |
| tw 0.25, opponents net-d1 + scratch-v3 + rule | 240 (block 4M) | 0.338 | 0.275 | -0.062 (0.041) | 0.07 |

Reading: the +0.071 of tw 0.25 was found on the blocks the weight was picked on and did NOT replicate on a fresh block (-0.035); over both 480-seed blocks the mean effect of tw 0.25 is +0.018 (SE about 0.022). Only tw 0.5 is clearly harmful. So the 4-player time leaf is, at best, a small effect with an unreliable sign; no weight is established. The waste penalty (merged branch `scratch-solo-waste` = core-mcts-solo-1 + core-mcts-waste-1) does not add to it, and against stronger opponents (two nets and a rule bot) the time leaf is not better either. The "game end clock" in all rows stays within 6.6-7.0: the 4-player pace is set by the opponents.

Heads on ALL diversity games (11,553 relabelled games of gen to gen-q4, 1,317,061 records, 137k held; te redo / gen-a / gen-b are resharded multi-game shards that the relabeller does not take, gen-q5 with 462 games was not included), frozen te-s3 trunk (M4all): held main NLL 0.816, milestone NLL 1.393, no-crossing 0.0004; main hazard per slot 2 / 4 / 6 / 8 / 10 / 12 .032 / .051 / .069 / .090 / .108 / .176 predicted against .031 / .050 / .065 / .085 / .116 / .178 empirical; level 3 .106 / .134 / .205 / .259 / .283 vs .108 / .147 / .207 / .284 / .316; level 6 .050 / .066 / .086 / .105 / .159 vs .053 / .063 / .084 / .117 / .157; level 9 .024 / .037 / .050 / .070 / .090 vs .025 / .035 / .044 / .058 / .081 (`docs/mcts_data/solo/M4all_report.json`). With the ck5 trunk (C5, same data, 1,325,239 records, 137,660 held): main NLL 0.807, milestone NLL 1.3825, no-crossing 0.0002; main hazard .031 / .047 / .067 / .084 / .119 / .171 against .031 / .050 / .065 / .085 / .116 / .177; level 3 .105 / .138 / .200 / .249 / .344 vs .108 / .147 / .207 / .284 / .316; level 6 .053 / .061 / .084 / .101 / .167 vs .053 / .063 / .084 / .117 / .158; level 9 .025 / .034 / .056 / .065 / .099 vs .025 / .035 / .043 / .058 / .081 (`C5_report.json`).

## Time-to-level fallback in the tree search (own seat), tw by round, rival heads

**tw by round** (`twr=r0:r1:W`, `TimeMix::weight_at`): the time term's weight is 0 up to round r0 and ramps linearly to W at round r1 (default off; built and unit-compiled, the benches of the schedules (2:4:0.5), (3:5:0.5), (3:5:0.25), (4:6:0.75) on the solo cell and on the 4-player blocks are queued behind the fallback runs and not yet measured).

**Fallback root comparison** (own seat only, enemy nodes unchanged; seat keys `fb=N`, `fbz=Z`, `fbtol=T`, `fbstart=1`, `fbopp=rel|lead|both`; `crates/ti4-mcts/src/search.rs::fallback_pick`): the leaf vector of the own seat is `[leaf value, -E[T_10], -E[T_9], ..., -E[T_1]]` (E[T_k] from the main hazards for level 10 and the milestone head for k = 9..1, with the shared offsets), averaged PER ROOT CANDIDATE (count, mean and variance of every component over the simulations through it). After the search (sequential halving and its score untouched) the usual pick `a` and the runner-up `b` are compared component by component: the first component with `|mean_a - mean_b| >= z x SE + tol` (SE of the difference of the two means) decides: if it is the leaf value `a` stays, else the better of the two by that component is chosen; none decisive: `a`. Counters per decision level go into every result line (`fb`: index 0 leaf value, 1..10 = -E[T_10] .. -E[T_1], 11 none decisive, 12 fewer than 2 samples under a candidate). `fbstart=1` skips the leaf value (the "always fall back to time" extreme). With `fbopp` (needs a seat-general head, below) the comparison uses the rivals' readings: `rel` the relative speed `E[T_k](fastest rival) - E[T_k](own)`, `lead` the fastest rival's `E[T_10]` (slow the leader), `both`; and the own seat's time heads are then read at ANY leaf (the leaf's actor token chooses the reading), which removes the sample shortage below.

**Screen** (ck5 trunk with the C5 heads, `time=neg,tw=0.0` so the leaf value is ck5's own win value, 64/16, `lead=product`, 3 rule bots, Support off, 240 paired seeds of block 1M, baseline ck5 without fallback; s/game with the box shared by several jobs):

| threshold | win | paired diff (SE) | P(improve) | VP | s/game | decided by (value / T10 / T9 / deeper / none / too few samples, % of root decisions) |
|---|---|---|---|---|---|---|
| ck5 baseline | 0.650 | | | 8.81 | 7.9 | |
| z 0.5 | 0.671 | +0.021 (0.036) | 0.72 | 8.90 | 10.1 | 31 / 4 / 1 / 0 / 4 / 59 |
| z 1.0 | 0.683 | +0.033 (0.039) | 0.80 | 8.95 | 7.5 | 25 / 6 / 1 / 0 / 7 / 59 |
| z 1.5 | 0.658 | +0.008 (0.043) | 0.58 | 8.96 | 10.5 | 20 / 6 / 2 / 1 / 10 / 59 |
| z 2.0 | 0.650 | +0.000 (0.041) | 0.50 | 8.91 | 9.5 | 16 / 5 / 2 / 2 / 14 / 59 |
| z 3.0 | 0.658 | +0.008 (0.039) | 0.58 | 8.82 | 10.4 | 12 / 4 / 1 / 4 / 19 / 59 |
| margin 0.005 | 0.671 | +0.021 (0.038) | 0.71 | 8.75 | 10.2 | 25 / 11 / 1 / 0 / 3 / 59 |
| margin 0.01 | 0.642 | -0.008 (0.039) | 0.42 | 8.81 | 8.5 | 19 / 15 / 2 / 0 / 4 / 60 |
| margin 0.02 | 0.650 | +0.000 (0.040) | 0.50 | 8.80 | 9.8 | 11 / 19 / 3 / 0 / 6 / 60 |

Reading: no threshold has an established effect (largest +0.033, SE 0.04); only the first fallback levels ever decide (the -E[T_10] and -E[T_9] components; levels 8 and below decided in 0-1 % of the cases), and in 59 % of the root decisions the fallback could not even run (fewer than two own-seat leaf samples under one of the two best candidates: most expansions end at an opponent's decision, where the actor-token head reads the opponent). The "no threshold helps" result is therefore partly a sample shortage, which the any-leaf variant (seat-general head) addresses.

**Rival-seat readings** (the current heads were trained with the actor's own seat token only; held 4-player games of gen-q4, 200 games, 21.9k records, the head applied with each relative seat's token and labelled for that seat): actor seat main NLL 0.837, milestone NLL 1.380, main hazard per slot 2 / 4 / 6 / 8 / 10 pred .032 / .052 / .076 / .090 / .129 vs empirical .033 / .052 / .075 / .089 / .132; rival seats 1 / 2 / 3: main NLL 0.796 / 0.870 / 0.940, milestone NLL 2.09 / 2.04 / 1.99, predicted hazards 3-10x too small in the early slots (seat 1 slots 2 / 4 / 6 / 8 / 10: .001 / .006 / .015 / .022 / .055 vs .017 / .031 / .036 / .054 / .077): the actor-trained heads do NOT read rivals. The seat-general head (`Config.time_all`, marker tensor `rivals_flag`, Rust `Out::time_r` / `mile_r` for relative seats 1..3, parity test extended, `ti4mcts/time_train4_all.py`: all four seats' labels at every recorded decision) is trained on all 11,553 diversity games (features 1,325,239 x 4 seats).

**Seat-general head (RV: ck5 trunk, heads read every seat's token) and the any-leaf / opponent-aware fallback.** Held calibration by relative seat (gen-q4 held games, 137,660 records, labels relabelled per seat): actor seat main NLL 0.806, milestone NLL 1.387 (hazards slots 2 / 4 / 6 / 8 / 10 .033 / .049 / .066 / .082 / .110 vs .031 / .050 / .065 / .085 / .116); rival seats 1 / 2 / 3: main NLL 0.519 / 0.537 / 0.541, milestone NLL 1.304 / 1.315 / 1.306, main hazards e.g. seat 1 .020 / .031 / .037 / .052 / .072 vs .019 / .030 / .036 / .050 / .070 (calibrated; the actor-only heads were 3-10x off). Parity Rust vs PyTorch including the rivals' outputs: 1.1e-5 (40 real records). Fallback with these heads (own seat read at ANY leaf, so only 1 % of the decisions lack samples now), ck5, `time=neg,tw=0.0,fb=10`, 240 paired seeds block 1M, baseline ck5 0.650:

| variant | win | paired diff (SE) | P(improve) | s/game | decided by value / T10 / T9 / deeper / none (%) |
|---|---|---|---|---|---|
| own seat, z 1.0 (actor-token head, 59 % too few samples) | 0.683 | +0.033 (0.039) | 0.80 | 7.5 | 25 / 6 / 1 / 0 / 7 |
| any leaf, z 1.0 (RV) | 0.629 | -0.021 (0.044) | 0.32 | 6.4 | 51 / 13 / 5 / 5 / 21 |
| any leaf, z 0.5 | 0.617 | -0.033 (0.043) | 0.22 | 6.5 | 69 / 12 / 3 / 5 / 10 |
| any leaf, fbopp=rel (relative speed), z 1.0 | 0.629 | -0.021 (0.039) | 0.30 | 7.0 | 51 / 12 / 4 / 11 / 20 |
| any leaf, fbopp=lead (slow the leader), z 1.0 | 0.621 | -0.029 (0.043) | 0.25 | 7.5 | 51 / 13 / 0 / 0 / 34 |
| any leaf, fbopp=both | (still running, 79 of 240 games: 0.506) | | | | |
| always time first (fbstart=1, own seat) | 0.675 | +0.025 (0.040) | 0.73 | 7.2 | - / 37 / 0 / 0 / 2 |

So with the fallback actually running at nearly every decision, the paired point estimates are NEGATIVE (-0.02 to -0.03, SE 0.04), the opponent-aware readings do not help either, and levels 8 and below decide in 1-2 % of the cases each: the hypothesis that states indistinguishable by 10-VP speed separate by 9-, 8-, ... VP speed is not borne out at these budgets, no variant has a positive estimate worth a merge. Not run yet (queued, results will appear as `/root/deploytmp/solo/solo/{fB1b,fB05b,big0,bigA,bigB}.out.jsonl`, read with `tools/mcts/solo/solo4_sweep.py`): the second block (seeds 2,000,000+) for z 1.0 / 0.5 and the 256/64 budget (baseline, z 1.0, z 0.5; 240 seeds); the tw-by-round benches (solo and 4-player). Unfrozen-trunk arm (U5, ck5 trunk + C5 heads fine-tuned for 2 epochs on 10,361 relabelled games with policy CE + win/VP anchored to ck5 (weight 2) + hazards + milestone hazards + no-crossing; 93,696 held decisions): held main NLL 0.795 against 0.804 frozen, milestone NLL 1.357 against 1.382, win-head KL to ck5 0.0011, policy CE vs the search 1.1071 against 1.1091, top-1 0.5418 against 0.5430, value CE vs outcome 1.0613 against 1.0624: the trunk did not drift and the hazards gain a little (-0.009 main, -0.025 milestone NLL). Its benches (U5 at tw 0 as the strength check, and at tw 0.25, 240 seeds each on block 1M, baseline ck5 c0a) are queued after the fallback runs (`/root/deploytmp/solo/solo/u0a`, `u25a`, `u0b`, `u25b`) and were not measured when this was written.

**Status and measured rows of the queued runs** (checked 2026-11-14 05:17 UTC: nothing of this line is running any more; all queues finished; results in `docs/mcts_data/solo/` and `/root/deploytmp/solo/solo/`; paired by seed against ck5 without the time term, `solo4_sweep.py`; 3 rule bots, Support off, ck5 trunk, `time=neg,tw=0.0` for the fallback rows):

| run | seeds | win | paired diff (SE) | P(improve) | s/game |
|---|---|---|---|---|---|
| fbopp=both, any leaf, z 1.0 (rvE) | 240 block 1M, base 0.650 | 0.588 | -0.062 (0.042) | 0.07 | 6.5 |
| own-seat fallback z 1.0 (fB1b) | 240 block 2M, base 0.700 | 0.621 | -0.079 (0.038) | 0.02 | 6.8 |
| own-seat fallback z 0.5 (fB05b) | 240 block 2M | 0.642 | -0.058 (0.039) | 0.07 | 6.0 |
| own-seat z 1.0, blocks 1M + 2M pooled | 480, base 0.675 | 0.652 | -0.023 (0.027) | 0.20 | 7.1 |
| own-seat z 0.5, blocks 1M + 2M pooled | 480 | 0.656 | -0.019 (0.026) | 0.24 | 8.0 |
| 256/64, no fallback (big0) | 240 block 1M | 0.733 | | | 22.1 |
| 256/64, z 1.0 (bigA) | 240 | 0.754 | +0.021 (0.038) | 0.71 | 22.1 |
| 256/64, z 0.5 (bigB) | 240 | 0.775 | +0.042 (0.036) | 0.88 | 22.4 |
| U5 (unfrozen trunk), tw 0, block 1M (u0a) | 240 | 0.633 | -0.017 (0.041) | 0.34 | 6.0 |
| U5, tw 0.25, block 1M (u25a) | 239 | 0.649 | -0.004 (0.043) | 0.46 | 6.2 |
| U5, tw 0, block 2M (u0b) | 240 | 0.629 | -0.071 (0.041) | 0.04 | 5.9 |
| U5, tw 0.25, block 2M (u25b) | 240 | 0.625 | -0.075 (0.041) | 0.03 | 6.2 |
| U5 tw 0, 480 pooled | 480 | 0.631 | -0.044 (0.029) | 0.07 | 5.9 |
| U5 tw 0.25, 480 pooled | 479 | 0.637 | -0.040 (0.029) | 0.09 | 6.2 |
| ck5 + C5 heads, constant tw 0.25 (partial c25a) | 227, block 1M | 0.590 | -0.048 (0.044) | 0.13 | 8.1 |

Reading: on the second block the own-seat fallback is negative (-0.06 to -0.08), pooled over 480 seeds it is -0.02 (SE 0.027): no setting has a positive estimate at 64/16. At 256/64 the point estimates are positive (+0.021 at z 1.0, +0.042 at z 0.5, SE 0.036-0.038, 240 seeds, ck5 baseline 0.733, about 22 s/game for all three) with the fallback running at about 60 % of the decisions (value 41-50 %, -E[T_10] 6-7 %, 38-39 % too few samples): a hint, not an established effect (P 0.71 / 0.88; not repeated on a second block). The unfrozen-trunk net U5 is not stronger: with the time term off it scores -0.044 (SE 0.029) against ck5 over 480 seeds (the policy fine-tune on solo-style search targets moves it off ck5 slightly), and the time term adds nothing on top (-0.040). The constant-weight ck5 time leaf was stopped at 227 of 240 games: -0.048 (SE 0.044). NOT RUN (the queue that held them was stopped when the fallback was prioritised, no outputs exist): the tw-by-round benches (`twr`: (2,4,0.5), (3,5,0.5), (3,5,0.25), (4,6,0.75)) on the solo cell and on the 4-player blocks, the solo-cell fallback checks (sB1-3), ck5 tw 0.20 / 0.30 sweeps beyond the partial 0.25.

**256/64 fallback, both blocks (ck5 trunk, `time=neg,tw=0.0,fb=10`, 3 rule bots, Support off, 240 paired seeds per block, baseline without fallback; `tools/mcts/solo/big_report.sh`).** own-seat = C5 actor-token head, any-leaf = RV seat-general head (the own seat is read at every leaf; `few` = share of root decisions with fewer than 2 samples under a candidate):

| variant | block 1M (base 0.733) | block 2M (base 0.725) | pooled 480 (base 0.729) | s/game | few |
|---|---|---|---|---|---|
| own-seat z 1.0 | 0.754, +0.021 (0.038) | 0.767, +0.042 (0.037) | 0.760, **+0.031 (0.026)**, P 0.88 | 23.4 | 39 % |
| own-seat z 0.5 | 0.775, +0.042 (0.036) | 0.729, +0.004 (0.038) | 0.752, +0.023 (0.026), P 0.81 | 21.7 | 38 % |
| any-leaf z 1.0 | 0.754, +0.021 (0.038) | 0.754, +0.029 (0.039) | 0.754, **+0.025 (0.027)**, P 0.82 | 25.6 | 1 % |
| any-leaf z 0.5 | 0.742, +0.008 (0.037) | 0.750, +0.025 (0.039) | 0.746, +0.017 (0.027), P 0.73 | 24.5 | 1 % |

Seven of the eight block rows are positive, the pooled estimates are +0.017 to +0.031 (SE 0.026-0.027, about one SE), VP 9.2-9.4 against 9.1; the cost per game is about +5-15 % wall time against the 22 s of the baseline at this load (the any-leaf variant adds the head readings at every leaf). At 64/16 the same fallback was zero to negative (pooled own-seat -0.02, any-leaf -0.02 to -0.03), so it is meant for 256/64 seats only. Decision (user rule: adopt on a positive point estimate): put the ANY-LEAF z 1.0 variant into the diversity loop for 256/64 net seats; the heads are tied to the trunk they were trained on (a new teacher needs `tools/mcts/solo/retrain_time_heads.sh CKPT OUT`, one command, about 65 min on 3 threads for 1.3M+ records and four seats).

**Retrain script for a new checkpoint** (the loop's teacher changes with each checkpoint): `tools/mcts/solo/retrain_time_heads.sh CKPT_WEIGHTS OUT_DIR [GEN_DIR ...]` (frozen trunk, relabelled diversity games, about 40 min on 3 threads; writes `OUT_DIR/weights.t4w` and `report.json`; features cached in `OUT_DIR/cache.pt`). Seat string with it: `mcts:net=OUT_DIR/weights.t4w,sims=64/16,m=8,gumbel=0,lead=product,time=neg,tw=0.0,fb=10,fbz=1.0`. Cost: about +0-30 % wall time per game (the heads add a small forward cost; the fallback needs no extra simulations).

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
