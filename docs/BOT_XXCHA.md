# Rule bot: the Xxcha abilities (staging bot version 7)

User decision 2026-11-08: an audit of 480 4p LTP games (rule bots; sol, letnev, xxcha, jolnar in all 24 seatings) found that
the rule bot had no rule for three Xxcha abilities, so the uniform random pick decided them, and the MCTS agents delegate the
same asks to the rule bot. The fixes are knobs, **on in the staging version 7 only** (`tuning::v7`). The shipped bot
(`BOT_VERSION` = `MAX_BOT_VERSION` = 6) is unchanged, and the browser host refuses version 7.

How to select it:

* self-play harness: `bot_version=7` (matrix `bot` key, as for the other versions);
* MCTS lab binaries (`mcts_eval`, `mcts_dataset`, `mcts_census`, `mcts_shards`, `mcts_encode_bench`) and the probe below:
  `--bot-version 7` (default: the shipped version). `mcts_eval` writes `rule_bot_version` into its report.

The rule bot's benchmark and the imitation data change with the version: an MCTS comparison or data set must name the
rule bot version it used.

## Knobs (all `false` in versions 1 to 6)

| knob | rule |
| --- | --- |
| `xxcha_peace_accords` | Peace Accords (`peace_accords_annex`): never declines; the planet with the highest `planet_worth_for` (+0.25 for a technology specialty), ties to the first offered. |
| `xxcha_quash` | Quash (`quash`): declined unless `agenda_vote::forecast_value` (outcome odds with the seat's own votes behind its best outcome, times each outcome's value; 1 VP = 10) is at most `-quash_threshold` (8) with a token left after paying, or at most `-quash_last_threshold` (30) when the last token would go. No memory: a second use in one phase needs a second agenda that bad. |
| `xxcha_agent_rule` | Ggrocuto Rinn: while none of the seat's own planets is exhausted, the action menu is answered without the agent (also the random fallback), so no rival planet is ever readied; the ready question without an own planet readies the poorest; the infantry removal never takes the seat's own infantry (user ruling 2026-11-08) and would take a rival's only. |
| `xxcha_commander` | Elder Qanoj (unlock: planets with 12 influence controlled; ability: +1 vote per planet exhausted to vote): an Xxcha seat values a planet `commander_influence_weight` (0.5) more per influence while it is locked, and `commander_vote_worth` (0.5) more once unlocked (`planet_worth_for`: invasion targets and so activation, Peace Accords). |

Not done: "ready a planet right before a large spend" (no cheap hook); legendary-planet weighting for Peace Accords.

## Measurement (2026-11-08)

`crates/ti4-mcts-lab/examples/xxcha_probe.rs` plays seeds 1..480 (all 24 seatings, 20 each) with four rule bots of the
chosen version; `tools/rulebot/xxcha/analyze.py OLD NEW` pairs the seeds. Data: `/root/rulebot-results/xxcha-v7/`.
Version 6 of this branch replays the audit's games pick for pick (48 of 48 seeds checked).

| | v6 (shipped) | v7 (staging) |
| --- | --- | --- |
| Peace Accords decline rate | 0.288 | 0.000 |
| Quash uses per game | 2.94 (93% empty the pool; 72 phases with two uses) | 0.006 (3 uses, none empties the pool, no phase twice) |
| Rival planets readied by Ggrocuto Rinn | 549 (1.14 per game) | 0 |
| Own infantry removed | 0 | 0 |
| Elder Qanoj unlocked | 88.7% of games, mean round 2.31 | 95.4%, mean round 2.08 |
| Xxcha win share / mean VP | 0.101 / 6.12 | 0.108 / 6.53 |

Paired deltas (v7 - v6, 95% normal intervals over the 480 games): Xxcha VP +0.41 [+0.17, +0.65], win share +0.007
[-0.030, +0.044] (not significant); jolnar VP +0.17 [-0.09, +0.43], letnev +0.11 [-0.15, +0.37], sol +0.05 [-0.18, +0.28];
their win shares within +-0.01 (intervals +-0.05). Every game differs from its pair (the random streams diverge at the
first changed answer), so the intervals are close to unpaired ones.

## Rules check: the infantry removal (engine NOT changed here)

Card text (`leaders.json`, `xxchaagent`): "Exhaust this card to ready any planet; if that planet is in a system that is
adjacent to a planet you control, you may remove 1 infantry from that planet and return it to its reinforcements." The
text names no owner; user ruling 2026-11-08: a rival's infantry may be removed. Both engines only offer the removal when
the Xxcha player's OWN infantry is on the planet and only remove their own (core `rules/leader_windows.rs`
`XxchaAgent::offers_removal` / `finish`, `u.owner() == self.who`; string `leaders.rs` `xxcha_agent_string`,
`unit.owner == *player`). The fix changes the questions of recorded games (a removal offered where none was), so on the
core it belongs behind a new `RULES_VERSION` (37), with the string recorded as a known string bug; that bump was not made
(it needs the user's go). Until then the bot's removal answer is always `keep`.
