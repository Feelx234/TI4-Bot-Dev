# Rules version (gating changed engine decisions)

A saved game is a log of decisions that the engine replays: after a restart, in the recovery
preflight of a deploy, on an offline resume. If a later build changes **what the engine offers or
does** at some point (an option that is no longer offered, a different order of events), a log that
answered the old offer no longer replays. `rules_version` is how such a change keeps old games
playable.

## What it is

`GameState::rules_version: u32` (crates/ti4-model/src/state.rs). Constants next to it:

- `RULES_VERSION` (now 37): what a **new** game plays. `GameState::new` sets it, so every way of
  creating a game (server, lobby, wasm host, selfplay, tests) gets the latest.
- `RULES_<CHANGE>` (now `RULES_INFILTRATE_FIX = 1`, `RULES_MENDOSA_SHIP = 2`, `RULES_SABOTAGE_TIMING = 3`, `RULES_LETNEV_FLEET_POOL = 4`, `RULES_ENIGMATIC_DEVICE = 5`, `RULES_TECH_PAYMENT_CHOICE = 6`, `RULES_BRIBERY_PER_PLAYER = 7`, `RULES_MUNITIONS_AFTER_ROLL = 8`, `RULES_TECH_RIDER = 9`, `RULES_ACTION_CARD_TARGETS = 10`, `RULES_RETREAT_HAZARDS = 11`, `RULES_COMMAND_TOKEN_POOL = 12`, `RULES_SELF_ASSEMBLY = 13`, `RULES_AGENDA_GRANT_REVEAL = 14`, `RULES_TECH_EFFECTS = 15`): the first version with one gated change.
A state without the field is **version 0**, the legacy rules (what the alpha ran until 2026-10-16).

## Versions below the newest are refused (2026-11-03)

Owner decision: **only the newest version is played.** `ti4_model::state::MIN_SUPPORTED_RULES_VERSION`
is `RULES_VERSION` (36). A game with a lower `rules_version` (and every game made before the field
existed, version 0, which are all 14 stored alpha games) is **refused**, not converted, not opened,
not deleted: `ti4_host::disabled::check_playable` answers `Disabled::OlderVersion { found, min }` at

* creation (`ti4_host::setup::create`, so the server lobby and the wasm shell),
* load and recovery (`ti4-server` `storage.rs::recover_from_init`; the registry reports it in
  `RecoveryReport.failed` with `RecoveryFailure::is_refusal()`, the files stay as they are),
* replay (`ti4_host::replay`, every entry; the server's `GET /api/games/{id}/replay` answers 422),
* the wasm resume (`host_api::prepare`: the status text says "saved with an older version of the
  rules (version N)" before anything is built).

There is no list of refused games, no viewer and no deletion screen. A deploy's pre-flight
(`deploy/public/recovery-check.sh`) counts them apart (`refused`) and requires their reason in the
log; see `docs/D28E_RESUME.md`. The `RULES_<CHANGE>` constants and the branches below the newest are
now dead code that the engine may delete (work item 21 of `docs/BAIL_MAP.md`); the string engine
keeps them until it goes. Raise `MIN_SUPPORTED_RULES_VERSION` only together with such a deletion.

## How it is stored (the checksum rule)

`#[serde(default, skip_serializing_if = "is_zero_u32")]`: it is **not written while zero**. A legacy
`init.json` therefore serializes back to the exact bytes its envelope checksum covers, and the
`state_checksum` of its snapshots is unchanged. Never write a new field unconditionally into the
state, the init record or the envelope: that was the cause of the 2026-10-15 recovery regressions
(`action_turn`, `reaction_modes.json`; see commits f345235f, d284909c). A new game's `init.json`
records `"rules_version": 1` inside `initial_state`, and recovery reads it back from there (the
server replays from `init.json`'s `initial_state`, never from a fresh setup).

Wasm host (offline): `HostSave` (format 2, not bumped) and `Restart` carry `rules_version`
(left out for 0), and `Resume.rules_version`. `host_api::prepare` sets the state's version from the
resume (`None` = 0, legacy) and uses `RULES_VERSION` only for a start with no resume. So an
offline format 2 save written before the field resumes as legacy, and a new game's saves keep
theirs.

## Gated so far

Version 1 = the Infiltrate fix (`fix-infiltrate-offer`):

1. `action_cards::reaction_can_matter`: Infiltrate is offered only to the gaining player and only
   if a rival PDS or space dock can be replaced (`infiltrate_swaps`). Version 0: offered after
   every capture.
2. `InvasionWindow::finish_control_gain`: the previous holder's structures are destroyed after
   `PLANET_CONTROL_GAINED` (version 0: before it).
3. The Infiltrate effect and preview replace the rival's structures (version 0: the invader's own).

Version 2 = the Captain Mendosa fix (`fix-nightly-f2-mendosa`), `factions::saar`:

1. The boost mark is `seq|origin|type|damaged|count|bonus` and `agent_move_bonus` gives it to the
   first ship of that kind at the origin while no ship of the kind has left (version 0/1:
   `seq|origin|index|bonus`, matched to the list position, which shifts when an earlier ship leaves).
2. `agent_ships` offers equal ships (same type, damage, origin) once.

A game created at version 0 or 1 keeps playing the old behaviour.

Version 3 = Sabotage timing (`fix-sabotage-timing`, `RULES_SABOTAGE_TIMING`). Version 0/1/2: the
moment a player picked a card in a reaction window (e.g. "after you activate a system"), the card
was announced and every Sabotage holder was asked at once, before the other players of the same
window had declared anything. Version 3: **declaration round first**.

- In every reaction window except Sabotage's own (`ACTION_CARD_PLAYED`), choosing a card only
  *declares* it: the card is spent (hand to discard) and queued in `GameState::declared_card_plays`
  (not serialized while empty, so legacy checksums are byte-identical). The window keeps asking
  the seats in order, as before, until all have passed.
- Then, still inside the window and before the event resolves, the declared plays are announced
  in declaration order; each opens its own `ACTION_CARD_PLAYED` Sabotage window, offered to the
  holders in table order, never to the player themself and not for a Sabotage.
- Interpretation chosen (flag): "the declaration round" is one reaction window of one event; the
  Sabotage holder sees every declared card only as it is announced (it is not shown the whole
  list up front); a card declared earlier is not recalled if a later declaration makes it moot
  (e.g. two Public Disgraces); a card played in `ACTION_CARD_PLAYED` (Sabotage, Instinct Training)
  and component-action plays stay immediate. A Sabotage cancels only the one play it answers.

Version 4 = Letnev fleet pool (`fix-letnev-fleet-pool`, `RULES_LETNEV_FLEET_POOL`):

1. `tokens::TokenRedistribution::fleet_floor`: Letnev's redistribution (status phase, Warfare)
   also offers arrangements with fewer than two fleet tokens, down to none (the floor of two is a
   policy guard, not a rule; Armada allows pool + 2 ships per system). Version < 4: floor of two.

Version 5 = the Enigmatic Device researches (`RULES_ENIGMATIC_DEVICE`, branch
`enigmatic-device-tech-dialog`):

1. The relic (`relics::grant_chosen_technology`, only for `enigmaticdevice`) and both exploration
   cards (`exploration::enigmatic_device_technologies`) offer `technology::researchable_by_prerequisites`
   (not owned, own faction, not purged, prerequisites met) instead of every unowned technology.
   Waiver-only technologies (Inheritance Systems, faction waivers) are not offered: they charge a
   second price. The relic action is not offered when that list is empty.
2. The pick is researched (`technology::research_chosen`: specialties exhausted, unit upgrades,
   research consequences), not just inserted. Maw of Worlds (*gain*) is unchanged.
Version < 5 keeps the unfiltered list and the plain insert / `gain`.

Version 6 = `RULES_TECH_PAYMENT_CHOICE` (`tech-payment-choose-planets`): `strategy_cards::paid_research` (Technology secondary, and the primary's second
technology) asks the researcher the ordinary `pay_resources` question after the technology is
picked (`production::pay_seeing`). Version 0..5: the cheapest `payment::plans` entry is spent
automatically. Inheritance Systems' 2 resources (`technology::research`, no table) stay automatic.

Version 7 = Bribery asked once per voter (`fb-bribery-per-player`, `RULES_BRIBERY_PER_PLAYER`):

1. `Game::step_vote`: `VOTES_CAST` ("after you cast votes", "after the speaker votes": Bribery,
   Distinguished Councilor) fires once per voter, when they have named their outcome or abstained.
   Version 0/1: after every answer of the vote (the outcome, each planet exhausted, the trade
   goods), so a Bribery holder was asked again after every planet.

Version 8 = Munitions Reserves after the roll (`fb-munitions-timing`, `RULES_MUNITIONS_AFTER_ROLL`):

1. `faction_abilities::space_combat_round_started`: from version 8 it no longer asks Letnev for
   Munitions Reserves at the round's start (version < 8: asks blind, before any dice, and sets
   `munitions_round`, after which `combat::reroll_munitions_misses` redraws every miss).
2. `combat::reroll_window` (fleet rolls only): from version 8 it calls
   `faction_abilities::munitions_after_roll` once the fleet's dice are staged. The question
   (`munitions_reserves_reroll`, with `details.dice` and `details.misses`) offers `munitions`
   (pay 2, re-roll every missed die), `munitions_choose` (pay 2, then one `munitions_reroll_die`
   question per die) and decline; it is skipped with no miss or fewer than 2 trade goods.
   Re-rolled dice are recorded under the reason `munitions:<player>`.

Version 9 = Technology Rider and friends (`fb-technology-rider`, `RULES_TECH_RIDER`):

1. `action_cards::asked_rider_payoff`, reached from the vote close (`resolve_predictions_asking`):
   a correct Technology Rider researches 1 technology through the Technology primary's free
   research (`research_technology` question, source `ActionCard("tech_rider")`; prerequisites
   apply, nothing is paid). Version < 9: recorded, never performed.
2. Construction, Diplomacy and Warfare Riders ask for their planet (no space dock yet) or system
   when several qualify. Version < 9: paid only when exactly one choice existed, else skipped.

Not a change: Elder Qanoj (Xxcha commander) lets its owner vote after playing a rider, as printed.

Version 10 = action card targets (`fb-spacedock-card-targets`, `RULES_ACTION_CARD_TARGETS`):
`action_cards::is_playable` (so `available_actions` and `perform`) no longer offers a component
action ("Action" window) card that has no legal target: Reactor Meltdown (no space dock outside a
home system), Cripple Defenses, Lucky Shot, Plague, Uprising, Insubordination, Spy, Repeal Law,
Tactical Bombardment, Unstable Planet, Unexpected Action, Seize Artifact, Rise of a Messiah,
Frontline Deployment, War Effort, Scuttle (`has_legal_target`). Version < 10: always offered. Cards
with other conditions (Refit Troops, Ghost Ship, Fighter Conscription, the Pirate cards, Exploration
Probe, ...) are unchanged. Reaction windows are unchanged (Sabotage and bluffs stay).
Version 11 = Retreat hazards (`fb-retreat-asteroids`, `RULES_RETREAT_HAZARDS`):

1. `combat::retreat_may_enter`: retreat destinations (78.7c, Dark Energy Tap, Skilled Retreat) must
   pass `MovementRules::can_enter`: no asteroid field without Antimass Deflectors (11.1), no
   supernova (86.1) except faction exceptions. Nebulae stay allowed. Version < 11: no check.

Version 12 = Command token pool choice (`RULES_COMMAND_TOKEN_POOL`): a command token gained without a
named pool (52.4) is asked through `strategy_cards::gain_tokens` ("gain a command token into which
pool", one question per token). Applies to the exploration cards that gain tokens (Volatile Fuel
Source, the Entropic Field frontier rewards, the Keleres ship cards: all went to the strategy pool) and to
Leadership Rider (three tokens, went to the fleet pool). Version < 12: unchanged. Cards naming a pool
(Regulations, Rally, Hacan breakthrough, Ralnel/Naaz and others already asking) are untouched.

Version 13 = Self-Assembly Routines (`fb-warfare-mech-production`, `RULES_SELF_ASSEMBLY`):
`technology::self_assembly_after_production`, called where a `ProductionWindow` ends a use of
PRODUCTION that produced units (not an ability's production): a player holding a ready "sar" is
asked (`self_assembly_mech`, options = their controlled planets in that system, or decline); yes
exhausts the card and places 1 mech from reinforcements on that planet. Version < 13: owned and
inert, never asked.

Second ability (same version): `technology::timing_abilities` registers, for every seat, an
`after GROUND_FORCE_DESTROYED` reaction (condition: rules version >= 13, the event's player holds
"sar", the unit's base type is mech) that gains 1 trade good through `gain_trade_goods_via`
(announced as `TRADE_GOODS_GAINED`, source `self_assembly_routines`). One trade good per destroyed
mech (each destroyed mech is its own event; the card reads "after 1 of your mechs is destroyed").
It covers every path that announces `GROUND_FORCE_DESTROYED`: ground combat, bombardment, action
cards, agendas, unit abilities. Not covered: a mech lost as cargo when its ship is destroyed (no
ground-force event exists for cargo).

Version 14 = Grant Reallocation and agenda replacement (`fb-grant-allocation-agenda`,
`RULES_AGENDA_GRANT_REVEAL`; alpha feedback fb_1792301444_7526f5e2, game off_b1447d791342).

1. Research Grant Reallocation (`agenda_effects`, `grant_reallocation`): the elected player is asked
   `grant_reallocation_choose_technology` (any technology they do not own, a faction technology only
   if it is theirs), gains it (`technology::gain`, no prerequisites needed, nothing that fires on
   research) and removes one fleet token per prerequisite of it (none for a technology without
   prerequisites). Version < 14: no question, no technology, and one fleet token removed whatever the
   technology would have cost.
2. `Game::reveal_agenda`: an agenda revealed with no candidate to elect (Classified Document Leaks
   with no scored secret objective; Elect Law cards with no law in play; Elect Strategy Card, which
   the engine offers no candidates for) is discarded and the next card of the deck is revealed in its
   place ("discard this card and reveal another agenda from the top of the deck"). Version < 14: the
   card was dropped and the phase had one agenda fewer (the phase ended after one agenda).
3. Display: `AgendaRecord::discard_reason` (`no_choice` or `replaced`, left out of the JSON when
   unset). From version 14 a card discarded without a vote (the case above, Veto, Quash, Political
   Favor) is listed in `agenda_log` with `discarded`, no outcome and the reason, so the agenda
   toast and the toast history tell the table. `agendas_resolved_this_round` (bot) does not count
   such records.

Version 15 = technology effects (`tech-effect-fixes`, `RULES_TECH_EFFECTS`). Seven card effects that were missing:

1. Infantry II (`inf2`, `infantry_ii.rs`): after a generic `infantry2` is destroyed (`GROUND_FORCE_DESTROYED`), roll 1 die; 6 or more puts it on the card (a count in `faction_marks`, `inf2:card:<player>`; off the board); on the owner's `TURN_BEGAN` the units go to the first planet they control in the home system (no question), or wait; a player without the card loses what is on it.
2. Antimass Deflectors (`amd`): `combat::space_cannon_offense` asks 1 more of every SPACE CANNON die against the owner (the roll is recorded with the raised hit number, as Assail records its own).
3. Magen Defense Grid (`md`, the Codex 4 printing, `magen_defense.rs`): `SYSTEM_ACTIVATED` ("when") places 1 infantry per structure on its planet; `GROUND_COMBAT_STARTED` produces 1 hit that the card's owner assigns to one of the opponent's ground forces (question `magen_defense_hit` only when the opponent has several kinds; the target's owner decides on SUSTAIN DAMAGE).
4. Psychoarchaeology (`pa`): `technology::specialties` counts exhausted planets and `exhaust_specialties_for_research` exhausts nothing.
5. AI Development Algorithm (`aida`): a ready card ignores 1 prerequisite of a unit upgrade (`prerequisites_met_with`); research exhausts it only when the other holdings and waivers fall short.
6. Predictive Intelligence (`pi`): after a voter's planets and trade goods, `VoteWindow` asks `vote_predictive_intelligence` (3 additional votes); if taken and the backed outcome is not resolved, the card is exhausted when the vote closes.

Version < 15: none of these. The new questions only exist at version 15, so older logs replay unchanged; the timing abilities of items 1 and 3 are registered for every seat but their conditions are false below 15. Rule bot golden benches v1 to v5 are hash-identical with `RULES_VERSION` pinned to 11; at 15 the games differ (new effects, e.g. every Sol seat starts with Antimass Deflectors) and `baseline.json` needs a deliberate re-record.

Version 16 = faction effects (`faction-effect-fixes`, `RULES_FACTION_EFFECTS`). Six card effects that were missing or wrong:

1. Letnev breakthrough Gravleash Maneuvers (`letnevbt`, `combat::gravleash_maneuvers`): "before you roll dice during space combat, apply +X to the results of 1 of your ship's rolls, X = ship types you have in the combat". In every round `fleet_groups` splits one die off its group with the hit number lowered by X (minimum 1): the die the bonus helps most, ties to the first ship in board order (no question). Not for unit abilities.
2. Sol agent (`solagent`, Evelyn DeLouis): `borrowed_round_agents::owner_abilities` registers `leader:sol:solagent:GROUND_COMBAT_ROUND_STARTED:after` for each Sol seat; `Game`'s ground round emits the event while a readied Sol agent exists. Question `leader_ssruu_round_agent_unit` (the Ssruu copy's, any ground force in the system), the agent exhausts, `extra_die_for` adds the die for that round. From 16 every ground round ticks `combat_round_seq` (as space rounds do), and `roll_ground` also reads `extra_die_round`/`extra_die_unit` set by `leaders::dispatch_leader`.
3. Mentak Promise of Protection (`pop`): `promissory::take` no longer places it faceup; the holder plays it with `faction|mentak|pop` (`factions/mentak.rs`), the existing Pillage bar and return on activation apply once it is faceup.
4. Ral Nel commander (`ralnelcommander`): `leaders::commander_unlocked` reads `Feat::LastToPass`; `Game` runs the unlock check at the last pass.
5. Letnev commander (`letnevcommander`, Rear Admiral Farran): after a sustain the holder is asked `letnev_commander_trade_good` (gain / decline) instead of always being paid.
6. (Naaz fragment purge: already awarded the Shard of the Throne's point through `relics::gain`; no change.)

Version < 16: none of these. The ability slot of item 2 is only registered at 16, so older logs replay unchanged. Rule bot golden benches v1 to v4 are hash-identical with `RULES_VERSION` pinned to 11; v5's `baseline.json` needs a deliberate re-record only if its games reach these effects.

Version 17 = faction bug fixes (`faction-bug-fixes`, `RULES_FACTION_BUGFIXES`). Ten effects the end-to-end faction tests found missing or wrong (each gate is `state.rules_version >= RULES_FACTION_BUGFIXES`):

1. Political Secret (`ps`, `laws::political_secret_bars`): until the agenda is resolved its target also cannot play action cards (`action_cards::is_playable`, `reactions::playable_now`) or use faction abilities (`timing::Resolver::eligible_with_context` skips `ability:` slots of the barred seat). The marker is the existing `none|political_secret` entry in `agenda_predictions`; Assassinate Representative's marker still bars only the vote.
2. Status phase hand limit (2.4, `status::resolve_before_token_gain_with`): after a seat's status draw (and Scheming's discard) `action_cards::enforce_hand_limit` asks `discard_over_hand_limit`. Below 17 the draw left the hand over the limit.
3. Non-Euclidean Shielding (`nes`): the combat window's sustain step (`combat.rs` `Stage::Sustaining`) cancels 2 hits per sustain, as `offer_sustain` (the `absorb_hits` path) always did.
4. Rear Admiral Farran (`letnevcommander`): the combat window's sustain step asks `letnev_commander_trade_good` (until 16 it neither paid nor asked there).
5. Viscount Unlenn (`letnevagent`): `borrowed_round_agents::owner_abilities` registers `leader:letnev:letnevagent:COMBAT_ROUND_STARTED:after` for each Letnev seat (same question `leader_ssruu_round_agent_unit` and mark as Ssruu's copy and Sol's agent); `combat.rs` numbers the round (`round_seq`) while a readied Letnev agent exists (`has_owner_space_round_agent`).
6. Darktalon Treilla (`letnevhero`): `fleet::over_supply_with` honours `fleet::is_unlimited`, so the enforcement after production and at the end of a turn removes nothing during her round.
7. Floating Factory (`saar_spacedock`, `saar_spacedock2`): Construction's space dock (and the Construction Rider) is placed in the space area of the chosen planet's system (`strategy_cards::construction_placement`); no planet's dock limit applies to it. Below 17 it is the plain space dock on the planet.
8. Pride of Kenara (`hacan_mech`): `transactions::Terms::planet` (`PlanetTerm`), offered by `offer_options` as `kp{planet}>{to}:{price}` (give or sell mine), `kq{planet}>{to}:{price}` (buy theirs) and the free-form field `p`; only for a planet the giver controls with the mech on it and another controlled planet `to`. `take` moves all of the giver's units from the planet to `to`, `give` hands over the control. The rule bot never proposes it (parting cost 100).
9. Iconoclast (`naalu_mech`, the PoK printing): +2 to its ground combat rolls against an opponent with a relic fragment (`factions/naalu.rs:unit_roll_modifier`).
10. Iconoclast Omega (`naalu_mech_omega`): `combat::roll_barrage_side` rolls nothing for another player while the mech is in the system (`omega_forbids_barrage`).

Also at 17: the combat dev scenarios start with Letnev's agent exhausted so they still open at the retreat (not a game rule). No new question kinds: the Farran, agent unit and discard questions already exist, so the delivery inventory and the rule bot's answers are unchanged.

Version < 17: none of these; older logs replay unchanged.

Version 18 = Imperial secondary cap (`RULES_IMPERIAL_SECRET_CAP`, `strategy::secondary_can_do_something`). Imperial's secondary ("Spend 1 token from your strategy pool to draw 1 secret objective") is no longer offered to a follower with no unscored secret whose scored secrets already fill the limit (3, or 4 with the Obsidian; 45.4): the card could not be kept and nothing could be returned, so the token was lost for nothing. A follower with 2 scored and 1 in hand, or 3 in hand, is still offered it (draw, then return one). The primary is unchanged. Below 18 the offer is made as before; a replay is identical.

Version 19 = no empty conversion (`RULES_NO_EMPTY_CONVERT`). Abandoned Warehouses (aw1-aw4) and Merchant Station (ms1, ms2) offered "convert commodities to trade goods" to a seat with no commodities. From 19 the convert option is left out of the reward question when the seat holds none, and when only the gain is left the card takes it without a question (`exploration::can_offer_convert`, `ask_unless_single`). With 1 or more commodities the question is unchanged. No new question kinds; the bot and the web client already handle the gain-only case (the reward is just not asked).

Version < 19: always both options; older logs replay unchanged.

Version 21 = Nexus activation (`test-nexus-gamma-reach`, `RULES_NEXUS_ACTIVATION`, `tactical::nexus_candidate`). The Wormhole Nexus lives beside the board (off the hex grid) and has no board entry until a unit is in it, so the activation list never named it although it is adjacent to every gamma system. From 21 it is offered as a system to activate. Below 21: not offered; older logs replay unchanged.

Version 22 = Hyperlane lanes (`fix-ghost-carrier-rigel`, `RULES_HYPERLANE_LANES`, `Galaxy::hyperlane_lanes`, `ti4_content::hyperlane`). Alpha report fb_1792614224_b9e447ad: on a hyperlane map the Ghosts' home carrier could not go to Rigel. The engine treated a hyperlane tile as an empty hex a ship passes through (one extra step, and the wrong systems linked), so the lane in 87a that joins Centauri (34) and Rigel (76) did not exist and home -> gate -> 34 -> 76 counted four systems. From 22 `Galaxy::adjacent` follows the printed lanes (same table and rule as the web's display network, `docs/HYPERLANE_NETWORK.md`): a lane tile is no neighbour of anything, and two systems a chain of lanes joins are adjacent, one step. `laws::apply_to_galaxy` sets the switch from the state's rules version. Below 22: the empty-hex approximation, so older logs replay unchanged (the reported game is version 21 and still refuses the move).

Version 23 = action card costs (`fix-action-card-cost-gating`, `RULES_ACTION_CARD_COSTS`). A card that makes its player pay was offered to a seat that could not (Plagiarize with no influence took the payment attempt and did nothing). From 23 `action_cards::is_playable` (component actions) and `action_cards::reaction_can_matter` (reaction windows) call `cost_is_payable`: Focused Research (4 trade goods and a researchable technology), Impersonation (3 influence), Plagiarize (5 influence and a neighbour's non-faction technology you lack), Mercenary Contract (2 trade goods and an empty non-home planet), Pirate Fleet (3 resources and a free non-home system), Divert Funding (a returnable technology), Reveal Prototype (4 resources and a researchable unit upgrade), Bribery (at least 1 trade good). Payment counts `production::available` (exhausted planets excluded, trade goods, Keleres agent commodities). Below 23: offered as before; older logs replay unchanged.

## Not a rules version: the Thunder's Edge switch (`GameState::thunders_edge`)

Every game before 2026-10-18 ran under the Prophecy of Kings source scope (`content_types::POK`):
`Game::sources` defaulted to it, and neither host ever changed it. Thunder's Edge is not in that
scope, so `thunders_edge::available_actions` (the expedition) returned nothing in every real game
and the Thunder's Edge technologies were not in the deck. A tester who never saw "Thunder's Edge"
in the Components menu was right: it could not be offered.

The content is now a per-table switch instead of a rules version, because it changes the source
scope of the whole game and not one decision:

- `TableSetup::thunders_edge` (lobby, offline form, `Setup.thunders_edge` of the wasm host,
  `thunders_edge` of `POST /api/games`) is copied to `GameState::thunders_edge` by `setup::create`.
  Default `setup::DEFAULT_THUNDERS_EDGE = false`: today's behaviour.
- `GameState::thunders_edge` is **not written while false** (`skip_serializing_if`), so legacy
  `init.json` files and `state_checksum`s are byte-identical. `Game::with_table` reads it and plays
  under `content_types::FULL`. At setup the decks (action cards, relics, ...) are built under FULL
  too (`map::create_game_with_template_seated_in`), so the Thunder's Edge action cards and relics
  are in them; the board, the seats and their leaders are still built under POK, and every id a POK
  game holds resolves under FULL.
- A game made without the switch (all saved games) never sees it. Nothing needs `RULES_VERSION`.
- Only games with the switch changed in these places, all gated on the flag: the expedition is
  committed at the end of a turn (the closing menu, `Game::closing_options`; the printed rule says
  "At the end of a player's turn") and not as a component action, one slice per turn
  (`TransientFlags::EXPEDITION_CLAIMED`); the technology-specialty slice asks which planet pays
  when there are several (`expedition_exhaust_planet`); the system pick is kind `system` and, when
  the generated map has no planetless system (its filler is planet systems only), offers the
  neutral systems (`thunders_edge::fallback_systems`); the tie-break labels name the faction.
  Games played under FULL without the flag (the simulator, selfplay, training) keep the old
  component action and choices.
- Start preset `expedition` (`ti4_host::preset`): the switch on, four slices claimed by the other
  seats, the first seat able to pay the other two. For tests and screenshots (`FP-thunders-edge-expedition`).

## Adding the next gate

1. Raise `RULES_VERSION` in state.rs and add `pub const RULES_<NAME>: u32 = <new>;`.
2. Branch the changed decision on `state.rules_version >= RULES_<NAME>`; keep the old code path
   verbatim for lower versions (see `infiltrate_legacy`, `destroy_rival_structures` call order).
3. Test both: the new behaviour at `RULES_VERSION`, the old one with `state.rules_version = 0` (or
   the previous version), and a replay of a log recorded under the old version
   (`a_legacy_log_with_an_infiltrate_offer_replays_identically` in game.rs).
4. Run the recovery preflight (`deploy/public/deploy.sh --preflight-only --ref <head>`): every game
   that recovered before must still recover. Games in progress keep their stored version; only new
   games get the latest.

Do not use it for bug fixes that a replay cannot observe (a view, a label, a preview that is not
hashed), only for changes of offers, results or event order.

Version 20 = Nova Seed aftermath (`fix-muaat-supernova-tile`, `RULES_NOVA_SEED_AFTERMATH`). The Muaat hero replaces the active system's tile in the MOVEMENT_FINISHED window, but `Game::finish_tactical_inner` had captured the old system id and the pre-edit map: the invasion, space cannon, production (Magmus Reactor's PRODUCTION 5) and blockade steps then ran on a tile that no longer holds anything, so the fleet that moved in was ignored. From 20 the game replays the recorded map edits onto its own map right after that window and the rest of the step uses `state.active_system`. Below 20: unchanged. Also (view only, all versions): `ti4_host::map::with_recorded_edits` applies the recorded Swap and Replace edits to the `map_tiles` of every `BoardView`, so the client draws the supernova (and a Creuss swap) where it now stands; before, `map_tiles` stayed the setup tiles and the units of system 81 had no tile to be drawn on.

Version 24 = leaked event secrets (`fix-brave-the-void`, `RULES_LEAKED_EVENT_SECRET`). Classified Document Leaks moves the elected secret into `revealed_objectives`, but a secret written about an event (Brave the Void, Be the first/last..., Unveil Flagship, ...: everything `secrets::feat_for` names) has no board position to check, only a feat of the combat or turn that triggered it, so `objectives::satisfied` found no requirement and nobody could ever score it (seen in feedback fb_1792660696_13de7b73: a ground combat won on Cormund in the gravity rift, Brave the Void public, never offered). From 24 such an objective keeps its printed timing (owner's ruling: an event-driven secret scores when the event happens, unlike a normal public objective): `secrets::scoreable_event` offers a revealed objective, beside the held secrets, to every player who did its feat in that exact occurrence and has not scored it yet, in the same occurrence-scoped window (one objective per player per combat). It stays on the table, so each player can score it once. It is never met in the status window. Below 24: unchanged.

Version 25 = Minister of Industry production window (`ui-minister-industry-production`, `RULES_MINISTER_INDUSTRY_WINDOW`). The law's "units in that system may use their PRODUCTION abilities" after a space dock is placed now runs the ordinary `production::resolve` window (batch Produce units dialog: capacity, unit limits, payment). Below 25: a loop of single-unit `produce_one` questions up to the system's capacity; older logs replay unchanged. (22-24 are taken by other branches.)

Version 26 = Berekar Berekon in the production dialog (`winnu-agent-production`, `RULES_WINNU_AGENT_PRODUCTION`). The Winnu agent ("When 1 or more of a player's units use PRODUCTION: you may exhaust this card to reduce the combined cost of the produced units by 2") was only a reaction window after the tactical action's `PRODUCTION_USED` event: shown before the production question, so the player could not see what it would save, and never opened at all for Warfare, Construction and Minister of Industry production (`production::resolve_timed` emits no event). From 26 the owner's own use of PRODUCTION carries a `production_agent` option (`exhaust_agent|winnuagent`, "Exhaust Berekar Berekon: -2 cost") inside the production question, before the first purchase of the use and only for a unit-driven use (not for production by an ability). Taking it exhausts the card, adds 2 to the use's discount pool and asks the question again with every build priced accordingly; it is also offered when nothing is affordable yet but the 2 would bring a build within reach. The reaction window stays for another player's production (and for Ssruu's copy); the owner's own production no longer opens it. `resolve_timed` also clears the stale `production_discount_remaining` of an earlier tactical action. The batch protocol has an `exhaust_agent` production step; the rule-bot takes the offer before buying (as it took the old reaction). Below 26: unchanged (reaction window, no option), older logs replay identically.

Version 27 = Mirage frontier card (`fix-mirage-frontier`, `RULES_MIRAGE_FRONTIER`). The Mirage card ("Place the Mirage planet token in this system. Gain the Mirage planet card and ready it") is a frontier card, and a frontier draw has no planet; the handler only took "this system" from the explored planet, so it was never placed and the exploration read "could not be resolved" (seen in feedback fb_1792780920_789d5f36 and fb_1792481963_af8187ea). From 27 `explore_frontier` hands the token's system to the draw, and Mirage is placed there, controlled and readied by the explorer. Below 27: unchanged (unresolved), older logs replay identically.

Version 28 = Plagiarize owned technologies (`RULES_PLAGIARIZE_OWNED`). Plagiarize offered every non-faction technology of a neighbour, including ones the paying player already owned; picking one stalled the card (run s1-06-0159). From 28 the options skip technologies the player already has. Below 28: unchanged, older logs replay identically.

Version 29 = movement routes (`engine-movement-routes`, `RULES_MOVEMENT_ROUTES`). A ship that moves more than 1 system (or has any detour) had its route picked by the engine alone (breadth first, fewest systems), so a plain move through a gravity rift hid the safe Gravity Drive move around it. From 29 the movement choice carries `details.routes`: for each move option with more than one route, up to `MAX_ROUTES` (5) routes, route 0 being exactly the route the engine used before (the default), then routes that differ in what they do on the way (rift exits, wormhole hops, anomalies, units to pick up), including a route that needs Gravity Drive or the Ionian Fuel Refinery when it avoids rifts the cheaper routes cannot. A route is answered by the option id plus `|r<k>` (k from 1; the plain id is the default, so a client or bot that does not choose gets the old result). The chosen route is the one the cargo window, the rift dice, the wormhole count and the SHIP_MOVED event are computed on, and a route that needs a boost spends it. Below 29: no `details.routes`, no suffixed ids, older logs replay identically; the rule-bot always takes the default.

Version 30 = the official action deck (`card-p1-fixes`, `RULES_OFFICIAL_ACTION_DECK`, card audit I01). The corpus has three Veto records (`veto`, `veto3`, `veto4`, all source `base`), and setup deals every action-card record in scope, so a game's deck had 142 cards (122 without Thunder's Edge) and three Vetos; every printed deck in `decks.json` has one Veto (`action_cards_te` 140, `action_cards_pok` 120). From 30 `deck::drop_unofficial_action_cards` takes `veto3` and `veto4` out of the deck before every draw (`action_cards::draw`, the status-phase draw, the Politics and Keleres Rider fallbacks); the other cards keep their shuffled order and no other deck or die moves. It is done at the draw and not in setup because setup runs before a host sets the game's version (a resumed offline game rebuilds its setup and only then gets its stored version), so setup cannot know which deck the game plays. The host's action-card facts count the deck without them (`deck::action_deck_len`). Below 30: the 142-card deck, older logs replay identically.

Version 31 = Galactic Crisis Pact (`card-p1-fixes`, `RULES_CRISIS_PACT`, card audit I02). The directive's target is "Elect Strategy Card", for which `vote::outcomes` returned no candidate, so it was discarded on reveal in every game and its effect arm was empty. From 31 its candidates are the game's strategy cards in initiative order (`state.card_initiative`; the vote options and rider predictions are labelled with the card's name, `vote::outcome_label`), and when it resolves each player, the speaker first and then clockwise, is asked the elected card's ordinary secondary question without a token cost (`strategy::crisis_pact_choice`: the same options, `details.kind` `strategy_secondary` with `costs_token` false and no `played_by`/`tokens_left`, prompt "Galactic Crisis Pact: perform the <card> secondary without spending a command token"; Leadership keeps its purchase question). A seat is not asked when the secondary could do nothing for it (the follower window's own gate) or, for Leadership, when it cannot afford a token; a yes runs `strategy_cards::secondary`. The card's clause about command tokens "placed by the ability" has nothing to apply to: no secondary the engine resolves places a token. Below 31: discarded on reveal, older logs replay identically.

Version 32 = Classified Document Leaks (`card-p1-fixes`, `RULES_CLASSIFIED_LEAKS`, card audit I03). The law's target is "Elect Scored Secret Objective (When this agenda is revealed, if there are no scored secret objectives, discard this card and reveal another agenda...)", and `vote::outcomes` returned no candidate in every state, so it was discarded on reveal even with secrets scored and its effect (`laws::classified_leak`, the `classified` arm) never ran. From 32 its candidates are the secret objectives any player has scored (`scored_objectives`) that are not already public, sorted, labelled with the objective's name; with none it is still discarded and replaced as at 14. The elected secret becomes a public objective as the effect code already did (and RULES_LEAKED_EVENT_SECRET, 24, governs scoring an event-written one). Below 32: discarded on reveal, older logs replay identically.

Version 33 = Covert Legislation (`card-p1-fixes`, `RULES_COVERT_LEGISLATION`, card audit I04). Its target is the printed rule ("When this agenda is revealed, the speaker draws the next card in the agenda deck but does not reveal it ... the speaker reads the eligible outcomes aloud ... The other players vote for these outcomes as if they were outcomes of this agenda"), which `vote::outcomes` read as For/Against, and its effect arm was empty: a plain vote that did nothing. From 33, when it is revealed `Game::draw_covert_agenda` takes the top card of the agenda deck face down into `GameState::covert_agenda` (not written while empty) and Covert Legislation's outcomes are that card's; a drawn card with no eligible outcome is discarded and the next drawn, and with an empty deck Covert is discarded and replaced as an agenda with nothing to elect. The vote is held on Covert Legislation (`agenda_in_play` and `details.agenda` stay Covert; option labels and planet locations follow the hidden card, `vote::voted_agenda`); only the speaker's vote decisions carry the hidden card as display-only `details.covert_agenda`. When the vote closes the hidden agenda is resolved with the winning outcome as if it had been voted on (law enacted, effect, elected-player feat), `COVERT_AGENDA_RESOLVED:<agenda>:<outcome>` is logged and it is listed in `agenda_log` after Covert. A Veto/Quash/Political Favor on Covert discards the face-down card with it. The agenda phase queues its two agendas before the first is revealed, so the face-down card is the one after them. Below 33: the plain For/Against vote, older logs replay identically.

Version 34 = Demilitarized Zone exploration (`card-p1-fixes`, `RULES_DMZ_EXPLORATION`, card audit I05). The Prophecy of Kings cultural card `dmz` ("Return all structures on this planet to your reinforcements. Then, return all ground forces on this planet to the space area. Attach: Units cannot be committed to, produced on, or placed on this planet. During the agenda phase, this planet's planet card can be traded as part of a transaction.") attached a record with no modifiers and did nothing else. From 34 `exploration::demilitarize` removes the structures on the planet (a Titans PDS counts as a structure) and moves its other ground forces to the system's space area, and `laws::planet_is_demilitarized` (which invasion, production and placement already ask for the base agenda Demilitarized Zone) is true for a planet carrying the `dmz` attachment. Not done: trading the planet card in an agenda-phase transaction (transactions do not carry planet cards), and no capacity check is made for the ground forces moved to space. Below 34: attach only, older logs replay identically.

Version 35 = base-game Diplomacy (`card-p1-fixes`, `RULES_BASE_DIPLOMACY`, card audit I09). The `base_game` strategy-card set's Diplomacy (`base2`) prints "Then, ready each exhausted planet you control in that system" (the chosen system), but the primary was dispatched by name to the Prophecy of Kings resolution ("ready up to 2 exhausted planets you control", anywhere, two forced questions). From 35 `base2` readies every exhausted planet the player controls in the chosen system, without a question. Its secondary prints the same as the PoK one and is unchanged. The `base_game` set is still not offered by the lobby (`ti4_host::setup::card_set::OFFERED`). Below 35: the PoK resolution, older logs replay identically.

Version 36 = Ixthian Artifact and Parley as printed (`core-rv36`, `RULES_CRATER_PARLEY`; alpha reports fb_1793193205 and fb_1792786598; string-engine bugs S6 and S7 in `docs/STRING_ENGINE_BUGS.md`). Ixthian Artifact, For: a roll of 6-10 lets each player (speaker first, clockwise) research up to two technologies (free, prerequisites apply, the agenda is the source of the question, a decline ends the player's researches); a roll of 1-5 destroys every unit in the Mecatol Rex system and three units, of the player's choice, of each player in every system beside it (a new question `ixthian_artifact_destroy_unit`, one unit per answer; asked only when the player holds more than three units there and they are not all alike). Parley: the committed units are all of them -- the card returns every unit the commit step landed on the planet and the commit step ends, so the invader cannot land again (`Invasion::step_commits`). Below 36: the string behaviour (every ship without Sustain Damage destroyed everywhere and the research deferred; only the last committed unit returned). Only the newest version is played (`MIN_SUPPORTED_RULES_VERSION` is `RULES_VERSION`), so the core carries the printed behaviour without a branch; the string engine keeps its old code as the (wrong) oracle for these two cards.

Version 37 = declarations before Sabotage (`core-mcts-sabotage-1`, `RULES_DECLARE_BEFORE_SABOTAGE`, user decision 2026-11-15; `docs/MCTS_SABOTAGE.md`). A played action card's player answers the card's own questions (targets, modes, amounts, up to the first die, emitted event or question of another seat) BEFORE `ACTION_CARD_PLAYED` is announced, so the Sabotage / Instinct Training / Watcher windows open after the targets are known and immediately before the effect; a cancelled card applied nothing. `rules::action_cards::announce::Announce::declare` (a scratch run of the effect; the real effect takes the declared answers). Below 37: the windows first, unchanged. Unlike 36, the core carries both orders and `MIN_SUPPORTED_RULES_VERSION` is 36, so games and answer logs of 36 still play and replay at 36 (owner to confirm). The string engine keeps the old order.
