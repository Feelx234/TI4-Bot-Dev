# Leader and ability usage in the 4-player games (core-mcts-leaders-1)

Measured by replay: 500 games of `/root/deploytmp/diversity/v5/answers.jsonl` (ck8-class net seat vs rule bots; te cards; factions jolnar, sol, letnev, xxcha in varying seats; 295-307 games with the net on a given faction, the rest rule bot). Raw report: `docs/mcts_data/leaders_report_v5_500.txt`. (The v5 log names ck8 nets, not ck9; the audit of who decides is the same.) One of the first 500 lines was skipped by the replay (a free-form payment answer that no longer prints the same), 499 counted... the report says 500 because the skip was line 1001+.

## Method and rerun

`crates/ti4-mcts/src/bin/leader_usage.rs` replays an answer log with no agent (as `replay_extract`; read only, no change to games, no rendering) and watches the core state (`players[].leaders.status`) and every question. `tools/leader_usage_report.py` aggregates.

    CARGO_TARGET_DIR=/root/deploytmp/leaders-target cargo build --release -j2 -p ti4-mcts --bin leader_usage
    nice -n 10 leader_usage --answers /root/deploytmp/diversity/v5/answers.jsonl --max 500 > games.jsonl   # ~0.1-1 s per game
    python3 -I tools/leader_usage_report.py games.jsonl

Counters: unlock = first Locked -> Unlocked change (round); agent use = Readied -> Exhausted; hero use = ->Purged; offers = a leader option in the action menu, a reaction window with a Leader ability, a question of the leaders area, or any question whose origin is a leader card; "accepted" = the chosen option is not decline/keep/another action. Commander triggers are not state changes: they are visible only as offers and picks.

## Table (500 games; decider = who answers the question)

| faction | agent | commander | hero |
|---|---|---|---|
| Sol | always ready; Evelyn De Louis (round agent, reaction in combat rounds): 3.0 uses/game (net 3.0, rule 2.9); 2 offers per use, always picks a unit when used; decider: rule bot (reaction window is no tree kind) | Claire Gibson: unlocked 95 %, median round 2; 1.5 offers/game (754), accepted 51 % (net seat 53 %, rule 49 %): a coin flip; decider: rule bot | Jace X: unlocked 93 %, round 4; played in 83 % of unlocked-net games (0.83 uses per net seat-game, rule 0.66); offer accepted 9 % of the menus it shows in; decider: net (menu) / rule bot |
| Letnev | Viscount Unlenn: 4.4 uses/game (net 4.2, rule 4.7); 100 % of RoundAgentUnit asks are answered with a unit, window accepted 42 %; decider: rule bot | Rear Admiral Farran: unlocked 66 % (5 non-fighter ships in one system is the hard condition), median round 4; SustainCommander asks 1,028 total, 100 % accepted (right: free trade good); decider: rule bot | Darktalon Treilla: unlocked 91 %, round 4; 0.78 per net seat (rule 0.62); menu |
| Xxcha | Ggrocuto Rinn: 4.75 uses/game (net 5.5, rule 3.6); ready-planet ask 100 % answered; remove-infantry ask accepted 15 % (net) / 0 % (rule bot, which always keeps); tree kinds AgentPlanet / AgentInfantry for net seats; the use itself is a menu option (net) | Elder Qanoj: unlocked 93 %, round 2; passive (influence/votes), no offers | Xxekir Grom (the codex/PoK card, NOT the TE one): unlocked 93 %, round 4; a passive (combines resources and influence), never played or purged, so 0 uses is by design |
| Jol-Nar | Doctor Sucaban: SucabanOffer asked 7,242 times (net seats 4,593, rule 2,649), accepted 0 times: NEVER USED | Agnlan Oln: unlocked 93 %, round 4; its reroll question (`Combat.RerollDie`) 6,900 asks, accepted 50 %: a coin flip | Rin: unlocked 92 %, round 4; played 0.80 per net seat (rule 0.67); JolnarSwap ask accepted 80 % (rule bot decides, not a tree kind) |

Seat position: the seat controller (net vs rule bot) matters only for menu-driven actions (heroes, Xxcha agent): the net plays the hero in ~0.8 of games vs ~0.65 for the rule bot, and uses Xxcha's agent 5.5 vs 3.6 times. Every other leader question is answered by the rule bot even for net seats.

## Flags

1. **Doctor Sucaban (Jol-Nar agent) is never used**, by design of the rule bot: `crates/ti4-rule-bot/src/agents.rs:143-145` always declines `doctor_sucaban_exhaust` (comment: offered on replay that the live game did not offer). With 7,000 offers this is the one ability a faction never uses. Candidate missing rule (use when the research cannot otherwise be afforded) or a tree kind.
2. **Sol commander Claire Gibson and Jol-Nar commander Agnlan Oln are answered at random (~50 %) by the rule bot**: `agents::reaction` returns no opinion for commander options, so the generic fallthrough picks randomly. Accepting a free infantry is almost always right; a reroll decision is a real choice.
3. **Placement planet of Claire Gibson.** Card text: "At the start of a ground combat on a planet you control: you may place 1 infantry from your reinforcements on that planet." The CORE (the engine the games use) is right: `ti4-engine-core-factions/src/silent/sol.rs` places on the event's planet, and `claire_when` requires the combat planet to be controlled by the seat. The legacy string engine (`crates/ti4-engine/src/leaders.rs` ~2216) uses `controlled_planets(player).first()`, which is WRONG (an arbitrary controlled planet, not the combat planet); it matters only where that path is still live (the old product path / lockstep). The core registers the reaction as `Relation::After` GroundCombatStarted ("at the start": a timing nuance, not the target).
4. Xxcha remove-infantry (Rinn) is never accepted by the rule bot (a deliberate `keep` unless a rival-only list).
5. Games deal Xxcha the non-TE hero (`XxekirGrom`) although the card set is te; `xxchahero-te` (the action hero) is therefore never offered in these games. Check whether that is intended (core deals `Leader::XxekirGrom`).
6. Commander reactions of Sol offered to other factions' seats (47 jolnar, 24 xxcha, 1 letnev) are Alliance grants.

No leader that is unlocked and offered has zero uses except Sucaban (flag 1) and the passive Xxekir Grom (flag 5).
