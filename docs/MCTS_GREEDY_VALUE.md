# The greedy value network (lane greedy-1)

Branch `core-mcts-greedy-1` (from `core-mcts-alpha-1` + `core-mcts-features-v3`). Not pushed. Times Berlin. Idea of the user: a value net that predicts, per seat, the victory
points the seat GAINS until the end of the current round (6 classes: 0, 1, 2, 3, 4, 5 or more), and a bot that is greedy on it: apply each candidate option, evaluate the
afterstate for all four seats, pick the option where "my expected gain" beats the opponents' the most. Horizon: end of round only.

## 1. Design and decisions

### 1.1 End of the round

The engine's round counter (`Position::round()`, `core.meta().round`) is incremented in `begin_next_round`, which runs at the start of the NEXT strategy phase, i.e. after the
action phase, the status phase (scoring, readying) and the agenda phase of the round. So "end of round R" = the first question of round R+1 (or the end of the game). The label of a
position of round R is `vp(first position of round R+1) - vp(position)` per seat; points scored in the status phase of round R (public/secret objectives, Imperial is an action) and
points from the agenda phase count. The round counter moves before nothing else scores, so no point of round R leaks into R+1.

* **Game ends mid-round** (a seat reaches 10 VP, the engine ends the game at once): the window closes at the end position; the gain is whatever the seat has then.
* **Final round / round cap** (the harness stops at round 12): the open window closes with the last position's points.
* **Class clamp**: gains below 0 (a seat can lose a point: Support for the Throne returned, a lost relic effect) count as class 0; 5 or more is the top class.
* **Support for the Throne**: see 1.5; the points a seat holds from exchanges of the note are subtracted from the label ("points from play").

### 1.2 The score

* Expected gain `E[g] = sum_k p_k v_k` with `v = (0, 1, 2, 3, 4, v_top)`. The top class (5 or more) is very rare (about 0.07 % of seat-positions, section 2), so its value hardly
  matters; chosen `v_top = 5.5` (the key `top=`; the mean of the 5+ labels is reported in section 2 and is within 0.1 of it).
* The afterstate's value for a seat is `(vp_after - vp_now) + E[g | afterstate]`: the points the walk to the afterstate already gave (a scored objective, a point from an action)
  plus the net's expectation of the rest of the round. The net itself only predicts the gain from ITS position on.
* Criterion (key `crit=`): `mean` (default): `E_me - mean(E_rivals)`; `max`: `E_me - max(E_rivals)`; `own`: `E_me` alone (ablation). Ties: the lowest option index.

### 1.3 Positions, afterstates, what the data is

* An afterstate of an option is "the position after the option and after the engine's walk to the next tree question": the same walk as the search's expansion
  (`advance_to_tree_decision`: the rule bot with its view answers the small asks, a tree question with a single answer is taken, dice are sampled from a stream seeded by the game
  and the option). That position is by construction the **pre-decision position of the next tree question**, which is exactly what every record of the existing shards is. So the
  training positions are ordinary tree-question positions (any actor, any kind) and no separate "afterstate" encoding exists: afterstates ARE decision positions of the next question.
  What differs is only the selection: the played line visits only the afterstate of the option actually played, so the net sees the unplayed options' afterstates only through
  other games (the epsilon-exploration of the data generator widens this, section 2).
* The encoding is the actor's view of the question's asker (an afterstate whose next question is a rival's is encoded from the rival's view). To avoid reading rivals' hidden cards,
  the root is **determinised** for the deciding seat (as the search's root) before the options are applied.
* Combat dice: a move into a contested system does not roll at the move option (the fleets are still moving); the dice are rolled when the movement ends. An afterstate that
  passes a roll samples it once (`dice=N` averages N samples; the sample stream is seeded by the game seed, the decision and the option, so the bot is deterministic). Limitation: with one
  sample the contested afterstates are noisy; `combat=markov` (branch `core-mcts-combat-resolve-1`) was not tried.

### 1.4 Net

The v3 feature encoder (`FEATURE_VERSION 3`) and the existing trunk (d48, 2 system blocks, 1 joint block, mean readout). A second head `gain` (config flag `gain`, default off): per seat
`g2(relu(g1([h, seat token])))`, `h` the pooled readout of the policy/value net (2d), the seat token of the actor-relative seat k (d), `g1: 3d -> 64`, `g2: 64 -> 6`, the same weights for
every seat (the seat position embedding tells them apart). Outputs `[4][6]` logits in the actor-relative seat order of the win head. The weights file format is unchanged (two extra
tensors `g1.*`, `g2.*`; a net without them loads as before; Rust `Out.gain` is empty). The greedy net is a separate net file: initialised from scratch-v3's trunk, then trained on the gain loss
only (the policy and win heads of that file are stale and unused). Reasons: a frozen trunk trained for the win has no reason to carry the round-gain information; sharing one file for both
objectives would need a joint loss and a lot more data. A later hybrid may use the same file with its win head re-trained.

### 1.5 Support for the Throne

User requirement: the notes must not be exchanged in the games we label and bench, so no VP moves by trade (a note received scores a point for the holder immediately; it goes back
when its holder activates the owner's home system, which loses it again).

* The engine: `Position::support_vp()` (new) sums the ledger's `SupportForTheThrone` rows per seat (a receipt +1, the return -1). Trades: `answer_transaction` / `propose_transaction`
  asks, answered by the rule bot (also inside every MCTS seat's delegation).
* Knob `no_support_trade` (rule bot tuning, off in every bot version; set by the harness flag `--no-support-trade` of `mcts_tables` and `mcts_greedy_data`, installed per game on the
  thread): the seat never proposes, accepts or answers a transaction whose text names a Support (either side), and the backward-planning holdings answer never accepts one.
  The shipped bot is unchanged (`BOT_VERSION` 6; v7 staging unchanged; test: the knob is off in v1-v7).
* Labels: the collector subtracts from every seat's window the Support points it gained in that window, so even games with exchanges give "points from play" labels. The data of
  section 2 was generated with the knob on (zero exchanges) and, for the count, a 200-game set with exchanges allowed (section 2.3).

### 1.6 Noise of the label and how to reduce it

A label is the outcome of ONE playout from the position (the dice, the opponents' choices, the hidden cards drawn later). Its variance is large next to the signal: a seat's gain in the rest
of a round is mostly 0 or 1 and decided by who gets to score. The net learns the conditional distribution (the class probabilities), so the noise costs calibration data, not bias, but
distinguishing two options needs a difference of options' expected gains that is far below one playout's spread. Reduction: forkeval-style forks (branch `core-mcts-production-stage0`,
worktree `agent-abc2bdb5c8c25d588`, tools `forkeval`/`playlog`): from the same position several playouts with different seeds give a distribution per position; K forks cut the variance
of the label by K. Not done in this lane (the single playout of 1.8 M positions is already a large sample); the natural next step is K = 4 forks at the positions of an option set (all
afterstates of one decision with the same seeds) to train the CONTRAST between options directly.

### 1.7 Hybrid hook (not built)

`GreedySpec.win_net` / `win_weight` (seat keys `winnet=`, `winw=`): the score becomes `gain score + winw * (P_win,me - mean P_win,rivals)` with the win probability of a win net on the same
afterstate (one more forward pass). Default weight 0 = off; it is a hook only (untested beyond compiling). The intended design: a net trained on the end-of-game win with the same
afterstate encoding, weighted by the round (the end-of-round gain is the dense signal early, the win head the long-term one), possibly learned.

## 2. Data

Generator `mcts_greedy_data` (4 rule bots v7, epsilon 0, 0.08, 0.2 by seed, one pass, no replay): the existing shards hold only net-seat full-search records, not the played answers, so round-end labels would need full-search replays (24+ core-h). New labels cost 1.6 s per game.

* Train: 2,400 games (seeds 8,000,000+), 1,747,996 positions (about 730 per game), knob `no_support_trade` on. Held: 200 games (9,000,000+), 147,821 positions. Class counts of the train set per round bucket (round 1, 2, 3+; classes 0, 1, 2, 3, 4, 5+): r1 [706326, 112554, 5074, 233, 81, 0]; r2 [506541, 344373, 98489, 16449, 2355, 321]; r3+ [1762735, 2084302, 1088375, 233313, 27946, 2517]. Held share of seat-positions: 42.6 / 36.5 / 17.2 / 3.2 / 0.43 / 0.07 %. Top class 0.07 %, so its value (5.5) hardly matters.
* Support exchange (2.3): 200 games with trades allowed: 899 trade questions naming a Support, all moved; 2,284 seat-rounds (about a third) had Support points in the window. Round 3+ classes raw [120361, 144663, 84849, 23585, 3393, 577] vs after subtracting [125619, 154945, 79753, 15341, 1560, 210]; r2 raw [31955, 30269, 13430, 3498, 1128, 100] vs [40424, 30168, 7491, 2146, 133, 18]; r1 raw [52817, 14624, 1661, 70, 0, 0] vs [59369, 9348, 455, 0, 0, 0]. Not rare: the knob (0 exchanges in 2,400 games) and the subtraction both apply.

## 3. Net g1 (held-out, 147,821 positions of 200 unseen games)

Trunk of scratch-v3 + gain head, 2 epochs, 4 threads (about 12 min per epoch). Log loss 0.840 (class prior 1.173), Brier 0.474, accuracy 64.2 %, corr(expected, actual) 0.665; mean predicted 0.828 vs actual 0.827, decile calibration within about 0.03. By round (log loss, prior): r1 0.389 (0.887), r2 0.791 (1.044), r3+ 0.921 (1.242). Rust vs PyTorch parity 6.7e-6 (smoke net, same code; test `parity.rs` compares `out_gain`). Not done: the scalar-regression target ablation; the afterstate-only training variant (afterstates are decision positions, see 1.3).

## 4. Benches (240 seeds 1,000,000-1,000,239, tested seat against 3 rule bots v7, knob off so they compare with the older rows)

| row | win share (Wilson) | VP | s/game |
|---|---|---:|---:|
| rule bot | 32.9 % (27.3-39.1) | 7.55 | 1.2 |
| rule bot, knob on | 26.2 % (21.1-32.2) | 7.40 | 1.3 |
| 1-ply greedy from round 2 (crit mean) | 14.2 % (10.3-19.1) | 6.74 | 2.4 |
| 1-ply from round 2, crit max / own | 13.8 % / 13.3 % | 6.82 / 6.85 | 2.6 / 2.7 |
| 1-ply greedy from round 3 | 24.6 % (19.6-30.4) | 7.28 | 2.1 |
| stage 2 (leaf=greedy, scratch-v3 priors, 64/16) from round 3 | 58.8 % (52.4-64.8) | 8.89 | 8.3 |
| net-d1 64/16 (960 games) | 67.2 % | 9.14 | 3.0 |
| scratch-v3 64/16 (960 games) | 71.8 % | 9.30 | 7.7 |

Paired on the same 240 seeds: stage 2 (round 3) against scratch-v3 -11.7 +- 4.4 points, VP -0.35 +- 0.13, P(improve) 43.8 % [39.2, 48.3]; against net-d1 -8.3 +- 4.3, VP -0.20 +- 0.14, P(improve) 47.5 %; against 1-ply greedy round 3 +34.2 +- 4.2, VP +1.61, P(improve) 71.5 %. VP difference without Support points can only be computed for rows that carry `support_vp` (the new rows); for the stage 2 row against 1-ply it is +1.24 +- 0.16.

Diag (1-ply from round 3, 24 games, 2,663 decisions): picks agree with the rule bot 36.2 % and with the 64/16 search 41.1 % (rule and search agree 40.8 % with each other).

## 5. What did not work, open points

* The 1-ply greedy bot loses to the rule bot at every start round (earlier start = worse), whatever the criterion. Hypotheses (untested): the one-round horizon undervalues investments; single-playout labels trained on rule-bot play only; counterfactual afterstates are off the training distribution.
* Stage 2 (greedy net as leaf of the round-deep search) is far better than 1-ply but below scratch-v3 and net-d1 at 64/16 (not significant against net-d1). No 960-game bench was run: no candidate is competitive. Stage 2 from round 2 (`l2-240`): 47.5 % (41.3-53.8), 8.42 VP, 7.5 s per game; against scratch-v3 on the same seeds -22.9 points, VP -0.83, P(improve) 36.7 %: starting earlier is worse here too.
* Next steps: forkeval-style counterfactual labels (K forks of all afterstates of one decision), a second data round from the greedy/stage 2 bot's own games, the hybrid with the win net (hook only), `combat=markov`.

## 6. Hybrid, criteria, g1b, dual and triple heads (all 240 seeds, 64/16, from round 3 unless noted; reference scratch-v3 70.4 %, net-d1 67.1 % on the same seeds)

Paired difference of win share against scratch-v3 (points +- SE), VP difference, P(improve); against net-d1 in the last but one column.

| row | win | vs scratch-v3 | VP | P(imp) | vs net-d1 | s/game |
|---|---:|---:|---:|---:|---:|---:|
| stage 2 pure, crit=mean (g1) | 58.8 | -11.7 +- 4.4 | -0.35 | 43.8 | -8.3 | 8.3 |
| stage 2 pure from round 2 | 47.5 | -22.9 +- 4.0 | -0.82 | 36.7 | -19.6 | 7.5 |
| stage 2 pure, crit=max | 58.3 | -12.1 +- 4.1 | -0.28 | 44.6 | -8.8 | 9.2 |
| stage 2 pure, crit=totmax (endbonus 2 / 0) | 54.6 / 54.2 | -15.8 / -16.2 +- 4.2 | -0.40 | 42.5 | -12.5 | 9.4 |
| hybrid max, winw 0.25 | 65.0 | -5.4 +- 4.1 | -0.25 | 47.7 | -2.1 | 8.8 |
| hybrid max, winw 0.5 | 67.1 | -3.3 +- 4.1 | -0.14 | 47.9 | 0.0 | 5.6 |
| hybrid max, winw 0.75 | 70.0 | -0.4 +- 4.2 | 0.00 | 50.0 | +2.9 | 5.5 |
| g1b (8 epochs) pure, crit=max | 55.8 | -14.6 +- 4.2 | -0.42 | 42.3 | -11.2 | 9.7 |
| g1b hybrid winw 0.75 | 66.7 | -3.8 +- 4.1 | -0.21 | 47.7 | -0.4 | 13.2 |
| jb2 (dual head net) pure | 60.8 | -9.6 +- 4.2 | -0.36 | 45.4 | -6.2 | 6.6 |
| jb2 hybrid 0.75 (win term = scratch-v3's head) | 67.9 | -2.5 +- 4.3 | -0.10 | 49.0 | +0.8 | 6.7 |
| jc (triple net) pure, 1 round | 56.2 | -14.2 +- 4.3 | -0.34 | 42.9 | -10.8 | 6.7 |
| jc pure, 2-round horizon (`hrounds=2`) | 60.0 | -10.4 +- 4.3 | -0.27 | 45.4 | -7.1 | 6.6 |
| jc hybrid 0.75, 2-round horizon | 69.2 | -1.2 +- 4.2 | -0.02 | 50.4 | +2.1 | 6.9 |
| 1-ply crit=max / totmax from round 3 | 19.2 / 20.0 | about -51 | -2.3 / -2.0 | 18.5 / 19.8 | -48 | 1.4 |

* Criteria: mean, max and totmax are equal within noise at 1-ply and as the stage 2 leaf (totmax a little lower); `endbonus` does not matter (54.6 vs 54.2). Sum and soft were implemented, not run.
* Hybrid scaling: `winw*(p_win - 1/4)/wscale + (1-winw)*score/gscale`, wscale 0.26 (measured RMS of the centred win term), gscale per criterion (mean 0.61, max 0.79, totmax 2.75, soft 0.11, sum 1.8), all measured on about 100,000 leaf evaluations. The win term is scratch-v3's value head from the same forward pass as the priors.
* Win rate rises smoothly with winw and reaches scratch-v3's level only at 0.75; the greedy term adds nothing measurable on top of the win head. No 960-game bench: no row beats scratch-v3 on the point estimate.
* g1b (8 epochs instead of 2): held log loss 0.8386 vs 0.8400, flat (the continuation's epochs 0.9985, 0.927, 0.914, 0.868, 0.843, 0.839; each continuation restarts the learning-rate cycle); bench rows worse than g1. Longer training does not help.
* Dual and triple heads: held gain log loss jb2 0.883, jc 0.884 (next-round head 1.235), g1 0.840. The win head of the joint nets stayed damaged: win CE 1.40 (jb2), 1.23 (jc) vs 1.054 for scratch-v3 on the same held games, and 1.145 vs 0.977 even on train shards (under-trained, not memorising; per-game weighting did not fix it). The retrain jb3 (win weight 5, lr 2e-4, aux data every step) reached win CE 1.19 and gain 0.967, so it was dropped and not benched. The hybrid rows above therefore use scratch-v3's own value head for the win term (`jointwin=0`) and the joint net only for its gain heads; `jointwin=1` was not benched. Aux mixing of the search value data is simple (alternating batches, gain loss masked) and works.
* Two-round gain (`hrounds=2`, head 1 + head 2): pure 60.0 % vs 56.2 % at one round for the same net, +3.8 points, inside the noise, still below scratch-v3.

## 7. Verdict

No greedy variant beats scratch-v3 on the point estimate. The best rows are hybrids with a high win weight (hybrid max 0.75: -0.4 +- 4.2; jc hybrid 0.75 with the 2-round horizon: -1.2 +- 4.2; jb2 hybrid 0.75: -2.5 +- 4.3), within noise of scratch-v3 and at or slightly above net-d1 (+2.9, +2.1, +0.8; P(improve) 50 to 54 %). The 1-ply bot is far below even the rule bot. Recommendation: adopt nothing from this lane. The end-of-round gain net is well calibrated (held log loss 0.84 vs 1.17 for the class prior, accuracy 64 %) but adds nothing to the game-end value in the search and loses when used alone. Not tried: counterfactual (forkeval-style) option labels, a second data round on the bot's own games, a joint net with a properly trained win head (lower learning rate, longer, search value data as the main stream), `combat=markov`, the sum and soft criteria.

## 8. Support for the Throne (summary)

The rule bots exchange the note often when trades are allowed (about a third of seat-rounds affected, section 2). `no_support_trade` (rule-bot tuning, off in every version; flag `--no-support-trade`) removes it, and the labels subtract it anyway. The benches here ran with trades allowed so they compare with the earlier rows; `support_vp` is recorded per game in the new rows (stage 2 against 1-ply: VP difference without Support points +1.24 +- 0.16).

## 9. The same test on the te card set (2026-11-12)

Card-set correction: `mcts_spec` leaves the card set unset, and the engine's default for an unset set is the `te` strategy cards, so the greedy rows of sections 4 and 6 were already played on te. `TI4_MCTS_CARD_SET` (commit b585f351f, applied here as its one-line switch in `table.rs`) only makes the choice explicit (`te` or `pok`); the te rows below set it to `te`, so nothing changes against sections 4 and 6 except that this is now documented. The pok-trained net g1 was trained on rule-bot games of that same default set.

Support finding: the benches below run with `no_support_trade` on for all rows (`--no-support-trade`), the fair setting (with trades allowed the MCTS seat collects about 2 VP per game of Support asymmetry from the rule bots, which is why rows with the knob off are not comparable to these). The reference rows (scratch-v3, net-gb, te-s3) are the te-redo rows with the knob on.

240 seeds 1,000,000-1,000,239, 64/16, from round 3, crit=max, 3 rule bots v7, knob on. Paired difference of win share (points +- SE) / VP / P(improve):

| row | win | vs scratch-v3 (55.4 % on these seeds) | vs te-s3 (57.5 %) | s/game |
|---|---:|---|---|---:|
| (a) hybrid 0.75, g1 + scratch-v3 policy/win | 49.6 | -5.8 +- 4.4 / +0.09 / 48.5 % | -7.9 +- 4.3 / -0.14 / 49.0 % | 6.8 |
| (b) pure stage 2 (winw 0), g1 + scratch-v3 priors | 37.1 | -18.3 +- 4.2 / -0.43 / 40.0 % | -20.4 +- 4.4 / -0.67 / 38.8 % | 6.8 |
| (c) hybrid 0.75, g1 + te-s3 policy/win | 55.0 | -0.4 +- 4.2 / +0.10 / 49.8 % | -2.5 +- 4.6 / -0.14 / 49.0 % | 7.0 |
| (d) hybrid 0.75, te-retrained greedy head + te-s3 | 51.7 | -3.8 +- 4.4 / +0.11 / 49.8 % | -5.8 +- 4.4 / -0.12 / 48.8 % | 7.0 |

References over 960 seeds: scratch-v3 55.7 % / 8.54 VP / 8.7 s, te-s3 57.9 % / 8.69 VP / 8.2 s, net-gb 54.1 % / 8.45 VP.

(d): greedy labels regenerated on te games (1,200 train games, 872,136 positions; 100 held games; knob on), gain head only fine-tuned from g1 for 1 epoch (trunk fixed): held log loss 0.861 against 1.192 for the class prior, accuracy 63.1 %, corr 0.666 (g1 was 0.840 on its own held set). The better head did not help the bench (51.7 % vs 55.0 % with g1).

Verdict on te: the greedy leaf does not help. No row is above scratch-v3 (best (c) -0.4 +- 4.2) or te-s3 (-2.5 +- 4.6) on the point estimate, so no 960-game extension. The picture is the same as on the earlier rows (section 6): the pure greedy leaf is far below (37 % here, 58 % there against 70 %), the hybrid at winw 0.75 reaches the level of the net that supplies the win term; the greedy term adds nothing measurable. VP differences are about zero for the hybrids with te (+0.1), i.e. the greedy leaf neither helps nor hurts in points; the pure leaf is worse on te than before. Recommendation for the lane: stop; keep the code (it is off by default) and the written results, do not adopt it.
