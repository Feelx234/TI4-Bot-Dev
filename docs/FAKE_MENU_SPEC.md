# Fake opponent menu: specification (2026-11-18)

Shared definition for the fake-opponent tree search (`core-mcts-fake-opponent-search-1`, `docs/MCTS_FAKE_OPPONENT_SEARCH.md`) and
the enemy-menu student data (`core-mcts-enemy-menu-student-1`). Both lanes use exactly this definition. Background:
`docs/STUDY_TURN_ABSTRACTION_SEARCH.md` (the review), user design of 2026-11-18.

## Scope

* Only the ACTION PHASE is abstracted. The strategy phase, the status phase and the agenda phase run with the real engine and the
  real handling (in the proof of concept the search ends at the round's status phase, see below).
* Only OTHER seats (opponents) are abstracted. The searching seat keeps its real menus and the real engine: own activations, moves,
  combat dice, production, own secondaries, own card plays, all with real effects.

## The menu: one opponent turn = ONE choice among 5 options

| index | option | effect | legal when |
|---:|---|---|---|
| 0 | `tactical` | the seat spends one tactic command token (pool -1) for one turn. NO board change: no token on the map, no movement, no combat, no production | always (also with 0 tactic tokens: the pool stays at 0; the option is a "turn spent on the board") |
| 1 | `strategy1` | the seat plays its FIRST strategy card (lower initiative of the seat's cards in a 4-player game): the card becomes exhausted (played). The PRIMARY does NOTHING. The SECONDARY is offered to the SEARCHING seat exactly as in the real game (follow = spend a strategy token, the real engine ask, a normal own tree decision). The other opponents' secondaries are skipped | the seat's first card is not yet exhausted |
| 2 | `strategy2` | the same with the seat's SECOND strategy card | the seat's second card is not yet exhausted |
| 3 | `other` | any other action (component actions, action cards, leaders, abilities, ...): no effect at all | the seat has made fewer than K_other `other` choices this round (K_other: parameter, default 2) |
| 4 | `pass` | the seat passes for the rest of the action phase | both strategy cards of the seat are exhausted (the rule) |

* Each strategy card can be played at most once per round (exhausted after the play).
* If the SEARCHING seat has passed, an opponent passes whenever `pass` is legal (no choice). Until then it chooses among the legal
  options. Opponents without legal non-pass options must pass (since `tactical` is always legal, this only arises through the
  "searching seat passed" rule).
* Legality uses the REAL token counts and the REAL exhausted cards of the root position (the state where the abstraction starts),
  then the fake menu's own bookkeeping (cards played and `other` count during the abstracted turns).
* The `other` counter counts `other` choices made in the abstracted part of the round. Choices made before the root are not
  recorded by the engine; a consumer that has the real action history of the round (the student data) counts real "other"
  (component) actions of the round toward K_other; the search starts the counter at 0 at the root.
* Choice policy in the proof of concept: uniform random among the legal options. Option for later: empirical frequencies from the
  `turn_gap` census.

## Mapping a REAL opponent action to the menu (for data and census)

| real action of the seat | fake option |
|---|---|
| tactical action (activation of a system) | `tactical` |
| strategic action with the seat's first card (lower initiative) | `strategy1` |
| strategic action with the seat's second card | `strategy2` |
| component action (action card, leader, faction or technology ability, relic, exploration, promissory note played as an action) | `other` |
| pass | `pass` |

In a game with one strategy card per seat (5+ players) `strategy2` is never legal. With 4 players each seat holds 2 cards.

## Determinism

The fake transitions exist only inside search forks (the search's own world). They are deterministic given the fork's random
stream; no change of shipped play, no rules version change, answer logs and replays of real games are unaffected.
