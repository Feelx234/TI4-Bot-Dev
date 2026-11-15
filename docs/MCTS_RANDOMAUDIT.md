# Random-decision audit (core-mcts-randomaudit-1)

Question: which asks of the 4-player games (Learn to Play PoK, Sol/Letnev/Xxcha/Jol-Nar, te cards) are still answered by a seeded random pick, i.e. by neither a net tree kind (`ti4-mcts-features/src/kind.rs::tree_kind`, 13 kinds) nor a deliberate rule-bot rule? Full tables (two rankings, who answers what, caveats): private artifact https://claude.ai/artifact/SXWsdZrPnqAziSuFJSSgaH

## How the fallthrough works

`ti4_rule_bot::choose_explained_view` draws a seeded random pick first (`random::pick_index`, uniform; seed = game seed, seat place, decision index), then lets `pick()` override it; `pick()` returns `None` when no rule matches, and the random pick stands. The returned `smart` flag says which happened. A net seat answers its 13 tree kinds itself; everything else (and every ask of a rule-bot seat) goes to this function.

## Counter

`crates/ti4-mcts/src/bin/random_audit.rs` (read-only, no game changed): replays an answer log with no agent and, at every decision, asks `RuleBotAgent::seeing().pick` for its `smart` flag (bot version 7 tuning, `no_support_trade`, `leadership_multi`, as the v5 games). Output: one JSON line, per `Area.Variant|subtype` key and decider class (net tree / rule bot for a net seat / rule bot for a rule seat): asks, real choices (more than one option), rule opinions, random picks, option counts, distinct (seat, round) cells, per-faction split, constant answers.

    CARGO_TARGET_DIR=/root/deploytmp/randomaudit-target cargo build --release -j2 -p ti4-mcts --bin random_audit
    nice -n 10 random_audit --answers /root/deploytmp/diversity/v5/answers.jsonl --skip 1000 --max 500 > audit.json

500 games (log lines 1001-1500, 1216 net seats, 784 rule seats; one game does not replay on a payment text), about 8 minutes at 1 core.

## Result (per net seat-game)

About 511 asks: 226 answered by tree kinds, 285 by the rule bot, of which **44 real choices are random** (8.6 % of all asks, 15 % of the rule-bot tail). No tree-kind ask is ever random for a net seat. Largest random sources (per net seat-game, averaged over factions): action-card reaction windows 10.7, legendary end-of-turn offer 7.1, Jol-Nar commander reroll 4.9 (19 per Jol-Nar seat), legendary follow-ups 4.2, action-card target picks 3.0, Psychoarchaeology 1.9, explore rewards 1.7, Diplomacy system 1.5, Jol-Nar hero swap 1.4 (5.7 per Jol-Nar seat), agenda optional uses 1.3, Sol Orbital Drop 1.1.

Top by gain per occurrence (estimate, pp of win share, 1 resource-equivalent about 0.2 pp): Jol-Nar hero technology swap 0.15, Jol-Nar commander reroll 0.12, action-card targets 0.10, Skilled Retreat system 0.10, relic choices 0.10. Top by frequency: reaction windows, legendary offer, Jol-Nar reroll, legendary follow-ups, card targets. Top combined: Jol-Nar reroll 0.59 pp per net seat-game (averaged over factions; about 2.3 pp on a Jol-Nar seat), reaction windows 0.32, card targets 0.30, legendary offer 0.29, legendary follow-ups 0.26, Jol-Nar swap 0.21. Total of all rows about 2.5 pp per net seat-game if every one were decided perfectly (order-of-magnitude, estimates are not data).

Findings worth acting on cheaply:

* Legendary end-of-turn use is random because the staged knob `end_turn_rule` is off in every bot version; the ability is free and offered about twice per round, so a coin flip loses it in about 25 % of rounds. The same knob also fixes the rule seats' end-of-turn ask (`Turn.Closing`, 99 % random for rule bots today).
* The action-card reaction windows (`reaction:<owner>:<event>` options are action-card reaction slots) have no rule at all: a coin flip per held card per window.
* Jol-Nar commander reroll: a random policy is neutral on average, so the whole gain is the optimum (reroll misses only; knob `jolnar_commander_reroll`, off).
* Rule-bot seats also fall through on tree-kind asks: Closing 99 %, Follow 50 %, PlaceStructure 72 %, ActionMenu 32 % random (they use `secondary_rule`, `end_turn_rule`, off).
* Deliberate constants (not random): Sucaban always declined, Quash declined 99 %, Trade proposals/refusals (Support trades off), commit-all, build, sustain.

## Caveats

Gain per occurrence is reasoned, not measured (the 120-game paired leaderfix test has SE about 5 pp). Seat mixes of the v5 log vary, so figures are normalised per seat. Inside search forks the random pick uses the fork's (seed, place, index), so the tree sees different random answers than the real game: not measured. Replay does not advance the bot's movement memory.
