# Rule bot v10: items 1-5 of the objectives study (staging)

Branch `core-mcts-rb-v10-1` (off `core-mcts-diversity-1`, with `core-mcts-rb-tokens-1` and `study-objectives-1` merged), 2026-11-17.
User decision (Felix 2026-11-17): implement items 1-5 of `docs/STUDY_OBJECTIVES.md` so the rule bots play more like humans (about 7
combined VP per round, games ending in round 5-6).

## What was built

Every item is a staged knob in `crates/ti4-rule-bot/src/tuning.rs` whose default is the v9 behaviour (versions 1-9 unchanged: test
`v10_knobs_are_off_in_versions_1_to_9_and_on_in_10`; 48 reference games replayed answer-identical on the new binary).
`tuning::V10_ITEMS` lists the knobs per item; `for_version(10)` = v9 plus them (`--bot-version 10` in the MCTS binaries, `bot_version=10`
in the self-play driver; `set_bot_version` accepts 7-10). `BOT_VERSION` / `MAX_BOT_VERSION` do not move (the browser host refuses 10),
no RULES_VERSION change, no engine change, nothing about the live alpha changes.

| item | knobs (v10 value) | where | what |
|---|---|---|---|
| 1 closing action first | `close_first` (true) | `objectives::pick_action`, `pick_activation`, `pick_research`, new `closes`, `research_closes` | from round 3, while nothing of a category (public / secret) is met: an activation that alone meets an objective is taken before any strategic action and is the system activated; the Technology primary is played when a research is one short (two with the primary); a research that meets an objective is the pick, ahead of the backward planner |
| 2 bought-objective reserve | `reserve_round` (true), `lead_reserve_fix` (true) | `multi_answer` (purchase count, payment set), `objectives::pick_action`, `ti4-engine-search` `RuleBotAgent::pick` | the reserve also binds the Leadership purchase count (spare influence), every payment is answered with the whole set the bot picks (the planets the price needs paid last) instead of one atom the engine fills, and a Lead-from-the-Front style token reserve blocks every activation that does not close an objective |
| 3 Imperial draft rule | `mecatol_imperial_priority` (true), `imperial_ready_bonus` (6; v9 12), `imperial_yield` (true), `mecatol_retake` (true) | `objectives::card_score`, `mecatol_takeable`, `mecatol_retakeable`, `mecatol_holder_drafts_later`, `pick_action` (hold Imperial) | holder of Mecatol drafts and plays Imperial first; the "public met" draft bonus halved and dropped while a rival on Mecatol still drafts; a rival-held Mecatol counts as takeable when an activation now wins it |
| 4 Mecatol guard + camper | `mecatol_guard` (true), `mecatol_camp` (true) | `mecatol_surplus` (existing), `mecatol_camp_bonus`, `card_score` | the garrison stays while it deters; the `mecatol_camper` head's scores: +2 activation worth for Mecatol when landing there or reinforcing it, Imperial +6 at the draft while holding it |
| 5 Marvel flagship, Raise a Fleet pool | `marvel_flagship` (true), `raise_fleet_pool` (5) | `marvel_open`, `marvel_dock`, `marvel_build` (production first pick), `objectives::system_value`, `fleet_wanted` | Engineer a Marvel open and no own flagship/war sun: a dock with the flagship's cost spare is worth `complete_value` and its production builds the flagship first; Raise a Fleet open: fleet pool kept at 5 |

Item 2 diagnosis (new read-only tool `crates/ti4-mcts/src/bin/reserve_trace.rs`, 48 v9 games): of 169 seat-rounds that start with a
reserve, the reserve was lost (objective no longer affordable, not scored) mostly after the seat's own Leadership purchase (~20), its own
tactic-token spend on a Lead-from-the-Front style reserve (~11) and production payments (~10); after the fix the Leadership loss fell to
3 and the token loss to 0.

Unit tests (targeted, `cargo test -p ti4-rule-bot --lib v10`): `v10_closes_counts_a_newly_met_objective_only_in_an_empty_category`,
`v10_close_first_researches_the_technology_that_meets_an_objective`, `v10_close_first_activates_the_system_that_meets_an_objective`,
`v10_the_purchase_keeps_the_bought_objectives_influence`, `v10_imperial_draft_score_yields_to_a_rival_on_mecatol_and_camps`,
`v10_a_rivals_mecatol_rex_is_takeable_with_the_retake_knob`, `v10_the_camper_bonus_is_for_mecatol_rex_only`,
`v10_raise_a_fleet_keeps_five_fleet_tokens_only_with_the_knob`, `v10_the_flagship_is_built_for_engineer_a_marvel`, and the version test
above. The whole `ti4-rule-bot` lib suite passes (221), and `ti4-engine-search`'s taken-memory tests.

RESULTS_PLACEHOLDER
