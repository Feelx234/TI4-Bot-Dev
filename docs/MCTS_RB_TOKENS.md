# Rule-bot Leadership token purchases (bot v9): why so few, knobs, bench

Branch `core-mcts-rb-tokens-1` (off `core-mcts-diversity-1`), 2026-11-17. Question (Felix): "why would we buy less than three from the
primary? that is a big bug". Human baseline: about 5-6 tokens per player per round, about 10 per round at the table from Leadership.
`docs/STUDY_VP_PACE.md` (cherry-picked here with its `vp_pace` replay tool): rule-bot primary windows buy 0/1/2+ tokens in 44/25/31 %,
secondary windows 2+ in 60 %.

## What the code does

The bench rule bots (`--rule-leadership-multi`, the S2 flags) answer the one Leadership purchase question with
`ti4_rule_bot::multi_answer` -> `purchase_count` (`crates/ti4-rule-bot/src/lib.rs`); the net seat's `lead=product` uses the same count.
Without the knob (`leadership_multi` is off in every bot version, so the server's bot) the seat answers one atom = 0 or 1 token.
`purchase_count` decides token by token, with the pools and the influence the earlier tokens leave:

1. **Pool cap**: buys while tactic + strategy pools < `enough_tokens` (7). Fleet tokens do not count (a token goes to fleet first while
   the fleet pool is below `fleet_wanted`, so such a token does not raise the pools).
2. **Mecatol reserve**: while the custodians stand and the seat has units in or next to Mecatol Rex's system or ships that can move
   there, every token must leave 6 influence spendable.
3. **Saving** (round 1 only): a Cruiser II research plan, a transport plan with a home build still to come, or another seat's Warfare
   secondary still to come.
4. `min` / `max`: the ask's `[min, max]` (primary 0..influence/3, secondary 1..influence/3); `multi_answer` lowers the count until the
   influence pays it, never below `min`. The secondary's yes/no (the follower window) uses the same rule for one token.

**Why the primary buys fewer than the secondary (and than a human).** Two effects, and the bench below says which one dominates:
* The purchase opens after the primary's three free tokens are placed, so they count toward the cap of 7 (a secondary in the same
  position can buy three more). Lifting the cap moves the primary mean from 1.28 to about 1.55 tokens: real but small.
* **Influence, mostly.** Of the rule-bot primary windows that buy nothing, about 75 % are in rounds 1-2 (default: 370 of 423 round-1
  primaries, 228 of 340 round-2 ones). Round-1 home systems hold 1-5 influence (e.g. 4/5/2/1 in seed 1,000,000), so a round-1 primary
  can pay for at most one token whatever the rule, and round 2 is not much better. With the cap gone and no Mecatol reserve
  (`nores`) the primary still buys nothing in 43 % of windows; with three forced whenever affordable (`min3`) still 38 %. From round 3 on
  80 % of rule-bot primaries buy 1+.
* The Mecatol reserve (6 influence while Mecatol Rex is in reach) costs almost nothing on top of the cap: `nores` (no cap, no
  reserve) buys 1.96 tokens per rule bot per round, `all` (no cap, fixed reserve) 1.93, `et14` 1.94.

**Bugs checked.**
* Pool counting: correct (tactic + strategy, the tokens already gained included; fleet tokens excluded by design). Not a bug; the
  free tokens counting toward the cap is a policy choice and explains only part of the low primary count (see above).
* `saving` fires only in round 1 (`transport_plan` and `cruiser_plan` return nothing after round 1): not too often.
* Primary vs secondary: same rule, only the start pools differ (see above); `min`/`max` handled correctly (the secondary's first token is
  kept even when the rule says no; the count only drops to what the influence pays).
* **Mecatol reserve (real defect, fixed behind a knob):** the reserve is kept even when the seat could not pay the custodians this round
  anyway (less than 6 influence before buying), or has Blood Ties (Winnu). Influence spent now is ready again next round, so keeping
  it back buys nothing. Fixed as `lead_reserve_fix` (off in every version, so v9 games stay identical).
* Engine note (not changed): the purchase `max` is influence / 3 with no cap at the 16-token supply; a seat with 60+ influence may be
  offered 20+ tokens. Answer-log replays of a large purchase set (6+ tokens with many trade goods or planets) can fail
  (`answers(1 << 20)` does not enumerate it): 2-20 games per arm below; the games themselves play fine.

## Knobs (staged; `crates/ti4-rule-bot/src/tuning.rs`, `--bot-set key=value`)

| key | default (every version) | meaning |
|---|---|---|
| `enough_tokens` | 7 | tactic + strategy pools from which no token is bought |
| `lead_min_buy` | 0 | tokens always bought while the influence pays, ignoring the cap, saving and the reserve |
| `lead_mecatol_reserve` | 6 | influence kept while Mecatol Rex is in reach |
| `lead_saving` | true | the round-1 saving rule |
| `lead_reserve_fix` | false | the reserve only while it could still pay the custodians (influence >= reserve, no Blood Ties) |

`BOT_VERSION` / `MAX_BOT_VERSION` unchanged, bot v9 unchanged (test `leadership_purchase_knobs_are_off_in_every_version`; the knob
effect: `the_purchase_knobs_move_the_count_and_the_defaults_keep_it`). `--bot-set` is global: the rule seats, the net seat's
`lead=product` count and the forks' opponent model all follow it (as a shipped v10 would).

## Bench (480 seeds per arm)

W5f 64/16 net seat (`lead=product`, own_split ON = the current default; all arms on this branch's binary, so matched) vs 3 rule bots v9, S2
flags (`--rule-leadership-multi --no-support-trade`, te cards, leaders and heuristics of v9), seeds 1,000,000-1,000,479 with the b960
places; `--bot-set` per arm (global, see above). Script `tools/mcts/rbtokens/bench.py <arm> <workers>`; answer logs replayed with
`vp_pace`, table `tools/mcts/rbtokens/summary.py default et10 et14 all nores min3`. Data `/root/deploytmp/rbtokens/` (result lines,
answer logs, pace lines; 99 MB). 1 worker per arm (`nores`, `min3`: 2), nice 10, box loaded by other jobs: seconds per game is wall time per game per worker.
RB = per rule bot, rounds 1-5, mean over seat-rounds alive; tokens bought = Leadership purchases (primary past its free 3, plus
secondaries); income = every token gained (status, Leadership incl. free, other). Planets = at the start of the action phase. Net deltas
paired by seed vs `default` (mean +- SE). 2-20 games per arm do not replay from the answer log (a large purchase set is not
enumerated by `answers(1 << 20)`); they are missing from the token/action/planet columns only.

Arms: `et10` / `et14` = `enough_tokens` 10 / 14; `all` = "as many as influence allows minus reserve": `enough_tokens=16` (the token
supply) + `lead_reserve_fix`; `nores` = `enough_tokens=16,lead_mecatol_reserve=0`; `min3` = `lead_min_buy=3`.

| arm | games | rounds | s/game | RB lead tokens bought /r | RB token income /r | RB actions /r | RB VP/round | RB planets r2/r3/r4/r5 | net win % | net VP | d win (pts) | d VP | d margin |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| default | 480 | 6.82 | 4.9 | 1.71 | 4.69 | 5.47 | 0.86 | 5.3/7.1/7.6/7.8 | 75.8 | 9.33 |  |  |  |
| et10 | 480 | 6.87 | 5.1 | 1.88 | 4.86 | 5.44 | 0.86 | 5.3/7.1/7.6/7.8 | 77.9 | 9.40 | +2.08 +- 2.39 | +0.08 +- 0.08 | +0.12 +- 0.14 |
| et14 | 480 | 6.91 | 5.1 | 1.94 | 4.92 | 5.40 | 0.86 | 5.3/7.1/7.6/7.8 | 77.3 | 9.39 | +1.46 +- 2.33 | +0.06 +- 0.08 | +0.13 +- 0.14 |
| all | 480 | 6.90 | 5.0 | 1.93 | 4.90 | 5.38 | 0.85 | 5.3/7.1/7.6/7.8 | 77.3 | 9.28 | +1.46 +- 2.49 | -0.04 +- 0.09 | -0.01 +- 0.16 |
| nores | 480 | 6.86 | 5.0 | 1.96 | 4.91 | 5.38 | 0.86 | 5.3/7.1/7.6/7.8 | 75.8 | 9.23 | +0.00 +- 2.54 | -0.10 +- 0.09 | -0.06 +- 0.17 |
| min3 | 480 | 6.80 | 4.9 | 1.83 | 4.81 | 5.41 | 0.86 | 5.3/7.0/7.6/7.8 | 77.5 | 9.26 | +1.67 +- 2.45 | -0.07 +- 0.09 | -0.04 +- 0.17 |

```
rule-bot Leadership windows, rounds 1-5 (primary: tokens bought past the free 3; secondary: windows with a purchase):
  default: primary mean 1.28 (0: 47%, 3+: 24%, n=1740); secondary mean 2.95 (3+: 53%, n=3407)
  et10: primary mean 1.53 (0: 46%, 3+: 28%, n=1723); secondary mean 3.17 (3+: 56%, n=3384)
  et14: primary mean 1.59 (0: 45%, 3+: 29%, n=1681); secondary mean 3.26 (3+: 57%, n=3289)
  all: primary mean 1.57 (0: 43%, 3+: 28%, n=1697); secondary mean 3.09 (3+: 53%, n=3502)
  nores: primary mean 1.57 (0: 43%, 3+: 27%, n=1682); secondary mean 3.10 (3+: 54%, n=3536)
  min3: primary mean 1.47 (0: 38%, 3+: 29%, n=1754); secondary mean 2.78 (3+: 52%, n=3772)

rounds distribution (share of games ending in round 4/5/6/7/8+):
  default: 0% / 6% / 32% / 42% / 21%
  et10: 0% / 6% / 30% / 40% / 24%
  et14: 0% / 6% / 29% / 41% / 25%
  all: 0% / 6% / 29% / 38% / 26%
  nores: 0% / 7% / 29% / 42% / 23%
  min3: 0% / 6% / 31% / 44% / 19%
```

Consistency: STUDY_VP_PACE measured 6.87 rounds and about 5.5 rule-bot actions per round; the default row (6.82, 5.47) agrees.
Rule-bot VP per round here is final VP / rounds played (0.86).

## Verdict

* More tokens per purchase do not make the table faster or more human-like. The best arm buys about 0.25 more tokens per rule bot
  per round (1.71 -> 1.96), token income goes 4.69 -> 4.91 (human ~5-6), and rounds, rule-bot VP per round (0.86), actions per round
  (5.4-5.5) and planets by round do not move (rounds 6.82 -> 6.80-6.91, all within noise; if anything the extra influence spent on
  tokens makes games marginally longer).
* The net seat's win share does not drop (all deltas within +-2.5 points, VP within +-0.1): the rule bots are not stronger with
  more tokens. Expected "stronger table" effect: not seen.
* Why: the rule bots are influence-bound, not rule-bound, in the rounds where tokens would matter (1-2), and they already pass with
  tactic tokens left in 28 % of passes (STUDY_VP_PACE); the pace gap is in what they do with their actions (objective play, planet
  growth), not in the token supply.
* Recommendation: **do not ship a v10 for this.** Keep the knobs staged (they cost nothing; defaults = v9). `lead_reserve_fix` is a
  correct fix of a pointless reserve but has no measurable effect; it can ride along with the next real version step.

