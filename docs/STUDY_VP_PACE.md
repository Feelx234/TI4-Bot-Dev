# Study: VP pace, command tokens and influence (why our games last ~6.9 rounds)

Date 2026-11-17, branch `study-vp-pace-1` (off `core-mcts-diversity-1`). Read-only study: no bench games were played, only recorded
games were replayed.

**Question (Felix).** Human games end in round 5-6. Human pace: 6-8 combined VP after round 2, then about 8 combined VP per round
(every player scores one public objective per round, a secret every other round, and the Imperial holder scores the Imperial point
plus one more public). Our games (W5f net seat against 3 rule bots, 4p Learn-to-Play PoK map, te cards) last 6.8 rounds. Where do
the missing VP go: which source, which seat, which behaviour? Added during the study: the command-token economy per round, and the
dynamic influence/resource economy. The static map (board totals, influence-heavy planets, what each home can reach) is covered in
`docs/STUDY_MAP_ECONOMY.md` (branch `study-map-economy-1`) and is not repeated here.

## Data and method

- **The result lines have no VP sources.** `vp_end`, `vp_t` and `counts[0].by_kind` (net seat only) give totals but not the source.
  So 150 recorded games were replayed from their answer logs, with no agent, using the new read-only tool
  `crates/ti4-mcts/src/bin/vp_pace.rs`. The tool reads the core's victory-point ledger (`ledger.vp`, each row has a reason), the
  objectives the engine's own `Seen::scoreable_publics` / `scoreable_secrets` finds at the first status-phase question, the
  strategy-card holders, Mecatol control, every change in the three token pools (labelled with the question answered just before
  it), passes, and each seat's planets (ready/exhausted influence and resources) at the start and end of the action phase and at the
  end of the agenda phase.
- **Sample.**
  - 100 games from `/root/deploytmp/diversity/v5c/answers.jsonl`: W5f at sims 64/16 against 3 rule bots, rules version 36.
  - 50 games from `/root/deploytmp/u256gen/answers.jsonl`: W5f at 256/64 against 3 rule bots, rules version 37 (the u256 setting).
  - All 150 replay to their logged end fingerprint. 2 other v5c games did not replay and were skipped.
  - Mean length is 6.87 / 6.88 rounds, against 6.82 for b960-w5f-off and 6.68 for the u256 sweep. The two halves give the same
    picture (per-sample combined VP per round: 0.55 / 3.20 / 5.07 / 5.30 / 5.44 for 64/16, and 0.50 / 3.08 / 5.26 / 5.08 / 5.14 for
    256/64), so the tables below pool them.
- **Caveats.**
  - The net seat in the v5c games is the generator spec (gumbel=1, waste), not the b960 bench spec (gumbel=0).
  - Answer logs do not record the rule-bot version.
  - 1 core at nice 10. The replay took about 40 s.
- **Reproduce.**
  ```
  cargo build --profile gate -p ti4-mcts --bin vp_pace
  vp_pace --answers /root/deploytmp/diversity/v5c/answers.jsonl --net reach-w5f --sims 64/16 --max 100 > w5f64.jsonl
  vp_pace --answers /root/deploytmp/u256gen/answers.jsonl --net reach-w5f --sims 256/64 --max 50 > u256.jsonl
  python3 tools/mcts/study/vp_pace_report.py w5f64.jsonl u256.jsonl
  ```

### Correction: the pace is one round slower than stated

`vp_end[i]` is the score at the end of round i+1, and index 0 is round 1. The b960 / u256 means by index are 0.57, 3.92, 8.99,
14.34, 19.70, 24.12. The ledger replay agrees: cumulative combined VP after rounds 1..6 is 0.55, 3.75, 8.82, 14.12, 19.32 and 24.13.
So the "4.0, 9.0, 14.3, 19.7, 24.1 after rounds 1..5" in the question are the values **after rounds 2..6**. In particular:

- **After round 2 we have about 3.8 combined VP, not 9.** The human figure is 6-8, so we are already 3-4 VP behind after round 2.
  Rounds 1-2 average 1.85 combined VP per round.
- **From round 3 on we gain about 5.2-5.3 per round**, against the human 8.

## (1) VP per round by source vs the human heuristic

Full rounds 3-6 only, i.e. rounds after which the game continued (532 game-rounds). VP per seat per round. "Rule" is the mean over
the 3 rule bots.

| source | human heuristic per player | net seat | rule bot | combined (4 seats) | human combined | gap combined |
|---|---|---|---|---|---|---|
| public objectives in the status phase (VP; I and II) | 1.0 | 0.78 (0.58 I + 0.20 II) | 0.57 (0.50 I + 0.07 II) | 2.47 | 4.0 | **-1.53** |
| (number of publics scored in the status phase) | 1.0 | 0.68 | 0.53 | 2.28 | 4.0 | -1.72 |
| Imperial primary: the extra public | (1 per round at the table) | 0.27 | 0.18 | 0.82 | 1.0 | -0.18 |
| Imperial point (Mecatol) | (1 per round at the table) | 0.23 | 0.04 | 0.35 | 1.0 | **-0.65** |
| secret objectives | 0.5 | 0.27 | 0.36 | 1.34 | 2.0 | **-0.66** |
| other (custodians, agendas, relics, Support) | 0 | 0.09 | 0.06 | 0.26 | 0 | +0.26 |
| **total** | 2.0 | **1.64** | **1.21** | **5.24** | **8.0** | **-2.76** |

Rounds 1-2 together (combined per round): 0.65 publics, 0.14 Imperial extra public, 0.44 secrets, 0.12 Imperial point, 0.50 other
(mostly custodians), 1.85 in total. Per round the table is in the appendix ("VP per seat per round by source"). The net seat scores
about 0.35-0.7 VP per round more than one rule bot from round 3 on. That is about 15% of the gap. **Most of the gap is the three rule
bots.**

## (2) Where the missing ~2.8 VP per round go

1. **Status-phase publics, -1.5 VP per round (more than half the gap): the rule bots cannot meet the objectives.**
   - **Scoring itself is not the problem.** Every seat that has a scoreable public in the status phase scores one (the "any
     scoreable" and "scored" columns in the appendix are equal).
   - **There are enough objectives revealed.** Four stage I objectives are open in round 3 and five from round 4, and a rule bot
     has scored only about 2 of them by round 4.
   - **But a rule bot has nothing scoreable in 41-47% of status phases from round 3 on.** The net seat has nothing in 22-33%.
   - **Rule bots stop expanding after round 3.** Their planet count is 6.9, 7.4, 7.7, 7.9 in rounds 3-6, while the net seat's is
     7.4, 9.1, 10.6, 11.3. Their share of the influence the four seats control falls from 25% to 22%.
   - **Many stage I objectives depend on board position**, and the rule bots rarely meet them (share of rule-bot status phases,
     rounds 3+, in which the objective was already scored):

     | objective | rule bots: already scored |
     |---|---|
     | Raise a Fleet | 0.18 |
     | Explore Deep Space | 0.12 |
     | Negotiate Trade Routes | 0.17 |
     | Develop Weaponry | 0.21 |
     | Discover Lost Outposts | 0.23 |
     | Intimidate Council | 0.25 |
     | Found Research Outposts | 0.28 |
     | Corner the Market | 0.28 |
   - **The spend objectives are not the bottleneck.** Erect a Monument is already scored in 0.55 of rule-bot status phases and
     Sway the Council in 0.55.
   - **Stage II is almost out of reach for the rule bots** (scoreable in 0.05-0.15 of their status phases).
   - **Stage II only appears in round 5.** Five stage I objectives are revealed by round 4, so the first stage II comes in round
     5's status phase. That is normal, but in a 7-round game the 2-VP objectives arrive late for everyone.
2. **Imperial point, -0.65 VP per round: the rule bots take Imperial without holding Mecatol.**
   - In rounds 2-6 a rule bot holds Imperial in 487 of 723 rounds (67%).
   - When a rule bot holds Imperial, it controls Mecatol only 20% of the time. In 74% of those rounds another seat holds Mecatol,
     usually the net seat: the net controls Mecatol in 58% of rounds 3-6, the rule bots in 41%.
   - When the net seat holds Imperial it is on Mecatol 60% of the time.
   - The primary is used every round, and its extra public (0.82 per round) mostly works. What is missing is the point.
3. **Secrets, -0.66 VP per round.**
   - Each seat holds about 2 secrets, but only 0.2-0.3 are scoreable at a status phase, and all of those are scored.
   - Secrets come in at 0.36 per rule bot per round and 0.27 for the net seat, against 0.5 in the human heuristic.
   - As with the publics, the cause is board position, not the scoring decision.
4. **Imperial extra public, -0.18; other sources, +0.26.** Both are minor.

**Summary.** The gap from round 3 on is mostly the rule bots' lack of objective-directed play:

| cause | VP per round |
|---|---|
| rule bots not meeting stage I publics | -1.5 |
| Imperial point lost because the rule bot that picks Imperial does not hold Mecatol | -0.65 |
| secrets | -0.66 |

The same lack of objective play explains the slow rounds 1-2 (0.65 publics per round at the table instead of about 3). Rule bots
hold Mecatol, score secrets and score what is scoreable. They do not run out of scoreable objectives because too few are revealed:
they stop meeting the requirements.

## Command-token economy

Felix's baseline: 2 tokens per player per round from the status phase (+1 for Sol), plus about 10 per round at the table from
Leadership. That is about 5 tokens per player per round; humans play with about 6. Measured, rounds 3-5, per seat per round (full
tables in the appendix):

| | net seat | rule bot | baseline |
|---|---|---|---|
| status-phase gain | 2.26-2.30 (1.9 in round 5: some games end before the status phase) | 2.11-2.15 | 2 (+1 Sol) |
| Leadership primary, free tokens (only one seat a round) | 0.68-1.10 | 0.63-0.77 | 0.75 mean |
| Leadership tokens bought, primary + secondary | 2.2-2.9 | 1.8-2.3 | ~1.75 (10 per table minus 3 free, over 4 seats) |
| Warfare / other | ~0.05 | ~0.05 | - |
| **income total** | **5.25-6.16** | **4.79-5.05** | **5 (6 for humans)** |
| tactic tokens spent (activations) | 3.0-3.75 | 2.5-2.65 | |
| strategic tokens spent (secondaries) | 1.5-1.8 | 1.8-2.1 | |
| actions per round (non-pass) | 8.8-9.8 | 5.5-5.6 | |
| tokens at the start of the action phase (T/F/S) | ~2.1/3.1/1.5 | ~2.0/3.3/1.5 | |
| tokens left at the pass (T/F/S) | ~0.5-0.8 / 3.4 / 1.2-1.5 | ~0.7-1.0 / 3.5 / 0.6-0.9 | |

**Passes.** Rule bots pass after about 5.5 actions. In rounds 3+:

| | net seat | rule bots |
|---|---|---|
| passes with 0 tactic tokens left | 69% | 53% |
| passes with 0 tactic and 0 strategic tokens | 28% | 40% |
| passes with 2 or more tactic tokens left | 19% | 28% |
| last to pass | 46% | 17% |

Order of passing in rounds 3+:

| | 1st | 2nd | 3rd | 4th |
|---|---|---|---|---|
| net seat | 91 | 103 | 163 | 312 |
| rule bots | 583 | 564 | 504 | 355 |

**Leadership purchases (current rule bot / lead=product net).** `docs/MCTS_BUDGET_STUDY.md` found the rule bot buying at most one
token per Leadership window. That no longer holds:

- **Rule-bot primary windows (693):** bought 0 in 307 (44%), 1 in 171 (25%), 2 or more in 215 (31%; up to 7).
- **Rule-bot secondary windows (1,450):** bought 1 in 574 (40%), 2 or more in 876 (60%; up to 9).
- **Net seat:** primary bought 0 in 85 of 255 windows, 2 or more in 119. Secondary bought 2 or more in 320 of 439.
- **Influence cost.** A rule bot buys about 2.1 tokens per round, about 6.5 influence at 3 influence per token. That is half of the
  12.8 influence it owns.

**Verdict on tokens.** Token income matches the baseline: rule bots get about 5, the net seat 5.3-6.2. The token supply does not end
the rounds early. The rule bots spend about 40% of their token outflow on strategic-card secondaries (1.8-2.1 per round) and make
only about 2.5 tactical activations per round. About half their passes are forced by an empty tactic pool, but 28% come with 2 or more
tactic tokens left. The net seat takes nearly twice as many actions (about 9.5) and usually passes last, but scores only about 0.4 VP
per round more than a rule bot. **The action count does not explain the gap; what the actions are aimed at does.** Fewer secondaries
and more activations aimed at objectives could help the rule bots expand (see hypothesis 1).

## Influence and resources (dynamic; the static map: docs/STUDY_MAP_ECONOMY.md)

Per seat (appendix table "Influence / resources per seat per round"). All planets are ready at the first action-phase question: the
agenda phase readies the planets exhausted for votes.

- **Influence owned.** The rule bots own 12.1, 12.8, 12.9, 13.1 influence in rounds 3-6, flat after round 3. The net seat owns
  13.0, 16.3, 18.9, 20.3, still growing.
- **Share of the influence the four seats control.** Rule bots hold about 25% in round 3, 23% in round 4 and 22% in round 5. The net
  seat holds 26%, 30% and 33%.
- **Influence-heavy planets (influence > resources).** Rule bots hold about 3.0 from round 3 on; the net seat holds 3.1 rising to 4.8.
- **Left ready at the end of the action phase (all passed).**
  - Rule bots leave 2.2-2.4 influence and 2.4-2.7 resources unused in rounds 3-5, about 17-19% of what they own.
  - The net seat leaves 3.0-5.1 influence and 2.8-4.2 resources, rising to about 7.8 influence (38%) in round 6.
  - The engine does not record whether an exhausted planet was used for its influence or its resources, so a planet exhausted in
    the action phase counts as both.
- **Agenda votes.** Rule bots exhaust about 5.5 influence for votes, the net seat 7.5-8.6. This influence is free: planets are
  readied after the agenda phase.

**Verdict on influence.** Influence is not under-used by the rule bots. More than 80% of their planet value is spent every action
phase, and Leadership purchases are the largest influence sink (about 6.5 per round). The rule bots' problem is that their planet base
stops growing after round 3. Their influence and resources stay flat while the net seat's keep rising. This is the same expansion
stall that blocks their stage I objectives, so it ties to the VP gap. The token economy works and does not cause the stall. The net
seat leaves more and more influence idle late in the game (5-8 ready at its pass in rounds 5-7). That is a small training issue for
the net (it could buy more tokens or score spend objectives), not the cause of the pace gap.

## (3) Why games last 7+ rounds: hypotheses and suggestions, ranked by expected effect

1. **Rule bots do not play toward the revealed public objectives, and stop expanding after round 3** (-1.5 VP per round combined,
   plus most of the slow rounds 1-2).
   - **Fix (rule-bot behaviour):** an objective planner in the action phase. For each revealed, unscored stage I/II objective,
     measure the distance to its requirement and value the actions that close it (planets in other systems or with tech
     specialties, ships in one system, units on Mecatol or the edge, attachments, unit upgrades). Keep expanding after round 3.
   - **Expected effect:** if rule bots reach about 0.8 publics per round instead of 0.53, combined pace rises by about 0.8-1.0 VP
     per round, which is roughly one round shorter.
   - The backward planner (`crates/ti4-rule-bot/src/backward`) is the natural home for this.
2. **Rule bots pick Imperial without holding or being able to take Mecatol** (-0.65 VP per round).
   - **Fix (rule-bot strategy pick):** value Imperial high only when the seat controls Mecatol (or can take it this round), and
     otherwise prefer another card. Optionally make Mecatol a higher target for rule bots.
   - **Expected effect:** +0.3-0.5 VP per round. Imperial would more often go to the seat on Mecatol, which today is mostly the net.
   - Cheap and easy to test. The same check is worth adding to the net seat's strategy-pick prior or its training targets.
3. **Secrets score at about 60% of the human rate** (-0.66 VP per round). The fix is to make the hand's secrets part of the same
   objective planner. Expected effect +0.2-0.4 VP per round. It comes for free once hypothesis 1 exists.
4. **The rule bots' token mix** (more than a third of token spend on secondaries, about 2.5 activations, 28% of passes with 2 or more
   tactic tokens left).
   - **Fix (rule bot):** a mid-game rule to skip low-value secondaries and keep tactic tokens for activations aimed at objectives
     or expansion.
   - **Expected effect:** small on its own; it supports hypothesis 1. Token income itself is on baseline, so no change is needed
     there.
5. **Setup.**
   - The te stage I pool contains several position objectives that are rare even for the net seat in this map: Raise a Fleet,
     Explore Deep Space, Negotiate Trade Routes, Develop Weaponry.
   - Stage II arrives in round 5. The game lengths can be checked under the PoK objective pool, but this is not a fix target. Human
     reference games use the same rule (one objective a round), so the gap is play, not setup.
   - The static map's influence and resource reach is covered in `docs/STUDY_MAP_ECONOMY.md`.
6. **Net training.**
   - The net seat scores about 0.4 VP per round more than a rule bot and already holds Mecatol most of the time.
   - Its late idle influence and its 1/3 share of Imperial picks suggest small gains from target or pick shaping.
   - **But** against rule bots that do not pressure objectives, the net mostly wins on pace already. The game length is mainly set by
     the three rule bots, so changes to the net alone cannot bring games down to human length.

## Files

- `crates/ti4-mcts/src/bin/vp_pace.rs`: the replay tool. It is read-only and writes JSON lines to stdout.
- `tools/mcts/study/vp_pace_report.py`: the tables of this document.

## Appendix: pooled tables (150 games)

Columns per round are means over the games alive in that round; "rule" is per rule bot. Rounds 6-7 status and token columns are
lower because some games end before that status phase.

games: 150 (replayed to the logged end)

rounds: mean 6.87

#### VP per seat per round by source (mean over games alive in that round; rule = per rule bot)

| round | games | net pub_I | net pub_II | net pub_imperial | net secret | net imperial_pt | net custodians | net support | net other | net total | rule pub_I | rule pub_II | rule pub_imperial | rule secret | rule imperial_pt | rule custodians | rule support | rule other | rule total | combined |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| 1 | 150 | 0.03 | 0.00 | 0.03 | 0.09 | 0.00 | 0.01 | 0.00 | 0.00 | 0.15 | 0.06 | 0.00 | 0.00 | 0.05 | 0.00 | 0.01 | 0.00 | 0.00 | 0.13 | 0.53 |
| 2 | 150 | 0.47 | 0.00 | 0.05 | 0.20 | 0.02 | 0.09 | 0.00 | 0.09 | 0.91 | 0.21 | 0.00 | 0.07 | 0.14 | 0.07 | 0.20 | 0.00 | 0.06 | 0.75 | 3.16 |
| 3 | 150 | 0.67 | 0.00 | 0.28 | 0.23 | 0.23 | 0.09 | 0.00 | 0.05 | 1.56 | 0.53 | 0.00 | 0.17 | 0.33 | 0.04 | 0.06 | 0.00 | 0.07 | 1.19 | 5.13 |
| 4 | 150 | 0.76 | 0.01 | 0.19 | 0.31 | 0.21 | 0.02 | 0.00 | 0.08 | 1.59 | 0.59 | 0.00 | 0.21 | 0.36 | 0.03 | 0.00 | 0.00 | 0.02 | 1.21 | 5.23 |
| 5 | 150 | 0.49 | 0.44 | 0.38 | 0.27 | 0.25 | 0.00 | 0.00 | 0.04 | 1.87 | 0.47 | 0.10 | 0.18 | 0.35 | 0.04 | 0.00 | 0.00 | 0.02 | 1.16 | 5.34 |
| 6 | 139 | 0.32 | 0.43 | 0.48 | 0.25 | 0.32 | 0.00 | 0.00 | 0.04 | 1.85 | 0.29 | 0.19 | 0.15 | 0.30 | 0.04 | 0.00 | 0.00 | 0.03 | 1.01 | 4.88 |
| 7 | 93 | 0.20 | 0.60 | 0.48 | 0.17 | 0.25 | 0.00 | 0.00 | 0.00 | 1.71 | 0.16 | 0.18 | 0.15 | 0.17 | 0.04 | 0.00 | 0.00 | 0.03 | 0.72 | 3.88 |

#### Status phase: scoreable vs scored (mean per seat; at the first status question)

| round | revealed I/II | net scoreable I | net scoreable II | net any public scoreable | net scored public | net secret scoreable | net secrets in hand | net secret scored | rule scoreable I | rule scoreable II | rule any public scoreable | rule scored public | rule secret scoreable | rule secrets in hand | rule secret scored |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| 1 | 2.7/0.0 | 0.10 | 0.00 | 0.09 | 0.03 | 0.07 | 1.76 | 0.07 | 0.12 | 0.00 | 0.12 | 0.06 | 0.05 | 1.44 | 0.05 |
| 2 | 3.1/0.0 | 0.70 | 0.00 | 0.54 | 0.47 | 0.14 | 1.79 | 0.12 | 0.25 | 0.00 | 0.22 | 0.21 | 0.12 | 1.85 | 0.11 |
| 3 | 4.0/0.0 | 1.05 | 0.00 | 0.70 | 0.67 | 0.19 | 1.99 | 0.18 | 0.70 | 0.00 | 0.53 | 0.53 | 0.30 | 2.25 | 0.27 |
| 4 | 5.0/0.0 | 1.30 | 0.01 | 0.78 | 0.77 | 0.25 | 2.06 | 0.23 | 0.82 | 0.00 | 0.59 | 0.59 | 0.30 | 2.26 | 0.27 |
| 5 | 5.0/1.0 | 0.91 | 0.24 | 0.75 | 0.71 | 0.22 | 1.94 | 0.19 | 0.62 | 0.05 | 0.53 | 0.52 | 0.29 | 1.99 | 0.26 |
| 6 | 5.0/2.0 | 0.56 | 0.41 | 0.67 | 0.60 | 0.20 | 1.80 | 0.16 | 0.50 | 0.12 | 0.49 | 0.44 | 0.30 | 1.66 | 0.27 |
| 7 | 5.0/3.0 | 0.37 | 0.60 | 0.72 | 0.69 | 0.25 | 1.85 | 0.15 | 0.32 | 0.15 | 0.41 | 0.34 | 0.24 | 1.31 | 0.17 |

#### Revealed public objectives at the status phase, rounds 3+ (share of seat-status-phases: already scored / scoreable now / open)

| objective | net scored before | net scoreable | rule scored before | rule scoreable | seat-phases net / rule |
|---|---|---|---|---|---|
| PopulateTheOuterRim | 0.28 | 0.20 | 0.41 | 0.17 | 217 / 651 |
| FoundResearchOutposts | 0.49 | 0.21 | 0.28 | 0.07 | 203 / 609 |
| MakeHistory | 0.73 | 0.20 | 0.44 | 0.16 | 184 / 552 |
| DevelopWeaponry | 0.44 | 0.19 | 0.21 | 0.16 | 176 / 528 |
| ErectAMonument | 0.60 | 0.17 | 0.55 | 0.09 | 161 / 483 |
| RaiseAFleet | 0.11 | 0.05 | 0.18 | 0.06 | 160 / 480 |
| PushBoundaries | 0.69 | 0.13 | 0.38 | 0.07 | 160 / 480 |
| DiversifyResearch | 0.65 | 0.22 | 0.39 | 0.21 | 160 / 480 |
| ImproveInfrastructure | 0.46 | 0.24 | 0.30 | 0.20 | 158 / 474 |
| IntimidateCouncil | 0.57 | 0.16 | 0.25 | 0.07 | 153 / 459 |
| CornerTheMarket | 0.57 | 0.21 | 0.28 | 0.11 | 152 / 456 |
| BuildDefenses | 0.63 | 0.21 | 0.57 | 0.18 | 152 / 456 |
| AmassWealth | 0.35 | 0.19 | 0.27 | 0.11 | 150 / 450 |
| ExpandBorders | 0.80 | 0.16 | 0.57 | 0.15 | 148 / 444 |
| NegotiateTradeRoutes | 0.34 | 0.14 | 0.17 | 0.13 | 146 / 438 |
| DiscoverLostOutposts | 0.31 | 0.33 | 0.23 | 0.07 | 146 / 438 |
| ExploreDeepSpace | 0.09 | 0.14 | 0.12 | 0.08 | 141 / 423 |
| EngineerAMarvel | 0.59 | 0.21 | 0.52 | 0.22 | 140 / 420 |
| LeadFromTheFront | 0.41 | 0.21 | 0.68 | 0.14 | 133 / 399 |
| SwayTheCouncil | 0.72 | 0.14 | 0.55 | 0.11 | 130 / 390 |
| ControlTheBorderlands | 0.02 | 0.19 | 0.01 | 0.02 | 48 / 144 |
| AchieveSupremacy | 0.04 | 0.06 | 0.05 | 0.02 | 48 / 144 |
| PatrolVastTerritories | 0.00 | 0.00 | 0.00 | 0.01 | 47 / 141 |
| ReclaimAncientMonuments | 0.15 | 0.26 | 0.04 | 0.02 | 46 / 138 |
| GalvanizeThePeople | 0.38 | 0.29 | 0.27 | 0.20 | 45 / 135 |
| MasterTheSciences | 0.09 | 0.14 | 0.07 | 0.09 | 43 / 129 |
| RuleDistantLands | 0.05 | 0.17 | 0.00 | 0.00 | 42 / 126 |
| ProtectTheBorder | 0.14 | 0.43 | 0.04 | 0.09 | 35 / 105 |
| ConquerTheWeak | 0.00 | 0.03 | 0.00 | 0.01 | 34 / 102 |
| CentralizeGalacticTrade | 0.06 | 0.12 | 0.09 | 0.06 | 34 / 102 |
| ConstructMassiveCities | 0.21 | 0.48 | 0.15 | 0.13 | 33 / 99 |
| CommandAnArmada | 0.15 | 0.09 | 0.01 | 0.02 | 33 / 99 |
| FoundAGoldenAge | 0.23 | 0.35 | 0.18 | 0.04 | 31 / 93 |
| FormGalacticBrainTrust | 0.13 | 0.13 | 0.00 | 0.00 | 31 / 93 |
| ManipulateGalacticLaw | 0.43 | 0.33 | 0.10 | 0.06 | 30 / 90 |
| RevolutionizeWarfare | 0.17 | 0.31 | 0.08 | 0.10 | 29 / 87 |
| HoldVastReserves | 0.14 | 0.21 | 0.03 | 0.02 | 29 / 87 |
| UnifyTheColonies | 0.18 | 0.25 | 0.02 | 0.04 | 28 / 84 |
| SubdueTheGalaxy | 0.33 | 0.15 | 0.04 | 0.04 | 27 / 81 |
| BecomeALegend | 0.10 | 0.38 | 0.03 | 0.03 | 21 / 63 |

#### Imperial strategy card per round

| round | games | held by net | held by rule | holder controls Mecatol | card exhausted (primary used) | Imperial point scored | Imperial extra public | Mecatol controlled by anyone | Mecatol by net |
|---|---|---|---|---|---|---|---|---|---|
| 1 | 150 | 0.75 | 0.25 | 0.00 | 1.00 | 0.00 | 0.04 | 0.03 | 0.01 |
| 2 | 150 | 0.13 | 0.87 | 0.23 | 1.00 | 0.23 | 0.25 | 0.71 | 0.31 |
| 3 | 150 | 0.39 | 0.61 | 0.35 | 1.00 | 0.35 | 0.78 | 0.97 | 0.53 |
| 4 | 150 | 0.29 | 0.71 | 0.32 | 1.00 | 0.31 | 0.81 | 1.00 | 0.61 |
| 5 | 150 | 0.39 | 0.61 | 0.37 | 1.00 | 0.36 | 0.78 | 1.00 | 0.65 |
| 6 | 123 | 0.46 | 0.54 | 0.37 | 1.00 | 0.41 | 0.70 | 1.00 | 0.54 |
| 7 | 68 | 0.41 | 0.59 | 0.28 | 1.00 | 0.32 | 0.63 | 1.00 | 0.50 |

#### Command tokens per seat per round (mean over games alive in that round; rule = per rule bot)

Income columns: status = status-phase gain (incl. +1 from faction effects); lead_free = Leadership primary's 3; lead_bought = tokens bought with influence (3 influence each). Spend columns: tactical = activations; strategic = strategic-pool spends (secondaries); tactic_other = tactic tokens lost elsewhere; fleet_net = fleet pool changes outside the status redistribution.

**net**

| round | start T/F/S | status | lead_free | lead_bought_primary | lead_bought_secondary | warfare | gain_other | spend_tactical | spend_strategic | spend_tactic_other | fleet_net | agenda_net | income total | actions (non-pass) | pass after actions | T/F/S left at pass |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| 1 | 3.0/3.0/2.0 | +2.25 | +0.50 | +0.01 | +0.35 | +0.00 | +0.06 | -3.01 | -1.73 | -0.01 | +0.00 | +0.00 | 3.18 | 5.8 | 5.8 | 1.3/3.0/0.4 |
| 2 | 3.2/2.3/1.0 | +2.23 | +1.02 | +0.24 | +0.61 | +0.00 | +0.04 | -3.41 | -1.23 | -0.02 | +0.00 | -0.01 | 4.13 | 8.0 | 8.0 | 1.1/2.4/0.3 |
| 3 | 1.7/3.0/1.2 | +2.26 | +0.74 | +0.53 | +1.66 | +0.00 | +0.05 | -3.05 | -1.51 | -0.01 | +0.00 | +0.09 | 5.25 | 8.8 | 8.8 | 0.3/3.2/0.8 |
| 4 | 2.1/3.1/1.5 | +2.30 | +1.10 | +0.90 | +1.82 | +0.00 | +0.04 | -3.75 | -1.77 | -0.03 | +0.00 | +0.06 | 6.16 | 9.6 | 9.6 | 0.5/3.4/1.2 |
| 5 | 2.4/3.1/1.9 | +1.91 | +0.68 | +0.43 | +2.48 | +0.00 | +0.09 | -3.61 | -1.75 | -0.09 | +0.00 | +0.05 | 5.59 | 9.8 | 9.8 | 0.8/3.3/1.5 |
| 6 | 2.5/3.2/2.0 | +1.37 | +0.58 | +0.38 | +2.11 | +0.00 | +0.07 | -3.15 | -1.53 | -0.12 | +0.00 | +0.06 | 4.50 | 9.4 | 9.4 | 0.8/3.6/1.5 |
| 7 | 2.8/3.2/2.2 | +0.87 | +0.84 | +0.73 | +1.10 | +0.00 | +0.02 | -2.66 | -1.43 | -0.13 | +0.00 | -0.02 | 3.56 | 9.0 | 8.9 | 1.2/3.2/1.8 |

**rule**

| round | start T/F/S | status | lead_free | lead_bought_primary | lead_bought_secondary | warfare | gain_other | spend_tactical | spend_strategic | spend_tactic_other | fleet_net | agenda_net | income total | actions (non-pass) | pass after actions | T/F/S left at pass |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| 1 | 3.0/3.0/2.0 | +2.14 | +0.83 | +0.04 | +0.14 | +0.00 | +0.06 | -2.79 | -1.81 | -0.01 | +0.00 | +0.00 | 3.22 | 5.1 | 5.1 | 1.7/2.9/0.1 |
| 2 | 3.3/2.3/1.0 | +2.14 | +0.66 | +0.11 | +0.67 | +0.00 | +0.04 | -2.47 | -1.35 | -0.05 | +0.00 | +0.06 | 3.62 | 5.1 | 5.1 | 1.6/2.4/0.2 |
| 3 | 1.9/3.2/1.3 | +2.15 | +0.75 | +0.37 | +1.47 | +0.00 | +0.04 | -2.54 | -1.82 | -0.05 | +0.00 | -0.01 | 4.79 | 5.6 | 5.6 | 0.7/3.4/0.6 |
| 4 | 2.0/3.3/1.5 | +2.11 | +0.63 | +0.35 | +1.78 | +0.00 | +0.05 | -2.50 | -1.94 | -0.08 | +0.00 | +0.04 | 4.92 | 5.5 | 5.5 | 0.8/3.5/0.8 |
| 5 | 2.1/3.4/1.7 | +1.92 | +0.77 | +0.42 | +1.92 | +0.00 | +0.03 | -2.65 | -2.09 | -0.10 | +0.00 | +0.10 | 5.05 | 5.6 | 5.6 | 1.0/3.6/0.9 |
| 6 | 2.4/3.5/1.9 | +1.40 | +0.71 | +0.36 | +1.57 | +0.00 | +0.06 | -2.56 | -1.96 | -0.06 | +0.00 | -0.00 | 4.10 | 5.8 | 5.8 | 1.2/3.6/1.0 |
| 7 | 2.5/3.5/2.0 | +0.80 | +0.51 | +0.31 | +1.59 | +0.00 | +0.03 | -2.40 | -1.75 | -0.10 | +0.00 | -0.00 | 3.24 | 5.8 | 5.8 | 1.2/3.7/1.2 |

Leadership windows (seat-rounds with a Leadership gain) by tokens bought:

- net: primary bought 0: 85, primary bought 1: 51, primary bought 2: 38, primary bought 3: 31, primary bought 4: 36, primary bought 5: 10, primary bought 6: 3, primary bought 7: 1, secondary bought 1: 119, secondary bought 2: 68, secondary bought 3: 55, secondary bought 4: 73, secondary bought 5: 57, secondary bought 6: 42, secondary bought 7: 17, secondary bought 8: 7, secondary bought 9: 1
- rule: primary bought 0: 307, primary bought 1: 171, primary bought 2: 82, primary bought 3: 61, primary bought 4: 61, primary bought 5: 8, primary bought 6: 1, primary bought 7: 2, secondary bought 1: 574, secondary bought 2: 228, secondary bought 3: 231, secondary bought 4: 188, secondary bought 5: 118, secondary bought 6: 54, secondary bought 7: 52, secondary bought 8: 4, secondary bought 9: 1



#### Influence / resources per seat per round (mean)

start = first action-phase question (after agenda votes of the previous round); end = the last action-phase question (all passed); votes = influence owned minus ready influence at the last agenda question. Share = the seat's planet influence / all influence controlled by the 4 seats.

| round | seat | planets | influence owned | resources owned | ready inf at start | ready res at start | inf left ready at end of action | res left ready at end of action | inf exhausted in action | inf exhausted in agenda (votes) | inf-heavy planets | share of controlled inf | non-home inf | trade goods |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| 1 | net | 1.7 | 3.1 | 3.9 | 3.1 | 3.9 | 0.4 | 0.5 | 2.8 | 0.2 | 0.8 | 0.25 | 0.0 | 0.0 |
| 1 | rule | 1.8 | 3.0 | 4.0 | 3.0 | 4.0 | 1.5 | 1.7 | 1.8 | 0.2 | 0.7 | 0.25 | 0.0 | 0.0 |
| 2 | net | 4.5 | 7.8 | 9.3 | 7.8 | 9.3 | 1.0 | 0.8 | 7.0 | 4.7 | 1.8 | 0.22 | 4.8 | 0.2 |
| 2 | rule | 5.2 | 9.2 | 10.2 | 9.2 | 10.2 | 1.9 | 2.2 | 7.3 | 4.7 | 2.2 | 0.26 | 6.2 | 0.5 |
| 3 | net | 7.4 | 13.0 | 14.1 | 13.0 | 14.1 | 3.0 | 2.8 | 10.0 | 7.5 | 3.1 | 0.26 | 9.9 | 1.7 |
| 3 | rule | 6.9 | 12.1 | 13.2 | 12.1 | 13.2 | 2.2 | 2.4 | 10.0 | 5.4 | 2.9 | 0.25 | 9.2 | 1.1 |
| 4 | net | 9.1 | 16.3 | 16.7 | 16.3 | 16.7 | 3.3 | 3.1 | 13.1 | 8.6 | 3.8 | 0.30 | 13.2 | 1.6 |
| 4 | rule | 7.4 | 12.8 | 14.1 | 12.8 | 14.1 | 2.3 | 2.5 | 10.5 | 5.6 | 3.0 | 0.23 | 9.8 | 1.4 |
| 5 | net | 10.6 | 18.9 | 19.2 | 18.9 | 19.2 | 5.1 | 4.2 | 13.8 | 8.0 | 4.5 | 0.33 | 15.7 | 1.8 |
| 5 | rule | 7.7 | 12.9 | 14.5 | 12.9 | 14.5 | 2.4 | 2.7 | 10.5 | 4.9 | 3.0 | 0.22 | 10.0 | 1.7 |
| 6 | net | 11.3 | 20.3 | 20.5 | 20.3 | 20.5 | 7.8 | 7.1 | 12.5 | 4.4 | 4.8 | 0.34 | 17.1 | 2.3 |
| 6 | rule | 7.9 | 13.1 | 14.8 | 13.1 | 14.8 | 3.6 | 3.9 | 9.5 | 3.6 | 3.1 | 0.22 | 10.2 | 1.9 |
| 7 | net | 11.0 | 19.3 | 19.5 | 19.3 | 19.5 | 8.2 | 7.4 | 11.1 | 2.6 | 4.6 | 0.32 | 16.0 | 3.5 |
| 7 | rule | 8.3 | 13.7 | 15.6 | 13.7 | 15.6 | 4.9 | 5.2 | 8.8 | 2.4 | 3.2 | 0.23 | 10.8 | 2.1 |
