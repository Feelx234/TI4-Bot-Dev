# Declarations before Sabotage (rules version 37, core-mcts-sabotage-1)

User decision 2026-11-15: when an action card is played, the player makes every declaration the card requires (targets: players, systems,
planets, units; modes, amounts) BEFORE the other seats' `ACTION_CARD_PLAYED` windows (Sabotage, Instinct Training, the Empyrean Watcher)
open; the effect resolves right after them; a cancelled card has revealed its targets and applied nothing. Found by the new-kinds lane
(docs/MCTS_NEWKINDS.md, "the other seats' Sabotage windows ... come between"; docs/MCTS_RANDOMAUDIT.md). Branch off core-mcts-diversity-1;
not pushed, not deployed.

## What changed

* `ti4_model::state`: `RULES_DECLARE_BEFORE_SABOTAGE = 37`, `RULES_VERSION = 37`. **`MIN_SUPPORTED_RULES_VERSION` = 36** (was
  `RULES_VERSION`): the core keeps the old order behind the switch, so games and answer logs of 36 still play/replay. Main decides whether
  to keep that (see "Alpha server").
* `ti4-engine-core/src/rules/action_cards/announce.rs` (the one place every play goes through: the component action
  `driver::turn::component::play_card`, a reaction-slot play, the v3 declared plays at a window's close, all via `play_inline`):
  * At 37, before `ACTION_CARD_PLAYED` is emitted, `Announce::declare` runs the effect on a **scratch copy** (state, resolver, own tape:
    nothing real moves, no die is drawn) up to its next stop. While that stop is a question **of the player**, and no chance request or
    emitted event came before it, it is asked for real (`rt.ask`, a nested question) and the scratch run restarts with the answers so far.
    A die, an event, another seat's question or the end closes the declarations.
  * Then the windows; cancelled: discard, nothing applied. Else the real effect runs and takes the declared answers without asking while
    each is the *same* question (`Choice` equality); the first that differs (a window changed the position) drops the rest and is asked.
  * `Effect::Play` (the cards of `effects.rs`): fed in `advance`. `Effect::Registered` (Skilled Retreat, Fire Team, ... of
    `ti4-engine-core-factions/src/cards`, asked through the tape): `Tape::set_declared` hands the answers to `pick_with`.
  * Below 37 the code path is the old one verbatim (no scratch run, no declarations).
* The string engine is NOT changed (frozen oracle, it cannot follow 37). The lockstep shadow (`native_play::shadow_play`, used by the
  bridge's shadow tests, bot_shadow, Z-gate) failed in 15 tests at 37 (the core asks the target where the string asks the Sabotage window);
  it now **pins an unpinned spec to 36**, so the shadow keeps proving everything else; 37's order is covered by the core's own tests.
  The string crate's own dual windows (`action_cards_view.rs`, 10+ `ti4-engine-legacy` action-card tests failed at 37) run the core
  window with `Facts::string_order = true` (a new field: the old order whatever the version). A
  shadow at 37 would need a known-string-bug recogniser (as S6/S7) that also resynchronises after the difference.

## Which asks changed order (per card, core `Fx` table + registered effects)

Declared before the windows at 37 (the player's own questions, up to the first die / event / other seat):

| cards | declared |
|---|---|
| Insubordination, Assassinate Representative, Ancient Burial Sites, Forward Supply Base, Confusing Legal Text | the seat |
| Spy | the seat (the random card is drawn after the windows) |
| Diplomatic Pressure | the seat (the victim's note choice stays after: another seat) |
| Exchange Program | the seat, the offered planet (the other side's accept stays after) |
| the 8 Riders, Sanction | the predicted outcome |
| Unexpected Action, Repeal Law, Signal Jamming (system, seat), Seize Artifact (neighbour, fragment), Reparations (its first exhaust, when it is the player's) | system / law / seat / fragment / planet |
| Mining Initiative, Uprising, Cripple Defenses, Reactor Meltdown, Frontline Deployment, Plague, Unstable Planet, Tactical Bombardment, In the Silence of Space, War Effort, Rescue | planet / system (Plague's and Unstable's dice after) |
| Lucky Shot, Scuttle (both ships), Upgrade, Ghost Ship, Mercenary Contract, Crash Landing, Ghost Squad, Refit Troops, Decoy Operation | units / planets |
| Archaeological Expedition, Exploration Probe | the planet / token (the draw after) |
| Experimental Battlestation | the dock (dice after) |
| Pirate Contract, Pirate Fleet (payment, then system), Plagiarize (payment, technology), Focused Research, Divert Funding, Reveal Prototype, Brilliance, Bribery, Lie in Wait, Manipulate Investments (all 5 placements), Summit (pools) | payments, technologies, amounts |
| Strategize, Overrule | the strategy card and the primary/secondary's own questions up to its first event or die |
| Skilled Retreat (registered) | the destination system |
| Fire Team (registered) | every die to reroll (rerolled after) |

Unchanged (nothing declared): stamps (`Simple`: Morale Boost, Flank Speed, Shields Holding, ...), Sabotage itself, Courageous to the End and
Scramble Frequency (dice first), Veto and Impersonation (a draw; Impersonation's payment is declared), Harness Energy, Puppets on a String,
Extreme Duress, Counterstroke, Industrial Initiative, Insider Information, Rise of a Messiah, Intercept, Fighter Conscription, Infiltrate,
Parley, Direct Hit, and any card whose only question has a single option (auto-applied, as before). Public Disgrace's redraft question is
the victim's: after the windows as before. Quash, Political Favor and Veto at the agenda reveal have no target declaration: left alone.

Plays inside a v3 declaration round (a reaction window other than `ACTION_CARD_PLAYED`): the card is still only declared there; its
targets are asked when it is announced at the window's close, immediately before its own Sabotage windows (not at the moment of the
pick in the window).

## Measured

`crates/ti4-mcts/tests/sabotage_order.rs` (`scan`, ignored; groups of play windows with a target question of another seat right
before (new order) or right after (old order)):

* diversity v5 `answers.jsonl` (rules 36), first 40 games: replayed at 36, **40/40 identical end fingerprints**, 0 errors; windows
  before the target 33, after 1, no target nearby 115.
* fresh smoke at 37, rule bots, 4 games (seeds 7001-7004): 0 errors, all finished; after the target **6**, before 0 (7 groups without a
  target). 36 more games (7005-7040): 0 errors; after 30, before 2 - both classifier artefacts, checked by hand (Public Disgrace's
  redraft, the victim's question; a Reveal Prototype window right before Skilled Retreat's declared system, whose own window follows it).
  So every Sabotage window with a target now comes after the target question.

## Old answer logs and shards

* An answer log stores `rules_version` per game (`mcts_tables` writes `RULES_VERSION`). `replay_extract`, `leader_usage`, `random_audit`
  now accept any version in `MIN_SUPPORTED_RULES_VERSION..=RULES_VERSION` and set `spec.rules_version` from the log, so a 36 log replays
  **at 36** (old order) byte-identically (`GameSpec::start` now builds a native table for any supported version and passes it to
  `TableSpec.rules_version`). Before, replay_extract refused any log whose version was not the engine's. A log of 36 replayed at 37 is
  another game (`the_same_log_at_37_is_another_game`).
* Existing shards are untouched; their records stay valid as 36 games. New generation runs at 37: the decision streams differ wherever a
  target card meets a Sabotage holder (questions in another order; the Sabotage decider asked after the target question).
* If main ever sets `MIN_SUPPORTED_RULES_VERSION` back to 37, every 36 log/shard re-extract is refused (as 35 ones are today).

## Alpha server

The deployed release plays 36. With this branch as built (`MIN = 36`): games in progress keep their stored 36 and replay/recover with the
old order (no refusal, no conversion); new games are created at 37. The recovery preflight should pass unchanged (not run here). If main
keeps the 2026-11-03 policy "only the newest" (`MIN = RULES_VERSION`), a deploy would REFUSE every game in progress
(`Disabled::OlderVersion { found: 36, min: 37 }`, files left alone, recovery report `refused`), and the 36 answer logs would no longer replay.
Test pins adjusted for the policy: `ti4-server/tests/it/refusals.rs::the_newest_rules_version_is_the_only_one_played` (now asserts MIN = 36),
`wrapper_native::a_game_below_the_latest_rules_version_is_refused_at_creation` and `native_play::a_game_below_...` (use MIN - 1),
`NativeGame::from_parts` accepts MIN..=RULES.

## Web client / wasm

No code change: the declaration questions are the same `Cards(Pick)` / `Withdraw` / reroll questions as before, only earlier (before
the card is announced: the client shows them before the card appears in the log). The wasm host reports `RULES_VERSION` (37) and resumes a
36 save at 36. Protocol fixtures: `"rules_version": 37`. The declared targets are NOT in the `ACTION_CARD_PLAYED` payload and not in
`Seen`: the Sabotage decider (human UI, rule bot, net) does not see them yet (see below).

## Rule bot

`heuristics::play_it` "sabo": cancels by card name only (CANCEL list: "the seat cannot tell whether it is the target"); unchanged, same
answers. To use the new information (sabotage only when it is the target, or the target matters) the declared targets must reach the
window: e.g. a `Key::Target` on the event payload / `DecisionTrigger`, at 37 only. Not done (it changes the event's payload and the shadow
events). `BOT_VERSION` untouched.

## Net / fusion (newkinds)

* `window` (kind 18) fuses `Reaction(Window)` with the same seat's `Reaction(PlayCard)`; that is unchanged by this branch (the PlayCard
  pick and the window are one seat's consecutive questions either way). In an `ACTION_CARD_PLAYED` window and the component-action menu
  the next question after picking the card is now **the same seat's target question** (no other seat between), so:
  * the two-step **max backup** (`Searcher::follow_up_max`, option whose child is the same seat's `target`) now holds for every card play
    from the menu with a target - before, the Sabotage windows of other seats sat between and the child was another seat's question;
  * a fusion `window -> target` (or `menu card -> target`) is now possible, but needs code: `fuse.rs`'s expected follow-up for a window is
    only `Reaction(PlayCard)`; add `Cards(Pick)` (and `Combat(Withdraw)`, Fire Team's `RerollDie`) as an accepted follow-up of a window
    (and of PlayCard) at the same seat. With no intervening ask it then fuses.
  * In a v3 declaration round (`SYSTEM_ACTIVATED` etc.) the target is asked at the window's close, after the other seats declared/passed:
    the fusion rule (same seat, no intervening ask) still refuses there. Making it hold would need the targets asked at the declaration
    pick (a rules change of its own: the options could differ by the time the card is announced).
* A Sabotage decider at 37 is asked after the target question, but the features do not encode the declared target (not in `Seen`), so a
  net learns nothing from it until the payload/Seen carries it.
* Shards/nets: kind ids, layouts and encodings unchanged; only the order of asks in 37 games.

## Tests (targeted, all pass)

* `ti4-engine-core` lib `rules::action_cards` (77): new in `announce.rs`: `from_version_37_the_target_is_declared_before_the_sabotage_window`,
  `below_version_37_the_sabotage_window_comes_before_the_target`, `a_sabotaged_card_has_declared_its_target_and_applied_nothing`,
  `a_card_with_no_target_plays_the_same_at_both_versions`, `a_registered_effect_takes_its_declared_answer_from_the_tape` (both versions).
* `ti4-engine-core-tests` whole suite; `action_cards_announce`: the old Spy test pinned to 36, new
  `from_version_37_the_target_is_declared_before_the_card_is_announced`. `LATEST_RULES = 37`.
* `ti4-engine-core-factions` lib `cards::`.
* `ti4-mcts --test sabotage_order`: `a_rules_36_answer_log_replays_identically_at_36` (fixture `fixtures/answerlogs/rv36_sabotage.jsonl`,
  diversity v5 seed 4090616, three Sabotage windows before a target), `the_same_log_at_37_is_another_game`; `scan` (ignored).
* Bridge lib `native_play` (72, shadow at 36), `wrapper_native`, `fork_mid`, `host_create_golden`. Quick-game fingerprint
  `fd54dc6c956758bc` -> `b24497b0e7e3caf8` (same 1,110 steps; with `rules_version` put back to 36 the hash is the old pin, asserted in
  `wrapper_native`: only the version field moved). `ti4-selfplay` lib, `ti4-host --test refusals`, `ti4-engine-legacy --lib action_card` (317). Not run: heavy gate, Z-gate, shadow, golden ladder
  (`every_version_has_a_set` needs a v37 set, as at every bump), ti4-server/ti4-wasm/ti4-host/web suites (only fixture/text edits there).

## Before generation uses it (main decides)

1. `MIN_SUPPORTED_RULES_VERSION`: keep 36 (old saves and logs keep playing) or back to 37 (policy "only the newest": alpha games refused).
2. Whether the declared targets go into the `ACTION_CARD_PLAYED` payload / `Seen` (so Sabotage deciders - bot, net, UI - can use them);
   without it the order changes but no decider uses the information.
3. Whether to extend the fusion follow-ups (window/menu -> target) and whether v3 declaration-round plays should ask targets at the pick.
4. New data at 37 is not mixable 1:1 with 36 decision streams for the window kind (different context of the Sabotage ask); old shards stay
   valid as 36 games. Register the shadow difference as a known string bug before any shadow/Z run; record a golden v37 set.
