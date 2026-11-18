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
| 0 | `tactical` | the seat spends one tactic command token (pool -1) for one turn. NO board change: no token on the map, no movement, no combat, no production | the seat has at least one tactic token in its pool (the real rule for a tactical action) |
| 1 | `strategy1` | the seat plays its FIRST strategy card (lower initiative of the seat's cards in a 4-player game): the card becomes exhausted (played). The PRIMARY does NOTHING. The SECONDARY is offered to the SEARCHING seat exactly as in the real game (follow = spend a strategy token, the real engine ask, a normal own tree decision). The other opponents' secondaries are skipped | the seat's first card is not yet exhausted |
| 2 | `strategy2` | the same with the seat's SECOND strategy card | the seat's second card is not yet exhausted |
| 3 | `other` | any other action (component actions, action cards, leaders, abilities, ...): no effect at all | the seat has made fewer than K_other `other` choices this round (K_other: parameter, default 2) |
| 4 | `pass` | the seat passes for the rest of the action phase | both strategy cards of the seat are exhausted (the rule) |

* Each strategy card can be played at most once per round (exhausted after the play).
* If the SEARCHING seat has passed, an opponent passes whenever `pass` is legal (no choice). Until then it chooses among the legal
  options. Some option is always legal: a seat with an unexhausted card can play it; a seat with both cards exhausted can pass.
* Legality uses the REAL token counts and the REAL exhausted cards of the root position (the state where the abstraction starts),
  then the fake menu's own bookkeeping (cards played and `other` count during the abstracted turns).
* The `other` counter counts `other` choices made in the abstracted part of the round. Choices made before the root are not
  recorded by the engine; a consumer that has the real action history of the round (the student data) counts real "other"
  (component) actions of the round toward K_other; the search starts the counter at 0 at the root.
* Choice policy in the proof of concept: uniform random among the legal options. Option for later: empirical frequencies from the
  `turn_gap` census.

## Token bookkeeping (user refinement 2026-11-18)

The legality of `tactical` depends on the tactic pool, and opponents gain tokens through Leadership during the action phase. A fake
Leadership primary does nothing on its own, so without these rules the fake seats run out of tactical turns too early.

| event | what the fake seat gains | parameter (seat key of the search), default | calibration of the default |
|---|---|---|---|
| a fake seat plays Leadership (`strategy1/2` on Leadership) | 3 free tokens + the EXPECTED bought tokens, all into the TACTIC pool | `fakeopp_leadbuy` = 1.25 bought tokens | rule bots v9/v10, S2 flags: primary windows bought 0/1/2+ tokens in 44/25/31 %, 822 tokens in 693 windows (1.19; 1.28 in the multi-buy bench); `docs/STUDY_VP_PACE.md`, `docs/MCTS_RB_TOKENS.md` |
| the SEARCHING seat plays Leadership (its real strategic action) | each fake seat follows with probability `p_follow` and gains the EXPECTED bought tokens, into the tactic pool; it is never asked the real follow question (answered "skip"), so it spends no strategy token | `fakeopp_follow` = 0.85, `fakeopp_followbuy` = 2.8 | secondary purchase windows 2.6-2.95 tokens each; secondary purchases per seat-round about 1.8 with Leadership played about once a round: 3 followers x p x 2.8 = 1.8 x 4 / 3 gives p about 0.85 |
| a fake seat plays Leadership: the SEARCHING seat's secondary | the real engine ask (follow = the real purchase with the seat's own influence; a normal own decision) | | |

* Bought tokens are an expectation turned into a whole number by stochastic rounding (`floor(E)` plus one with probability
  `frac(E)`, drawn from the search's stream), capped by the seat's INFLUENCE at the root: spendable planet influence plus trade goods
  at the root, 3 per token, spent down within the fake world.
* Other token effects: Warfare's redistribution (the fake primary does nothing; the census measures about 0.00-0.05 tokens per
  seat-round from Warfare), the status-phase gain (after the round's end: outside the search) and the agenda phase are not modelled.
* A `tactical` choice spends one tactic token. Strategy tokens are not tracked for fake seats (they decide nothing in the menu).
* Turn ORDER: fake and real seats act in initiative order (the lowest strategy-card number first), exactly as the real engine
  orders the turns: the fake turn replaces the seat's turn, the engine passes the turn on as after any action.
* Parameters are seat keys of the search seat (`fakeopp_kother`, `fakeopp_leadbuy`, `fakeopp_follow`, `fakeopp_followbuy`,
  `fakeopp_w`); the student lane's calibration tables replace the defaults when they exist.

## The opponent model hook (version two)

The opponent's choice is ONE function: `ti4_engine_search::fake::fake_menu_policy(pos, seat, cfg) -> [f32; 5]` (a distribution over
the five options, zero on the illegal ones). Version one: the weights `fakeopp_w=t:s1:s2:o:p` over the legal options (uniform by
default). Version two plugs in behind the same function: empirical frequencies conditional on the seat's state (tactic tokens left,
cards left, `other` used, round, place in the turn order), then a learned policy (the same inputs plus objectives / progress) trained
on real choices converted by this mapping (the student lane's data script).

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
