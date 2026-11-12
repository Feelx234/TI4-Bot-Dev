# MCTS budget build, stage 1: ProdBudget and LeadPay as afterstate decisions

Branch `core-mcts-budget-build-1` (from `core-mcts-budget-1`, merged with `core-mcts-features-v3`). Written 2026-11-12 (Berlin). No heavy gate, no push, no deploy.
Decision of the user (2026-11-12): a staged build of the plan + packer idea, production first; later (same day) the Leadership buy is built the same way in the same stage.

## 1. Design

**Where the decision lives.** The net seat is wrapped by `ti4_mcts::prodplan::ProdAgent` (already there for the stage-0 knobs). Two new
decisions are made INSIDE that wrapper, at the question, and played through the answer layer; the search tree itself is not changed (no new
`TreeKind`, no policy head, no feature version 4):

* `ProdBudget` (seat flag `prod=budget`, default off): at the first question of a production window the options are the DISTINCT bundles that
  the budgets b = 0, 1, ..., 20 and "unlimited" give under the rule bot's own optimiser (`budget::bundle_for_budget`; about 8 per window; the rule
  bundle is always one of them, `save` = b0 is one). Every option is played on a fork up to the first question after the window (the rule bot
  answers payments and placements: `choose::prod_afterstate`), the afterstate is scored, the best option wins only when its score exceeds the
  rule bundle's score by more than `pmargin`; otherwise the rule bot answers as before (no script, so the play with the flag on and no
  deviation is the unchanged play).
* `LeadPay` (seat flag `lead=pay`, default off): at each Leadership purchase point of the seat (the yes/no of a secondary, or the purchase
  question of the primary) the options are 0..min(max,7) tokens (influence 0, 3, ..., 21) and "all" when more than 7 could be bought; the rule
  bot's own answer in tokens (0 or 1: its answer is one atom, see the study) is always an option. Each option is applied on a fork (answers: "yes"
  then the purchase set for n tokens, lead atom = the rule bot's own first atom, canonical fill; `choose::lead_decision`), the rule bot allocates
  the bought tokens (the `gain_command_token` questions), and the position after that is scored. Deviation only above `lmargin`.
  The allocation of the bought tokens stays with the rule bot in this stage; the production log records the pools before and after.

**Score.** `score = win probability of the seat + vp_w * expected VP / 10 + w . (f - f_rule)` from the value heads of a net (`pnet=`/`lnet=`
default: the seat's own net; so the choosing net can be a fine-tuned copy while the search keeps scratch-v3). `w` (`prodw=`, `leadw=`: a JSON
list) is a linear option-feature term, empty by default.

**Option features (the kind's own).** Computed from the option only (`choose::prod_features`, 16 columns): money spent, units, ground
forces, fighters, mid ships, capital ships, capital money, hit points and expected hits (crude per-unit table), the same relative to the
rule bundle (spent, units, ground, ships, capital, hit points), the lowest budget level that gives the bundle. Leadership
(`choose::lead_features`, 12 columns): tokens bought, influence spent, trade goods after, tactic/fleet/strategy tokens after and their
deltas, ready influence and resources after, the maximum buyable. These columns are written with every dumped option (`chooseoracle`) and are
used by the optional linear term only. The value net sees the afterstate through the ordinary feature version 3 (units on the board, seat
trade goods, tokens, round, objectives): **nothing new beyond v3 is needed for the afterstate evaluation; the option columns above are the
only new columns, and feature version 4 is not needed.** Not yet features: passes with 0 tactic tokens so far, Diplomacy availability and the
money needed for planned production (the plan-state proxies of the study); they enter with the plan state of stage 3.

**Second evaluation mode (the gate fallback).** `po=K` (and `phor=R`): every option is scored by K forked playouts (the rule bot at every
seat, chance re-seeded by salt) to the end of R rounds, the net scoring the position reached (the value head is used only at the end of a
playout, positions it has seen all the time). It does not rely on a head that has never seen the afterstates of different purchases.

## 2. Plan state for stages 2 and 3 (design only)

The plan state (not built; stage 3) is the remaining money LEVELS per purpose (production, research, Leadership, reserve) as a small vector, not
planets: `{prod: r_p, research: r_r, lead: i_l, keep: bool}`. A deterministic packer maps the levels onto the CURRENT ready planets at every spend question
(the study measured 0.00 VP loss against the best pure assignment), so a lost or exhausted planet needs no repair. Re-plan triggers, each a
decision with "keep" as option 0 (the plan clamped to what is available): round start, a window spent, a planet lost or gained, planets readied
(Diplomacy, Bio-Stims, status phase, cards, expeditions), trade goods changed; 2.4 decisions per seat-round with the first three, 3.9 with all.
Stage 2 (research level, Leadership steps of 3 as a plan level) reuses exactly this layer: LeadPay below is the one-shot form of the
Leadership level; the production budget below is the one-shot form of the production level. What stage 2 needs that exists now:
`choose::lead_decision` (the answer for n tokens), `choose::prod_afterstate`, the option-feature functions, `chooseoracle` (afterstate
dump with option columns and optional forked-playout values), `labels.py` (windows and labels), the gate scripts. What it does not have: a
scorer that works (section 5), and the money-need state columns (planned windows left, money needed for the next window, shortfall).

## 3. Data

* Production training windows: the 296 stage-0 windows of `/root/deploytmp/mcts-data/production/oracle/train` (149 games with exploration tags,
  net-d1 64/16 continuation, K=8; the games are replayed with `--prod-explore 0.3 --prod-k 8` and re-encoded at feature version 3 by
  `chooseoracle`) + 62 new windows (all-rule games, seeds 3,500,000+, the budget oracle's 22 budgets collapsed to 7.9 distinct bundles, K=8
  rule-bot continuations: 0.8 s a playout instead of 5 s; `/root/deploytmp/budget-build/genr-out`). Total 359 windows (181 games), 2,794 options.
* Leadership training windows: 63 new windows of the same kind (0..7 tokens, 5.5 options per window, K=8). Held: the 21 oracle windows of the budget
  study.
* Held (never trained on, labelled with the net-d1 64/16 continuation, K=8 or 16): 48 stage-0 evaluation windows (K=16), 24 budget-study production
  windows, 21 Leadership windows. The three sets are in `dump2`/`dump3` (`chooseoracle`, v3 afterstates, scratch-v3 scores).
* The requested 1,500 windows per kind were NOT reached: one K=8 window costs 45 s (idle) to 75 s (this box under load 8-16) of a core, so 125
  new windows took 1.5 h on 2 workers. Effective numbers: 359 + 63 windows, 2.8k + 0.35k options. Label noise: the standard deviation of the
  options' mean VP inside a window is 0.47 VP (K=8: SE of one option's mean is about 0.6), so most of the spread between options is noise;
  the pairwise labels are noisy and a window's best option in sample is mostly selection (stage 0: in-sample best minus rule +0.27, cross-fit -0.12).
  The `no_support_trade` knob of `core-mcts-greedy-1` was not taken (it needs the rule-bot tuning change and a 5,000-line merge); the held
  windows and the reference bench do not use it either.

## 4. Training

`tools/mcts/choose/finetune.py` (arm A): value BCE of the seat's win probability against the option's mean win share, VP head MSE (0.1), pairwise
ranking over the options of a window (weight 0.5, label = higher mean VP, pairs below 0.1 VP dropped, weight min(1, |dVP|/0.5)), per-game weight
min(1, 10/options of the game), plus the ordinary self-play value loss on anchor batches (12 generation-a shards) so that the win head stays.
Trainable: value heads, readout norm, the joint block and the input projections (policy heads frozen; the heads-only run did not learn the
ranking: the ranking loss stayed at ln 2). lr 5e-4, 6 epochs. The fine-tuned copy `ft3` is used only for the chooser (`pnet=`/`lnet=`); the
search net stays scratch-v3. Held win CE of ft3 on the usual held set (7,059 records): vs outcome 1.0805 -> 1.0845, vs TD 1.110 -> 1.133 (the
usual 1.05-1.08 band is the outcome CE: unchanged within 0.004).
`tools/mcts/choose/scorer.py` (arm B, standalone head, NOT the two new policy-head tree kinds: that needs a v3 trunk change in Rust and
the shard writer; a head on the frozen trunk was a day less): input [pooled state h of the window start, h(afterstate) - h(start), option columns]
-> MLP(48) -> score; listwise loss against softmax(centered mean VP / T) (T chosen by 5-fold CV over the training windows, never on held) + auxiliary
regression of the centered VP, weight decay, dropout, early stopping on inner validation games. Weights: `/root/deploytmp/budget-build/ft3/weights.t4w`.

## 5. The gate on held windows (before any whole-game bench)

`python3 tools/mcts/choose/arms.py prod|lead --ft ft3=...` (numbers in `/root/deploytmp/budget-build/arms3-*.txt`, earlier fits in this section's text).
Gain = held VP of the pick minus the rule option on all salts; the scores never see the playouts, so no winner's curse. The rule option alone
has Spearman +0.17 on the 48 stage-0 windows (it is the best option more often than the others), so +0.17 is the floor, not a skill.

| held set | arm | Spearman [95 % boot] | top-1 vs oracle (rule / chance) | regret | paired gain VP [95 % boot] | P(improve) |
|---|---|---|---|---|---|---|
| prod, 48 stage-0 | off-the-shelf scratch-v3 p | +0.03 [-0.06,+0.13] | 0.23 (0.42 / 0.27) | 0.44 | -0.17 [-0.31,-0.04] | 0.39 |
| | A fine-tuned head (ft2 / ft3) p | +0.19 / +0.11 | 0.35 / 0.33 | 0.35 / 0.33 | -0.09 [-0.23,+0.03] / -0.06 [-0.17,+0.05] | 0.50 / 0.47 |
| | B option scorer | +0.14 / +0.17 [+0.05,+0.27] | 0.31 / 0.33 | 0.40 / 0.29 | -0.13 / -0.03 [-0.13,+0.07] | 0.47 / 0.49 |
| | A + B | +0.18 / +0.17 | 0.33 / 0.35 | 0.33 / 0.27 | -0.06 / 0.00 [-0.10,+0.09] | 0.50 |
| | forked playouts (K=6, 2 rounds) | +0.14 [+0.02,+0.27] | 0.35 | 0.33 | -0.06 [-0.17,+0.05] | 0.43 |
| prod, 24 budget-study | off-the-shelf p | +0.07 | 0.54 (0.54) | 0.57 | -0.01 [-0.13,+0.13] | 0.48 |
| | A ft3 p | +0.07 | 0.54 | 0.53 | +0.04 [-0.09,+0.18] | 0.46 |
| | B scorer | +0.07 | 0.62 | 0.39 | +0.18 [-0.01,+0.47] | 0.54 |
| | A + B | +0.04 | 0.50 | 0.45 | +0.12 [-0.11,+0.42] | 0.44 |
| | forked playouts | +0.04 | 0.46 | 0.41 | +0.16 [-0.06,+0.43] | 0.52 |
| lead, 21 budget-study | off-the-shelf p | +0.22 [+0.05,+0.40] | 0.52 (0.52 / 0.54) | 0.13 | -0.02 [-0.11,+0.07] | 0.52 |
| | A ft2 / ft3 p | +0.19 / +0.16 | 0.67 / 0.48 | 0.07 / 0.15 | +0.05 [-0.03,+0.13] / -0.04 [-0.14,+0.05] | 0.59 / 0.48 |
| | B scorer | -0.06 / -0.09 | 0.52 | 0.24 / 0.34 | -0.13 / -0.23 [-0.49,-0.01] | 0.45 |
| | forked playouts | +0.11 | 0.57 | 0.14 | -0.02 [-0.11,+0.05] | 0.52 |

Cross-fit on the training windows (5 folds by game; prod 359 windows, 70-73 per fold; lead 63 windows, 11-14 per fold): arm B out-of-fold
Spearman prod +0.04 to +0.10 (T 0.25-1), gain -0.06 [-0.13,+0.01]; lead +0.14 [+0.01,+0.26], gain +0.18 [+0.01,+0.35] at T 0.5 (but the held
lead gain of B is negative: the two disagree, so the cross-fit number is not trusted). Learning curve of arm B on the 72 held production windows:
35 / 89 / 179 / 359 training windows -> held gain -0.21 / -0.04 / -0.09 / +0.10 VP (Spearman +0.01 / +0.06 / +0.09 / +0.14): rising, all inside
the noise; lead 6 / 15 / 31 / 63 windows -> -0.05 / -0.16 / -0.24 / -0.24 (no learning). Margin sweep (arm A, held): production +0.027 at margin
0.005, +0.022 at 0.01, +0.015 at 0.02, then negative; Leadership +0.03 / +0.02 at 0.005 / 0.01.

**Gate verdict.** Production: no arm has a Spearman clearly above the rule baseline (target 0.2) and no gain whose interval is above 0: the gate
is NOT passed; per the user's rule the 960-game bench was not run. The second evaluation mode (forked playouts) does not pass either and costs
0.94 s per option (K=6, 2 rounds, rule bots) = about 8 s per window, 30 s per game: not usable as an evaluation. Leadership: the off-the-shelf head
already has Spearman +0.22, the fine-tune does not move it reproducibly (gain +0.05 or -0.04 depending on the fit): not passed either. Windows
needed to see a mean paired gain of 0.2 VP with 80 % power: the per-window SD of the gain is about 0.7 VP (production) so (2.8 x 0.7 / 0.2)^2 =
about **95 held production windows** at K=16 labels (72 here: 0.2 VP is just not detectable); Leadership SD 0.17: 5 windows, but the effects
are smaller than 0.05.

## 6. Whole-game benches (240 seeds 1,000,000-1,000,239, net seat scratch-v3 64/16 against three rule bots v7, same seeds as the reference)

`tools/mcts/choose/bench_cmp.py`; rows in `/root/deploytmp/budget-build/results`. The reference row (scratch-v3, 70.4 %, 9.24 VP at 240 seeds;
71.8 % and 9.30 at 960) is reproduced game by game by the log-only run (`base240`: identical results, d 0.0). Win share with Wilson interval, paired
share difference and paired VP difference with SE, P(improve) with bootstrap interval (computed by `analyze_big.compare`):

| row | win share | paired d share | paired dVP | P(improve) | s/game |
|---|---|---|---|---|---|
| reference + log only | 70.4 % [64.4, 75.8] | 0 | 0 | | 5.9 |
| `prod=budget`, ft3 head, margin 0.01 | 67.5 % [61.3, 73.1] | -2.9 +- 2.8 | -0.07 +- 0.08 | 48.3 [45.0, 51.7] | 5.5 |
| `lead=pay`, ft3 head, margin 0.01 | 72.0 % [66.0, 77.3] | +1.7 +- 3.2 | +0.05 +- 0.09 | 50.8 [47.5, 54.6] | 5.4 |
| both, ft3 | 74.9 % [69.0, 80.0] | +4.6 +- 3.4 | +0.16 +- 0.10 | 52.7 [49.0, 56.5] | 5.4 |
| both, off-the-shelf head, margin 0 | 74.9 % [69.0, 80.0] | +4.6 +- 3.7 | +0.10 +- 0.11 | 52.1 [48.1, 56.1] | 5.8 |

Counters (per game, net seat): production windows 3.5 (3.9 with the chooser: more windows are met later in games that last longer); the budget decision
deviates from the rule bundle in 26 % of the windows with ft3 / margin 0.01 (39 % off-the-shelf, margin 0), budgets chosen peak at b2 (104 of 840 windows),
b4, b8 and b0 (70), with 7 % at "unlimited or above"; Leadership points 5.0 per game, deviation 43 % (ft3) to 79 % (off-the-shelf), tokens chosen: 0 in
315, 1 in 485, 2 in 45, 3 in 88, 4+ in 270 points (the rule bot buys 0 or 1); trade goods at game end 7.9 with `prod=budget` alone, 5.0 with
`lead=pay`, 4.9-5.1 with both (no end-of-game goods were logged for the reference row). **Reading:** both rows with `lead=pay` are +1.7 to +4.6 points
of win share (+0.05 to +0.16 VP) with SE 3.2-3.7: positive point estimates, nothing significant, P(improve) 51-53 %; the off-the-shelf head does as
well as the fine-tuned one, so the effect is probably "buy more tokens and spend the goods hoard" (the token-boost finding), not the head's judgement;
`prod=budget` alone is -0.07 VP and does not help. The user's rule (adopt cheap positive estimates) would point to `lead=pay` (and the pair), a
960-seed confirmation is the next step IF that is wanted; the gate says the choice itself is noise, so a plain "buy up to N tokens when goods
are plentiful" rule would be the simpler thing to bench first. Check: the rule bot in the PRODUCT may buy several tokens (`multi_answer`), in which
case the reference differs; not checked here.

## 7. Not done (and why)

* **Stage 1b (ProdBudget, and LeadPay if production shows signal, as a real tree decision in `search.rs`: `prod=tree`, own seat only, round-deep
  mode, 64-256 simulations at the node, margin rule)** is approved and queued after the Leadership follow-up of section 9; not started. It needs a
  decision-node type whose children are `prod_afterstate` forks of the collapsed bundles (enemy production nodes stay with the rule bot's code),
  uniform prior, and held-window evaluation with the 72 production windows of the gate, then 240 seeds. Caveat from section 5: at 8 options x K=8 the
  label noise (0.6 VP) is above the true differences (0.1-0.3), so a deeper tree helps only if its leaf is a better value than the 1-ply head; the
  2-round playout row is not.
* **Stage 1c (needs vector, need-driven candidates, their oracle labels) was CANCELLED by the user on 2026-11-12 ("Lets scratch 1c").** It is not built and
  not planned.
* Arm B as two tree kinds of the net's policy head; the 1,500-window data target; `no_support_trade`; the 960-seed benches.

## 8. Files

Rust: `crates/ti4-mcts/src/choose.rs` (options, afterstates, features, `Chooser`, `playout_value`), `prodplan.rs` (`ProdAgent::with_chooser`, `lead_override`,
end-of-game counters), `seats.rs` (keys `prod=budget`, `lead=pay`, `pnet`, `lnet`, `pmargin`, `lmargin`, `pvp`, `lvp`, `prodw`, `leadw`, `po`, `phor`),
`eval.rs` (`NetEvaluator::seat_value`), `bin/chooseoracle.rs`. Python: `tools/mcts/choose/{labels,gate,finetune,scorer,arms,eval_held,margins,run_gate,bench_cmp}.py`.
Scripts and data: `/root/deploytmp/budget-build/{dump.sh,dump_genr.sh,genr_run.sh,bench.sh,dump2,dump3,dumpr2,genr-out,ft3,results}`.

## 9. Leadership follow-up: knob-on rows, 960 seeds, plain rules, the product bot (2026-11-12)

**Support for the Throne exchanges are now OFF in every new row** (`--no-support-trade` of `mcts_tables`: the `no_support_trade` rule-bot knob of
`core-mcts-greedy-1` / `te-redo-1`, taken as the three rule-bot hunks + `Position::support_vp` + the flag; BOT_VERSION unchanged; `support_vp` is in
every result line and is 0 for all seats in these rows). Net seat scratch-v3 64/16, seats 24 seatings x 4 places, three rule bots v7, seeds
1,000,000-1,000,959 (240-seed rows use the first 240; the reference for a row is the knob-on reference row, paired by seed).

| row (knob ON unless marked) | seeds | win share [Wilson] | paired share d (SE) | VP | paired dVP (SE) | P(improve) [boot] | s/game |
|---|---|---|---|---|---|---|---|
| reference (scratch-v3) | 960 | **55.7 %** | | 8.54 | | | 6.7 |
| `lead=pay`, off-the-shelf head, margin 0 | 960 | 61.4 % [58.2, 64.4] | **+5.6 (1.9)** | 8.69 | +0.15 (0.07) | 52.9 % [50.6, 55.1] | 7.0 |
| `prod=budget` + `lead=pay`, off-the-shelf, margin 0 | 960 | 58.0 % [54.9, 61.1] | +2.3 (2.0) | 8.58 | +0.04 (0.08) | 51.2 % [48.8, 53.5] | 7.3 |
| `lead=product` (the product bot's token count) | 240 | 56.2 % [49.9, 62.4] | +0.8 (4.0) | 8.58 | +0.18 (0.16) | 52.7 % [47.5, 57.7] | 7.3 |
| plain: up to 2 tokens, keep 0 influence | 240 | 52.5 % | -2.9 (4.2) | 8.45 | +0.05 (0.17) | 50.4 % | 7.1 |
| plain: up to 3, keep 0 | 240 | 53.3 % | -2.1 (3.9) | 8.34 | -0.06 (0.16) | 48.8 % | 6.9 |
| plain: all affordable, keep 0 | 240 | 50.0 % | -5.4 (4.1) | 8.25 | -0.15 (0.17) | 47.5 % | 6.9 |
| plain: up to 2, keep 3 | 240 | 52.1 % | -3.3 (4.0) | 8.41 | +0.01 (0.15) | 50.8 % | 6.7 |
| plain: all affordable, keep 3 | 240 | 54.6 % | -0.8 (3.9) | 8.38 | -0.03 (0.15) | 50.2 % | 6.6 |
| `prod_tg_pay` (goods before planets from round 3) | 240 | 52.9 % [46.6, 59.1] | -2.5 (3.5) | 8.23 | -0.17 (0.13) | 46.9 % | 6.2 |
| *labelled comparison, trades ALLOWED:* reference | 960 | 71.7 % | | 9.30 | | | 7.7 |
| *trades allowed:* `lead=pay` off-the-shelf | 960 | 75.9 % [73.1, 78.5] | +4.2 (1.7) | 9.37 | +0.08 (0.05) | 51.5 % [49.5, 53.3] | 5.6 |

* **The Support trades were worth about 16 points of win share to the net seat** (71.8 % with trades, 55.7 % without; VP 9.30 vs 8.54).
* `lead=pay` keeps its gain with the knob on: +5.6 +- 1.9 points (about 3 SE), +0.15 VP. Tokens bought per game 16.9 (by round R1..R9: 0.4, 0.9, 3.0,
  3.2, 3.6, 3.2, 1.9, 0.6, 0.2), the chooser deviates from the rule bot's 0-or-1 buy at 81 % of 5.4 Leadership points per game, trade goods left at game end
  3.8. By faction (share / VP vs reference): Xxcha +15.4 / +0.59 (58.8 vs 43.3 %), Sol +3.8 / +0.03, Letnev +2.5 / -0.01, Jol-Nar +0.8 / -0.02.
  With `prod=budget` added the gain shrinks (Xxcha +7.1, others about 0): the off-the-shelf head's production choices cost what the tokens gained
  (it deviates in 40 % of 5.0 windows per game).
* **The product's bot buys several tokens** (`ti4_rule_bot::multi_answer` via `answer_text`: tokens while tactic + strategy pools are below
  `enough_tokens` and nothing is saved; the harness's one-atom answer buys 0 or 1). The row `lead=product` plays the product's count at every
  purchase question: 13.2 tokens per game, +0.8 +- 4.0 points, +0.18 VP: the same size of VP gain as `lead=pay` (+0.15). So most of `lead=pay`'s gain is
  the harness reference undercounting what the PRODUCT bot already does; against the product reference the benefit of `lead=pay` is probably
  small (not measured at 960 seeds: `lead=pay` vs `lead=product` paired is the row to run next).
* The plain rules ("up to N tokens when affordable, keeping 0 or 3 influence") do NOT reproduce the gain (-5.4 to +0.8 points, -0.15 to +0.05 VP; they
  buy only 3.6-7.8 tokens per game because the purchase question is reached less often than the chooser's), and `prod_tg_pay` is negative
  (-0.17 VP). The head's tokens come at points where the rule bot says no, and the product count does the same at more points; a plain rule is not it.
* Check the claim "tokens, not the head": off-the-shelf and fine-tuned heads gave the same result at 240 seeds (section 6).

Not done in this lane (stay queued after the above): **stage 1b** (ProdBudget as a real tree decision, own seat only, round-deep, 64-256 simulations) with
**candidate generator V2** (random utility weights around the rule bot's worth table and the faction plan plus the corner bundles, local mutations
of the rule bundle, farthest-point selection over unit-count vectors for training data; a small set at play time; held-window gain against 8/16/24
candidates; distance statistics and per-source oracle headroom). **Stage 1c was cancelled** by the user.

## 10. `lead=product` at 960 seeds and the paired comparison (knob ON)

| row | win share | paired share d vs reference (SE) | VP | dVP (SE) | P(improve) | tokens / game |
|---|---|---|---|---|---|---|
| reference | 55.7 % | | 8.54 | | | |
| `lead=product` (the product bot's count) | 62.1 % [59.0, 65.1] | **+6.4 (1.9)** | 8.76 | **+0.22 (0.07)** | 54.5 % [52.2, 56.7] | 12.6 |
| `lead=pay` (off-the-shelf head) | 61.4 % [58.2, 64.4] | +5.6 (1.9) | 8.69 | +0.15 (0.07) | 52.9 % | 16.9 |
| `lead=pay` vs `lead=product`, paired | | **-0.7 (1.8)** | | **-0.07 (0.07)** | 49.1 % [46.8, 51.2] | |

Tokens by round R1..R9, product: 0.3 / 0.8 / 2.7 / 2.5 / 2.5 / 2.2 / 1.1 / 0.5 / 0.1; pay: 0.4 / 0.9 / 3.0 / 3.2 / 3.6 / 3.2 / 1.9 / 0.6 / 0.2.
By faction, `lead=product` vs reference (share / VP): Xxcha +11.7 / +0.60, Jol-Nar +5.8 / +0.20, Letnev +4.6 / +0.09, Sol +3.3 / -0.03
(`lead=pay`: Xxcha +15.4 / +0.59, Sol +3.8, Letnev +2.5, Jol-Nar +0.8); pay vs product by faction: Xxcha +3.8, Sol +0.4, Letnev -2.1, Jol-Nar -5.0.

**Verdict:** the `lead=pay` gain is the number of tokens, not the head: the product bot's count (`multi_answer`) gives the same or slightly more
(+6.4 vs +5.6 points, +0.22 vs +0.15 VP), and `lead=pay` is not better than it (-0.7 +- 1.8 points, -0.07 VP, P 49 %). The head adds nothing over the rule
bot's own several-token rule. Buying more tokens than the harness's 0-or-1 is worth about +6 points of win share against three rule bots.

**Which bots buy how many (branch `core-mcts-alpha-2`, read only).** The server's decider returns ONE option per question
(`ti4_server::session::random_bot`: `MctsDecider::answer` -> `ti4_mcts_bot::MctsSeat::decide` returns an index; the non-tree questions are answered by the
shadow's `RuleBotAgent`, the harness path; then `RandomBotDecider::answer_with` -> `ti4_rule_bot::choose`, again one option) and the `smart` bot seats use
the same one-option `choose`. `ti4_rule_bot::answer_text` / `multi_answer` (the several-token count) have NO caller outside tests; only a human's UI sends a
`buy:N+...` multi-pick text (`multiask.rs`). So the MCTS seats and the smart bot seats on the server buy 0 or 1 token per Leadership point (an atom alone
means "min.max(1) tokens", the harness path); nobody on the server uses the product bot's count. The harness reference is therefore right for the
server bots, and wiring `multi_answer` into the bot's answer path (or a Leadership rule like it) is worth about +6 points of win share and +0.2 VP for
both the smart and the MCTS seats, with no net needed.
