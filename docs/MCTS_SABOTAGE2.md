# The Sabotage decision sees the declared target (core-mcts-sabotage-2)

Branch off core-mcts-sabotage-1 (rules version 37: a played card's declarations come before its `ACTION_CARD_PLAYED` windows,
docs/MCTS_SABOTAGE.md) with core-mcts-tokensplit-1 merged (22 kinds, docs/MCTS_TOKENSPLIT.md). User intent: the reordering exists so
that the Sabotage decision can see what the card will do. This branch makes the declarations visible and uses them. Not pushed, not deployed.

## A. What is exposed, to whom

* **Event payload** (`ti4_engine_core::rules::action_cards::announce::Declared`): at rules >= 37, when the declarations name something of
  the board, `ACTION_CARD_PLAYED` carries `declared_target` (the first declared seat: a target player, the seat a technology is stolen from,
  the holder of a performed strategy card), `declared_system`, `declared_planet` and the `units` list (`{owner, unit_type, count}` of the
  declared ships / ground forces). Three new payload keys (`Key::DeclaredTarget/DeclaredSystem/DeclaredPlanet`, appended to `Key::ALL`,
  77); new keys and not `system`/`planet` because the reaction slot's `playable` reads `system` of the window's event.
* **Hidden information**: only public board facts. Payments, technologies, amounts, predictions, cards from a hand are never summarised
  (they are declared too, but the summary does not need them and a hand card must never show). Everything listed is announced aloud by the
  player before the windows. A cancelled card has revealed it, as the rules say.
* **Trigger** (`kernel::trigger::Trigger` -> wire `DecisionTrigger`): `ACTION_CARD_PLAYED` now has `subject` = the declared seat and
  `system` / `planet` / `units` from the declared keys. So every decider of the window sees it: the rule bot (via the rendered choice), the
  web UI (the `trigger` of the window's `DecisionContext`, fields that already existed) and spectators (the event log). The Watcher's own
  site question carries no trigger (as before, the string's shape); its window option does.
* **Seen**: `Seen::with_window(event)` + `Seen::announced()` (player, card, `Declared`) for a question asked inside the window of
  `ACTION_CARD_PLAYED`. `ti4_engine_search::Position::seen()` attaches the nested question's window event (`Asking::nested`). No state field:
  the event lives in the pending window (saved and resumed with it), so a resumed game sees the same.
* **Below 37**: nothing is declared, so the payload, trigger, `Seen` and every encoding are the old ones (byte-identical: replay below).
* String engine untouched (it plays <= 36; the shadow pins 36). `kernel_sync` maps the new keys by name automatically.

## B. Using it

### Rule bot: knob `sabotage_sees_targets`

Staged knob (`tuning.rs`), ON in the bot-version 9 profile, off in 1-8; acts together with `window_cards` (so `--heuristics off` also
turns it off). `heuristics::cancel_declared` on the window trigger:

* never an own card;
* nothing declared (rules 36, a card without a board target): `None`, the old name list (`CANCEL`) decides;
* a harm (`HARMS`: Spy, Assassinate Representative, Diplomatic Pressure, Lucky Shot, Reactor Meltdown, Plague, Unstable Planet, Tactical
  Bombardment, Signal Jamming, Seize Artifact, ...) whose victim (declared seat, the planet's controller, the units' owner) is the seat:
  cancel; cheap harms (Insubordination, Cripple Defenses, Uprising, Reparations, Public Disgrace) only on a planet worth >= 4; Lucky Shot only
  for a cruiser or better. A harm on a rival: let through (keep the Sabotage);
* a boon (`BOONS`: Mining Initiative, Frontline Deployment, Upgrade, Ghost Ship, War Effort, Rescue, ...): cancel only a big one (planet
  worth >= 4 or 2+ units) of a rival at >= 7 VP or leading the table by 2+ over the seat;
* other cards with declarations: the name list.

Applied to the Sabotage card choice (`play_it("sabo")`), the `ACTION_CARD_PLAYED` window (slot = Sabotage first, else Instinct
Training, else the Watcher; decline when nothing to cancel and every option is a cancel; the slot once per event) and Instinct Training's
own question (`instinct_training_cancel`). Tests: `heuristics::tests::the_declared_target_decides_the_cancel`,
`instinct_training_follows_the_declared_target`; tuning tests updated (off in v1-v8, on in v9).

### Net: generic option slots, NO layout change

`encode::declared_of`: on a `window`-kind question (layouts with the new kinds, >= 18) at `ACTION_CARD_PLAYED`, every cancel option
(`Reaction(Ability)`: the slot, Instinct Training, the Watcher) describes the announcement in columns that exist already:
`has_system` + the system pointer (declared system, else the planet's), the 13 planet columns (worth, mine/rival, exhausted, ground forces),
`nk_seat_r0..3` (declared seat relative to the actor: r0 = the seat itself), `nk_unit_*` / `nk_unit_mine` (first declared unit),
`nk_count` (declared units / 4), `nk_action_card` = 1, and the **card id in `opt_ptr[2]`** (the entity pointer). Note: `model.py` reads
`opt_ptr` 0 and 1 only, so the card id reaches the shards but the current net does not embed it (a model change of its own: add an embedding
of ptr 2 or a card bucket); the target summary is read by the net now. 13-kind layouts and every question below 37: unchanged.
`tools/mcts/expand_kinds.py` is not touched (no new columns, 22 kinds).

## C. Fusion: window -> target

`fuse::is_follow(Window)` now accepts `Cards(PlayCard)` (the card question of the slot; `Reaction(PlayCard)`, the old expectation, never
occurs: docs/MCTS_TOKENSPLIT.md "Window loop"), `Cards(Pick)`, `Combat(Withdraw)` and Fire Team's `Combat(RerollDie)`, at the same seat
with no intervening ask (when the slot plays its one card at once, the first declaration follows the slot directly at 37). Plays declared in
other reaction windows still get their targets at the window's close: those do not fuse (another seat's ask comes between). Counters:
`Stats::fused_follow` (first options fused per follow-up class, search nodes) and `Counts::fused_second_by` (follow-ups answered from a
chosen pair); `mcts_tables` prints them as `fused_follow: {class: [formed, answered]}`.

Measured (`fuse::tests::fusion_counts`, ignored; `TI4_FUSE_GAMES=10`, rule-bot games seeds 1-10, rules 37, every seat's question in scope):
see the numbers section at the end.

## D. Golden, Z-gate, server/wasm

See the numbers section at the end.

## Other

* `TI4_MCTS_RULES_VERSION=N` (`mcts_spec`): plays the MCTS table at an older supported version (the rules-36 replay); `mcts_tables`
  writes that version into its answer log. Unset: the newest (37).
* `fixtures/answerlogs/rv36_sabotage.jsonl` was ignored by `.gitignore` (`fixtures/*`) on core-mcts-sabotage-1, so its test did not build
  from a clean checkout; the file is committed here with a `.gitignore` exception.
