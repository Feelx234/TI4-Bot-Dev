//! Tunable numbers of the rule bot, for optimisation runs.
//!
//! The defaults are the crate's constants, so without an override the bot decides exactly as it
//! always did. An override is **per thread** ([`set`], [`with`]): a self-play worker installs
//! the configuration of the bot it plays before each game, which lets a baseline and a candidate
//! share one process. The server and the browser never call [`set`] and so always run the
//! defaults. Keys are the lower-case names of the constants (see [`KEYS`]); [`Tuning::set_key`]
//! parses `key=value`.

use std::cell::Cell;

macro_rules! tuning {
    ($( $field:ident : $ty:ty = $default:expr, $doc:literal; )*) => {
        /// The tunable numbers. `Default` is the shipped bot.
        #[derive(Debug, Clone, Copy, PartialEq)]
        pub struct Tuning { $( #[doc = $doc] pub $field: $ty, )* }

        impl Default for Tuning {
            fn default() -> Self { Self { $( $field: $default, )* } }
        }

        /// Every key accepted by [`Tuning::set_key`], with its default and meaning.
        pub const KEYS: &[(&str, &str)] = &[ $( (stringify!($field), $doc), )* ];

        impl Tuning {
            /// Set one value from text.
            ///
            /// # Errors
            /// A message for an unknown key or a value that does not parse.
            pub fn set_key(&mut self, key: &str, value: &str) -> Result<(), String> {
                if key == "bot_version" {
                    // Every number of that version (later keys still override).
                    let version: u32 =
                        value.trim().parse().map_err(|e| format!("{key}={value}: {e}"))?;
                    *self = for_version(version);
                    return Ok(());
                }
                match key {
                    $( stringify!($field) => {
                        self.$field = value.trim().parse().map_err(|e| format!("{key}={value}: {e}"))?;
                        Ok(())
                    } )*
                    _ => Err(format!("unknown tuning key '{key}' (known: {})",
                        KEYS.iter().map(|k| k.0).collect::<Vec<_>>().join(", "))),
                }
            }

            /// `(key, value)` of every field, as text.
            #[must_use]
            pub fn entries(&self) -> Vec<(&'static str, String)> {
                vec![ $( (stringify!($field), self.$field.to_string()), )* ]
            }
        }

        $( #[doc = $doc] #[must_use] pub fn $field() -> $ty { CURRENT.with(|c| c.get().$field) } )*
    };
}

tuning! {
    win_margin: f64 = crate::WIN_MARGIN, "ln strength ratio a fight must reach to be taken";
    retreat_margin: f64 = crate::RETREAT_MARGIN, "matchup below which a space combat is retreated from";
    mecatol_bonus: f64 = crate::MECATOL_BONUS, "extra worth of Mecatol Rex while the custodians token is on it";
    activation_threshold: f64 = crate::ACTIVATION_THRESHOLD, "least worth of a system to steer activation";
    eager_worth: f64 = crate::EAGER_WORTH, "worth that always gets a tactical action before the strategic one";
    accept_net: f64 = crate::ACCEPT_NET, "least engine-estimated value for accepting a trade";
    min_idle_ground: i64 = crate::MIN_IDLE_GROUND, "ground forces kept waiting at docks";
    rich_resources: f64 = crate::RICH_RESOURCES, "spendable resources from which production is slot-limited";
    fleet_tokens_wanted: i32 = crate::FLEET_TOKENS_WANTED, "fleet pool size kept before tokens go elsewhere";
    expansion_rounds: u32 = crate::EXPANSION_ROUNDS, "opening rounds played for planets above all";
    plenty_resources: i64 = crate::PLENTY_RESOURCES, "spendable resources from which a dock is worth a token";
    enough_tokens: i32 = crate::ENOUGH_TOKENS, "tactic plus strategy tokens beyond which Leadership buys no more";
    objective_round: u32 = crate::objectives::OBJECTIVE_ROUND, "round from which the objective layer plays";
    complete_value: f64 = crate::objectives::COMPLETE_VALUE, "worth per point of an objective completed by an action";
    progress_value: f64 = crate::objectives::PROGRESS_VALUE, "worth of progress toward an objective";
    deny_value: f64 = crate::objectives::DENY_VALUE, "worth of denying a rival about to win";
    deny_within: i32 = 4, "points from winning at which a rival is denied";
    objectives_enabled: bool = true, "false: the objective layer (round 3 on) is switched off for every seat";
    faction_plans_enabled: bool = true, "false: the faction plans (research order, production weights, preferred card) are off";
    short_bonus: f64 = crate::faction_plans::SHORT_BONUS, "production weight of a unit the faction plan is short of";
    upgraded_bonus: f64 = crate::faction_plans::UPGRADED_BONUS, "production weight of an upgraded unit";
    vote_rule: bool = true, "v2: agenda votes, Politics' speaker and agenda placement by rule (answers.rs)";
    casualty_rule: bool = true, "v2: sustain damage whenever possible, least valuable casualty first";
    ground_rule: bool = false, "v2: troops only for the free lift of its ships (glut at lift + 2)";
    empty_fight_rule: bool = false, "v2: rounds 1-2, no fight that takes no planet away from its own systems";
    mecatol_rival_bonus: f64 = 4.0, "v2: extra worth of Mecatol Rex while a rival holds it";
    planner_weight: f64 = 1.0, "v2: production weight per point of an objective within planner_gap that more of a unit meets";
    planner_gap: f64 = 5.0, "v2 (v4 default 5; v1-v3: 3): steps short within which the planner weighs an objective";
    progress_gap: f64 = 2.0, "steps short within which progress toward an objective is worth activating for";
    nebula_margin: f64 = 0.0, "v2: extra matchup needed to attack a fleet in a nebula (defender +1)";
    home_guard: bool = false, "v2: no warship leaves home when the rest could not hold it against a fleet a rival can bring";
    plans_v2: bool = true, "v2: reworked plans of the weakest factions (yssaril, l1z1x, nekro, hacan, arborec)";
    rift_caution: bool = false, "v2: outside a fight, no move that exits a gravity rift (a 30% loss per rift)";
    no_support_trade: bool = false, "greedy-lane staging (off in every bot version, set by the harness flag --no-support-trade; docs/MCTS_GREEDY_VALUE.md): the seat never proposes, accepts or answers a trade that moves a Support for the Throne in either direction, so no victory point changes hands by trade";
    leadership_multi: bool = false, "staging for the next bot version (off in every bot version, set by the harness flag --rule-leadership-multi; docs/MCTS_RULEBOT_LEADERSHIP.md): the seat answers a Leadership token purchase with the product count of ti4_rule_bot::multi_answer (several tokens) instead of the one-atom answer (0 or 1 token)";
    sftt_rule: bool = false, "v2: never give away a Support for the Throne (a victory point) in a trade";
    end_turn_rule: bool = false, "v2: end the turn when nothing else is wanted; always use a legendary planet's end-of-turn ability";
    secondary_rule: bool = false, "v2: from round 3, Diplomacy/Trade/Construction/Politics secondaries only with a spare token and where they pay";
    misc_rule: bool = true, "v2: ready the best planet, retreat to own systems, Trade replenishes nobody";
    starting_tech_rule: bool = true, "v3: the starting technology of Winnu, Argent and the Keleres is chosen by the faction plan (v2: at random)";
    r1_trade: bool = false, "v3: round 1 Trade for the factions whose guides open with it (nekro, ghost, cabal, empyrean, titans)";
    r1_tech: bool = true, "v3: round 1 Technology first for arborec, naalu, l1z1x";
    r1_leadership: bool = false, "v3: round 1 Leadership high for muaat, mahact, cabal";
    r1_diplomacy: bool = false, "v3: round 1 Diplomacy high for xxcha";
    winnu_mecatol: bool = false, "v3: the Winnu take Mecatol Rex without the six influence (Blood Ties), worth more (Reclamation)";
    letnev_armada: bool = false, "v3: the Letnev keep two fewer fleet tokens (Armada of Fire)";
    lift_rule: f64 = 0.0, "v3: weight slope for transports while more ground forces idle at docks than ships can lift";
    adjacent_bonus: f64 = 0.0, "v3: worth per own system next to a system whose planets it can take";
    tech_hunt: f64 = 0.0, "v3: the Nekro: worth per rival technology it lacks in a fight it takes (Technological Singularity)";
    tech_pick_rule: bool = true, "v3: a stolen or copied technology by the seat's order; the Nekro always use Technological Singularity";
    nekro_tech: bool = false, "v3 (off again in v4): the Nekro draft Technology first in every round (its research is three command tokens)";
    plan_off: i64 = 0, "v3: 1 = no faction plan for ghost, hacan, empyrean, naaz, winnu (they win least in self-play)";
    empyrean_rule: bool = false, "v3: the Empyrean allow Aetherpassage only to themselves";
    home_last_ship: bool = false, "v3: from round 3 the last warship does not leave home while a rival fleet could reach it";
    r1_tech2: bool = false, "v3: round 1 Technology first for winnu, sardakk, argent (no starting technology in this engine)";
    influence_early: f64 = 0.0, "v3: extra worth per influence of a planet in rounds 1-3 while the custodians token stands";
    early_margin: f64 = 0.0, "v3: extra matchup needed for a fight in rounds 1-2";
    mecatol_early: f64 = 0.0, "v3: extra worth of Mecatol Rex in rounds 2-3 while the custodians token is on it";
    ground_margin: f64 = 0.0, "v3: extra ground forces for an invasion, as a share of the defenders' hit points";
    bw_enabled: bool = true, "v4: backward planning (backward/): plans per objective, weighed with Mecatol/Imperial, steers activation and the Imperial draft";
    bw_round: u32 = 3, "v4: first round of backward planning";
    bw_threshold: f64 = 0.35, "v4: expected VP the best plan must reach, else the default logic plays unchanged";
    bw_steer: f64 = 6.0, "v4: activation worth per expected VP of a chosen plan, for the systems on its route";
    bw_likely: f64 = 0.5, "v4: probability from which a plan counts as likely (Imperial synergy)";
    bw_imperial_bonus: f64 = 0.4, "v4: expected VP added to each likely public plan while two are likely (Imperial scores the second)";
    bw_payment_discount: f64 = 0.5, "v4: share of a spend-N objective's value dropped (easy to score unsteered)";
    bw_token_cost: f64 = 0.15, "v4: expected VP charged per command token a plan uses";
    bw_resource_cost: f64 = 0.05, "v4: expected VP charged per resource a plan spends";
    bw_mecatol: bool = true, "v4: the Mecatol Rex / Imperial plan competes with the objective plans";
    bw_mecatol_weight: f64 = 1.0, "v4: scale of the Mecatol plan's points";
    bw_prep_build: bool = true, "v4: prep layer, build: a production (dock, Construction, Warfare secondary) adds what the activation lacks, then act";
    bw_prep_warfare: bool = true, "v4: prep layer, Warfare move: Warfare's extra activation gathers ships beside Mecatol Rex, then act";
    bw_prep_tech_range: bool = true, "v4: prep layer, technology range: a movement technology brings the ships in reach, then act";
    bw_prep_tech_strength: bool = true, "v4: prep layer, technology strength: a combat/upgrade technology wins the Mecatol fight, then act";
    bw_build_weight: f64 = 3.0, "v4: production weight added to a unit type a chosen backward plan wants built";
    bw_card_weight: f64 = 8.0, "v4: draft score per expected VP of a strategy card a chosen backward plan wants";
    bw_fleet_shape: bool = false, "v4: planners of the fleet-shape group: fleet in one system, flagship placement, ground pile (with bw_enabled)";
    bw_territory: bool = true, "v4: planners of the territory group (with bw_enabled)";
    bw_fleet: bool = true, "v4: planners of the fleet group (with bw_enabled)";
    bw_payment: bool = true, "v4: planners of the spend group (with bw_enabled)";
    bw_technology: bool = true, "v4: planners of the technology group (with bw_enabled)";
    bw_combat: bool = true, "v4: planners of the combat and other group (with bw_enabled)";
    bw_combat_abilities: bool = true, "v4 (B): planners of the ability secrets (uf, baf, fwp, mew; with bw_enabled)";
    bw_agenda: bool = true, "v4 (B): the agenda secrets' votes and planner (dtd, dp; with bw_enabled)";
    bw_holdings: bool = true, "v4 (B): the holding secrets' hooks and planner (fsn, dhw, sb; with bw_enabled)";
    bw_ttfd: bool = true, "v4 (B): a PDS on or beside Mecatol Rex for Turn Their Fleets to Dust (with bw_enabled)";
    bw_production: bool = true, "v4 (B): planners of the production secrets (gamf, mtm, pem; with bw_enabled)";
    mecatol_guard: bool = false, "v5 candidate (off in v1-v4): the warships on a held Mecatol Rex stay while they deter the fleet a rival can bring (no activation counts them as movable, no move takes them away)";
    mecatol_imperial_priority: bool = false, "v5 candidate (off in v1-v4): a seat that holds Mecatol Rex (or could take it) drafts an unclaimed Imperial before anything else, and plays it at once when it holds it";
    agenda_value: bool = false, "v5: every agenda outcome valued for the seat (agenda_vote.rs); a small margin is no opinion";
    agenda_budget: bool = false, "v5: cast only the votes that make the outcome likely, keep planets for the second agenda";
    agenda_riders: bool = false, "v5: rider cards played only when the outcome is predictable and the seat's votes are not needed";
    agenda_rival_weight: f64 = 0.5, "v5: weight of the rivals' change in an outcome's value (agenda_value)";
    agenda_min_margin: f64 = 1.5, "v5: value points the best outcome must lead by, else no opinion (agenda_value)";
    agenda_rival_share: f64 = 0.6, "v5: chance that a rival without an opinion votes against the seat";
    agenda_second_prior: f64 = 2.0, "v5: assumed stake of an unknown second agenda, in value points (agenda_budget)";
    rider_min_p: f64 = 0.7, "v5: least probability that the predicted outcome wins for a rider to be played (agenda_riders)";
    muaat_keeps_note: bool = false, "v6 (off in v1-v5): a Muaat seat never gives away its Fires of the Gashlai (the War Sun technology note) in a transaction: it refuses proposals that take it and never proposes it";
    rift_risk: bool = false, "v6 (off in v1-v5): gravity-rift risk model (docs/BOT_GRAVITY_RIFT.md): a ship whose route exits a rift (30% loss per rift, cargo too) moves only when the worth it adds beats the expected loss; safe ships and cheap ones first";
    rift_gain_scale: f64 = 1.0, "v6 (rift_risk): resources one point of activation worth is taken to be (a planet pays for several rounds); gain = scale * worth added";
    rift_margin: f64 = 3.0, "v6 (rift_risk): the gain must beat the expected loss times this";
    rift_flagship_weight: f64 = 1.0, "v6 (rift_risk): extra weight on the cost of a flagship or war sun that would cross a rift (irreplaceable: one per seat)";
    agenda_second_vote: bool = false, "v6 (off in v1-v5): on the second agenda of a phase voting is free (nothing follows it, the planets ready next round), so the seat votes for any outcome it values: the no-opinion threshold falls to agenda_second_min_margin (agenda_vote.rs)";
    agenda_second_min_margin: f64 = 0.05, "v6: value points the best outcome must lead by on the second agenda, else no opinion (agenda_second_vote)";
    land_all: bool = false, "v5 (off in v1-v4): the landing step commits every ground force aboard to a planet of the system (never leaves them in space)";
    xxcha_peace_accords: bool = false, "v7 staging (off in v1-v6; docs/BOT_XXCHA.md): Peace Accords never declines and annexes the worthiest planet (planet_worth, a technology specialty a little more; ties to the first offered)";
    xxcha_quash: bool = false, "v7 staging (off in v1-v6): Quash is declined unless the revealed agenda's forecast value for the seat is at most -quash_threshold and the strategy pool keeps a token (-quash_last_threshold when the pool would be empty)";
    quash_threshold: f64 = 8.0, "v7 staging (xxcha_quash): value points (a victory point is 10) the forecast must lose for a Quash that keeps a strategy token";
    quash_last_threshold: f64 = 30.0, "v7 staging (xxcha_quash): value points the forecast must lose for a Quash that spends the last strategy token";
    xxcha_agent_rule: bool = false, "v7 staging (off in v1-v6): Ggrocuto Rinn is never used (not even by the random fallback) while no planet of the seat is exhausted, so no rival planet is readied; its infantry removal only ever takes a rival's infantry";
    xxcha_commander: bool = false, "v7 staging (off in v1-v6): an Xxcha seat values influence more while Elder Qanoj is locked (unlock: 12 influence controlled) and every planet a little more once it is unlocked (one more vote each)";
    commander_free_infantry: bool = false, "leaderfix staging (off in every version; docs/MCTS_LEADERFIX.md): the reaction of Claire Gibson (Sol commander, `solcommander:GROUND_COMBAT_STARTED`) is always accepted (a free infantry; the core offers it only on a controlled planet with infantry left)";
    jolnar_commander_reroll: bool = false, "leaderfix staging (off in every version): Agnlan Oln's per-die reroll question is accepted exactly for a die that misses (like the Munitions rule), declined for a hit";
    capacity_removal_rule: bool = false, "v9 heuristic (off in v1-v8; docs/MCTS_HEURISTICS.md): over capacity the seat removes the cheapest unit (value table; fighters weigh more while hostile ships share the system, ground forces while the planet is contested)";
    other_rerolls: bool = false, "v9 heuristic (off in v1-v8): Fire Team and the Crown of Thalnos (relic, law) per die and War Funding answered by rule instead of by chance (misses only; Thalnos only for cheap units; War Funding always)";
    legendary_rule: bool = false, "v9 heuristic (off in v1-v8): the legendary planets' offer and follow-ups answered by rule (every ability used but the Galactic Council; targets by planet worth); also the end-turn question of a rule seat ends the turn";
    window_cards: bool = false, "v9 heuristic (off in v1-v8): an action card in a reaction window is played only when its effect is positive there (per-card table in heuristics.rs); unknown cards are kept";
    sabotage_sees_targets: bool = false, "v9 staging (off in v1-v8; docs/MCTS_SABOTAGE2.md; acts with window_cards): at rules 37 the windows of a played action card (Sabotage, Instinct Training, the Watcher) read the card's declared target from the trigger: never an own card, cancel what clearly hurts the seat or helps a leading rival a lot, keep the cancel for the expensive effects; a card that declares nothing keeps the name list";
    commander_influence_weight: f64 = 0.5, "v7 staging (xxcha_commander): extra planet worth per influence while Elder Qanoj is locked";
    commander_vote_worth: f64 = 0.5, "v7 staging (xxcha_commander): extra worth of every planet once Elder Qanoj is unlocked";
    prod_tg_pay: bool = false, "v7 staged production knob (docs/MCTS_PRODUCTION_STAGE0.md, off): from round prod_tg_round on a bill is paid with trade goods before planets";
    prod_tg_round: u32 = 3, "v7 staged (prod_tg_pay): first round of the trade-good spending";
    prod_ground_cap: i64 = 0, "v7 staged production knob (off = 0): from this many own ground forces on the board a ground force loses most of its weight in the production pick";
    prod_slot_fill: bool = false, "v7 staged production knob (off): with resources to spare (rich) a non-fighter ship weighs 25 % more per slot, so free slots take capital ships first";
    prod_dock_activation: bool = false, "v7 staged production knob (off): when the action pick would otherwise pass or play a card, a seat with a tactic token and 5 spare resources activates one more dock system of its own for production";
    prod_dock_spare: i64 = 5, "v7 staged (prod_dock_activation): spare resources a dock activation needs";
    lead_min_buy: i32 = 0, "Leadership staging (0 in every version; docs/MCTS_RB_TOKENS.md): tokens a purchase always buys while the influence pays for them, whatever enough_tokens, lead_saving and the Mecatol reserve say";
    lead_mecatol_reserve: i64 = 6, "Leadership staging (6 in every version): influence a purchase keeps back while Mecatol Rex is in reach (the custodians' six)";
    lead_saving: bool = true, "Leadership staging (true in every version): no token bought while a round-1 build plan saves its planets (reserved resources, transport plan, Warfare secondary to come)";
    lead_reserve_fix: bool = false, "Leadership staging (off in every version): the Mecatol reserve applies only when it could still pay the custodians this round (influence before the purchase at least the reserve, no Blood Ties)";
    close_first: bool = false, "v10 item 1 (off in v1-v9; docs/MCTS_RB_V10.md): from the objective round, while no public objective is met, an activation that alone meets one (or a secret) is taken before any strategic action, and that system is the one activated; a research that meets one is taken first, the Technology secondary is followed for it";
    reserve_round: bool = false, "v10 item 2 (off in v1-v9): the bought-objective reserve also binds the Leadership purchase count, the payments (planets the price needs are paid last) and every production; it is kept all action phase";
    imperial_ready_bonus: f64 = 12.0, "v10 item 3 (12 in v1-v9, 6 in v10): draft score of Imperial while a public objective is met (its primary scores one at once)";
    imperial_yield: bool = false, "v10 item 3 (off in v1-v9): no imperial_ready_bonus while a rival that holds Mecatol Rex still drafts after the seat (Imperial is its point)";
    mecatol_retake: bool = false, "v10 item 3 (off in v1-v9): a Mecatol Rex held by a rival counts as takeable (Imperial draft and play) when an activation now would win it (fight won, ground forces enough, a tactic token)";
    mecatol_camp: bool = false, "v10 item 4 (off in v1-v9): the mecatol_camper head's scoring on the rule bot: Imperial +6 at the draft while holding Mecatol Rex, +2 for activating Mecatol Rex when the seat lands there or holds it";
    marvel_flagship: bool = false, "v10 item 5 (off in v1-v9): while Engineer a Marvel is revealed and unscored and no own flagship or war sun is on the board, a dock system with the flagship's cost spare is worth an activation (complete_value) and its production builds the flagship first";
    raise_fleet_pool: i32 = 0, "v10 item 5 (0 = off in v1-v9, 5 in v10): fleet pool kept while Raise a Fleet is revealed and unscored";
}

/// The rule bot's behaviour version that new games play. Version 1 is the bot before the
/// `v2:` knobs, version 2 the bot before the `v3:` knobs, version 3 adds them, version 4 adds the `v4:` knobs (backward planning) and changes `planner_gap` and `nekro_tech`; a saved offline game records the
/// version it was played with (`ti4_wasm::host_setup::Setup::bot_version`) and is resumed with it.
pub const BOT_VERSION: u32 = 6;

/// The highest version [`for_version`] knows: version 6 ([`v6`]) is the current bot that new games play ([`BOT_VERSION`]), version 5
/// ([`v5`]) the one before it; the `Tuning::default()` table stays version 4.
pub const MAX_BOT_VERSION: u32 = 6;

/// The tuning of bot version `version` (1 to 6, and 7 = the staging table [`v7`]; anything else: version 6).
///
/// Version 1 is written out in full (every field, no `..`), so a new knob cannot slip into it
/// with a changed default: the compiler asks for its version-1 value. Version 2 is version 1 plus
/// the `v2:` knobs, again named field by field; it takes every `v3:` knob from version 1 (off).
#[must_use]
pub fn for_version(version: u32) -> Tuning {
    match version {
        1 => v1(),
        2 => v2(),
        3 => v3(),
        4 => Tuning::default(),
        5 => v5(),
        7 => v7(),
        8 => v8(),
        9 => v9(),
        10 => v10(),
        _ => v6(),
    }
}

/// The shipped bot: the tuning of [`BOT_VERSION`] (what new games, the server bots and the
/// self-play harness play unless told otherwise). `Tuning::default()` is version 4.
#[must_use]
pub fn current() -> Tuning {
    for_version(BOT_VERSION)
}

/// Version 5 (the current bot from 2026-10-17 to 2026-10-21): version 4 plus the
/// knobs decided for it. The agenda decisions keep no memory between decisions (they are a pure
/// function of the observation, so undo / rewind / resume replay them; docs/BOT_AGENDA_VOTING.md). Members: `land_all` (the
/// landing step commits every ground force aboard) and the three agenda-voting knobs
/// `agenda_value`, `agenda_budget`, `agenda_riders` (docs/BOT_AGENDA_VOTING.md). Other candidate
/// knobs are NOT in it yet, pending decisions: `mecatol_guard` and `mecatol_imperial_priority`
/// (branch fb-muaat-warsun).
#[must_use]
pub fn v5() -> Tuning {
    Tuning {
        land_all: true,
        agenda_value: true,
        agenda_budget: true,
        agenda_riders: true,
        ..Tuning::default()
    }
}

/// Version 6, the **current bot** ([`BOT_VERSION`], user decision 2026-10-21): version 5 plus `muaat_keeps_note`
/// (a Muaat seat keeps Fires of the Gashlai out of every transaction), `rift_risk` (the gravity-rift
/// risk model, docs/BOT_GRAVITY_RIFT.md) and `agenda_second_vote` (the second agenda of a phase is
/// voted on whenever the seat has any opinion).
#[must_use]
pub fn v6() -> Tuning {
    Tuning {
        muaat_keeps_note: true,
        rift_risk: true,
        agenda_second_vote: true,
        ..v5()
    }
}

/// Version 7, **staging only** (not shipped: [`BOT_VERSION`] and [`MAX_BOT_VERSION`] stay 6, so the
/// browser host refuses it): version 6 plus the Xxcha fixes of 2026-11-08 (docs/BOT_XXCHA.md): Peace
/// Accords takes the worthiest planet, Quash only against a clearly bad agenda, Ggrocuto Rinn never
/// readies a rival's planet, and the Elder Qanoj unlock is steered for. Reached through
/// `bot_version=7` in the self-play harness and `--bot-version 7` in the MCTS lab binaries.
#[must_use]
pub fn v7() -> Tuning {
    Tuning {
        xxcha_peace_accords: true,
        xxcha_quash: true,
        xxcha_agent_rule: true,
        xxcha_commander: true,
        ..v6()
    }
}

/// Version 8, **staging only** (user decision 2026-11-15; [`BOT_VERSION`] and [`MAX_BOT_VERSION`] stay 6, the browser host refuses it): version 7 plus the leader
/// fixes of `docs/MCTS_LEADERFIX.md`: `commander_free_infantry` (Claire Gibson's free infantry is always accepted) and `jolnar_commander_reroll` (Agnlan Oln's
/// reroll only for a missed die). It applies to every rule-bot answer of the table: the rule-bot seats, the rule answers inside net seats and the search forks.
/// The harness flag `--leaders off` (after `--bot-version 8`) restores the version-7 answers, `--leaders on` switches them on in another version.
#[must_use]
pub fn v8() -> Tuning {
    Tuning {
        commander_free_infantry: true,
        jolnar_commander_reroll: true,
        ..v7()
    }
}

/// The four heuristic knobs of [`v9`] (`--heuristics on|off` of the MCTS binaries, `docs/MCTS_HEURISTICS.md`).
pub const HEURISTIC_KNOBS: &[&str] = &["capacity_removal_rule", "other_rerolls", "legendary_rule", "window_cards"];

/// The value of one knob of this thread's tuning, as text (`None`: no such key).
#[must_use]
pub fn entry(key: &str) -> Option<String> {
    CURRENT.with(|c| c.get().entries().into_iter().find(|(k, _)| *k == key).map(|(_, v)| v))
}

/// Version 9, **staging only** (user decision 2026-11-15; [`BOT_VERSION`] and [`MAX_BOT_VERSION`] stay 6, the browser host refuses it): version 8 plus the four
/// heuristics of `docs/MCTS_HEURISTICS.md` for asks that were a coin flip: the unit lost over capacity (`capacity_removal_rule`), the other rerolls
/// (`other_rerolls`), the legendary planets (`legendary_rule`, with the end-turn question of a rule seat) and the action cards of the reaction windows
/// (`window_cards`). The harness flag `--heuristics off` (after `--bot-version 9`) restores the version-8 answers, `--heuristics on` switches them on in another version.
#[must_use]
pub fn v9() -> Tuning {
    Tuning {
        capacity_removal_rule: true,
        other_rerolls: true,
        legendary_rule: true,
        window_cards: true,
        sabotage_sees_targets: true,
        ..v8()
    }
}

/// The knobs of [`v10`] by item (docs/MCTS_RB_V10.md): `(item, key, v10 value)`; the bench arms switch one item on top of version 9.
pub const V10_ITEMS: &[(u8, &str, &str)] = &[
    (1, "close_first", "true"),
    (2, "reserve_round", "true"),
    (2, "lead_reserve_fix", "true"),
    (5, "marvel_flagship", "true"),
    (5, "raise_fleet_pool", "5"),
];

/// The item 3 and 4 knobs, staged but NOT in [`v10`]: their 480-seed arms lowered the rule bots' VP (docs/MCTS_RB_V10.md). `--bot-set`
/// with these values reproduces those arms.
pub const V10_DROPPED: &[(u8, &str, &str)] = &[
    (3, "mecatol_imperial_priority", "true"),
    (3, "imperial_ready_bonus", "6"),
    (3, "imperial_yield", "true"),
    (3, "mecatol_retake", "true"),
    (4, "mecatol_guard", "true"),
    (4, "mecatol_camp", "true"),
];

/// Version 10, **staging only** (user decision 2026-11-17: items 1-5 of `docs/STUDY_OBJECTIVES.md`, of which items 1, 2 and 5 are kept;
/// [`BOT_VERSION`] and [`MAX_BOT_VERSION`] stay, the browser host refuses it): version 9 plus every knob of [`V10_ITEMS`]: the closing
/// activation or research first, the bought-objective reserve kept all round (and the Leadership `lead_reserve_fix`), the flagship for
/// Engineer a Marvel and five fleet tokens for Raise a Fleet. Items 3 and 4 ([`V10_DROPPED`]) stay staged knobs. Reached through
/// `bot_version=10` in the self-play harness and `--bot-version 10` in the MCTS binaries.
#[must_use]
pub fn v10() -> Tuning {
    let mut t = v9();
    for (_, key, value) in V10_ITEMS {
        t.set_key(key, value).expect("a v10 knob");
    }
    t
}

/// Version 3: version 2 plus the `v3:` knobs (`tech_pick_rule`, `r1_tech`, `nekro_tech`). The `v4:`
/// knobs (backward planning, `planner_gap` 5, no `nekro_tech`) are named here with their old values
/// so a later default cannot change a version-3 game.
fn v3() -> Tuning {
    Tuning {
        starting_tech_rule: true,
        tech_pick_rule: true,
        r1_tech: true,
        nekro_tech: true,
        planner_gap: 3.0,
        bw_enabled: false,
        bw_prep_build: false,
        bw_prep_warfare: false,
        bw_prep_tech_range: false,
        bw_prep_tech_strength: false,
        bw_combat_abilities: false,
        bw_agenda: false,
        bw_holdings: false,
        bw_ttfd: false,
        bw_production: false,
        ..v2()
    }
}

fn v2() -> Tuning {
    Tuning {
        deny_within: 4,
        vote_rule: true,
        casualty_rule: true,
        mecatol_rival_bonus: 4.0,
        planner_weight: 1.0,
        plans_v2: true,
        misc_rule: true,
        ..v1()
    }
}

fn v1() -> Tuning {
    Tuning {
        win_margin: crate::WIN_MARGIN,
        retreat_margin: crate::RETREAT_MARGIN,
        mecatol_bonus: crate::MECATOL_BONUS,
        activation_threshold: crate::ACTIVATION_THRESHOLD,
        eager_worth: crate::EAGER_WORTH,
        accept_net: crate::ACCEPT_NET,
        min_idle_ground: crate::MIN_IDLE_GROUND,
        rich_resources: crate::RICH_RESOURCES,
        fleet_tokens_wanted: crate::FLEET_TOKENS_WANTED,
        expansion_rounds: crate::EXPANSION_ROUNDS,
        plenty_resources: crate::PLENTY_RESOURCES,
        enough_tokens: crate::ENOUGH_TOKENS,
        lead_min_buy: 0,
        lead_mecatol_reserve: 6,
        lead_saving: true,
        lead_reserve_fix: false,
        close_first: false,
        reserve_round: false,
        imperial_ready_bonus: 12.0,
        imperial_yield: false,
        mecatol_retake: false,
        mecatol_camp: false,
        marvel_flagship: false,
        raise_fleet_pool: 0,
        objective_round: crate::objectives::OBJECTIVE_ROUND,
        complete_value: crate::objectives::COMPLETE_VALUE,
        progress_value: crate::objectives::PROGRESS_VALUE,
        deny_value: crate::objectives::DENY_VALUE,
        deny_within: crate::objectives::DENY_WITHIN,
        objectives_enabled: true,
        faction_plans_enabled: true,
        short_bonus: crate::faction_plans::SHORT_BONUS,
        upgraded_bonus: crate::faction_plans::UPGRADED_BONUS,
        vote_rule: false,
        casualty_rule: false,
        ground_rule: false,
        empty_fight_rule: false,
        mecatol_rival_bonus: 0.0,
        planner_weight: 0.0,
        planner_gap: 3.0,
        progress_gap: 2.0,
        nebula_margin: 0.0,
        home_guard: false,
        plans_v2: false,
        rift_caution: false,
        sftt_rule: false,
        no_support_trade: false,
        leadership_multi: false,
        end_turn_rule: false,
        secondary_rule: false,
        misc_rule: false,
        starting_tech_rule: false,
        r1_trade: false,
        r1_tech: false,
        r1_leadership: false,
        r1_diplomacy: false,
        winnu_mecatol: false,
        letnev_armada: false,
        lift_rule: 0.0,
        adjacent_bonus: 0.0,
        tech_hunt: 0.0,
        tech_pick_rule: false,
        nekro_tech: false,
        plan_off: 0,
        empyrean_rule: false,
        home_last_ship: false,
        r1_tech2: false,
        influence_early: 0.0,
        early_margin: 0.0,
        mecatol_early: 0.0,
        ground_margin: 0.0,
        bw_enabled: false,
        bw_round: 3,
        bw_threshold: 0.35,
        bw_steer: 6.0,
        bw_likely: 0.5,
        bw_imperial_bonus: 0.4,
        bw_payment_discount: 0.5,
        bw_token_cost: 0.15,
        bw_resource_cost: 0.05,
        bw_mecatol: true,
        bw_mecatol_weight: 1.0,
        bw_prep_build: false,
        bw_prep_warfare: false,
        bw_prep_tech_range: false,
        bw_prep_tech_strength: false,
        bw_build_weight: 3.0,
        bw_card_weight: 8.0,
        bw_fleet_shape: false,
        bw_territory: true,
        bw_fleet: true,
        bw_payment: true,
        bw_technology: true,
        bw_combat: true,
        bw_combat_abilities: false,
        bw_agenda: false,
        bw_holdings: false,
        bw_ttfd: false,
        bw_production: false,
        mecatol_guard: false,
        mecatol_imperial_priority: false,
        agenda_value: false,
        agenda_budget: false,
        agenda_riders: false,
        agenda_rival_weight: 0.5,
        agenda_min_margin: 1.5,
        agenda_rival_share: 0.6,
        agenda_second_prior: 2.0,
        agenda_second_vote: false,
        agenda_second_min_margin: 0.05,
        rider_min_p: 0.7,
        land_all: false,
        muaat_keeps_note: false,
        rift_risk: false,
        rift_gain_scale: 1.0,
        rift_margin: 3.0,
        rift_flagship_weight: 1.0,
        xxcha_peace_accords: false,
        xxcha_quash: false,
        quash_threshold: 8.0,
        quash_last_threshold: 30.0,
        xxcha_agent_rule: false,
        xxcha_commander: false,
        commander_free_infantry: false,
        jolnar_commander_reroll: false,
        capacity_removal_rule: false,
        other_rerolls: false,
        legendary_rule: false,
        window_cards: false,
        sabotage_sees_targets: false,
        commander_influence_weight: 0.5,
        commander_vote_worth: 0.5,
        prod_tg_pay: false,
        prod_tg_round: 3,
        prod_ground_cap: 0,
        prod_slot_fill: false,
        prod_dock_activation: false,
        prod_dock_spare: 5,
    }
}

thread_local! {
    static CURRENT: Cell<Tuning> = Cell::new(for_version(BOT_VERSION));
}

thread_local! {
    /// Places (bit per seat index) whose rule bot buys Leadership tokens by the product count although the global knob `leadership_multi` is off
    /// (the harness seat flag `rule:lm`, per table).
    static LEAD_MULTI_PLACES: Cell<u8> = const { Cell::new(0) };
}

/// Set the places of [`LEAD_MULTI_PLACES`] for this thread (one table).
pub fn set_lead_multi_places(mask: u8) {
    LEAD_MULTI_PLACES.with(|g| g.set(mask));
}

/// Whether the rule bot of seat index `place` buys by the product count (knob on for all, or the place flagged).
#[must_use]
pub fn lead_multi_for(place: usize) -> bool {
    leadership_multi() || (place < 8 && LEAD_MULTI_PLACES.with(|g| g.get()) >> place & 1 == 1)
}

thread_local! {
    /// Seat gate of the staged production knobs: 0 = ungated (every seat), 1 = gated and closed, 2 = gated and open (the seat under test
    /// is deciding). Set by the MCTS harness (`ti4_mcts::prodplan::ProdAgent`) so that a knob changes ONE seat, not the three rule bots.
    static GATE: Cell<u8> = const { Cell::new(0) };
}

/// Gate the staged production knobs to one seat: `None` = ungated, `Some(open)` = gated, open while the seat under test decides.
pub fn set_gate(gate: Option<bool>) {
    GATE.with(|g| g.set(match gate { None => 0, Some(false) => 1, Some(true) => 2 }));
}

/// Whether a staged production knob that is `flag` acts now (see [`set_gate`]).
#[must_use]
pub fn knob(flag: bool) -> bool {
    flag && GATE.with(|g| g.get() != 1)
}

/// Whether a gate is installed (the harness must open it around the seat's decisions).
#[must_use]
pub fn gated() -> bool {
    GATE.with(|g| g.get() != 0)
}

/// Install `tuning` for this thread.
pub fn set(tuning: Tuning) {
    CURRENT.with(|c| c.set(tuning));
}

/// The tuning of this thread.
#[must_use]
pub fn get() -> Tuning {
    CURRENT.with(Cell::get)
}

/// Run `f` with `tuning` installed, then restore the previous one.
pub fn with<T>(tuning: Tuning, f: impl FnOnce() -> T) -> T {
    let before = get();
    set(tuning);
    let out = f();
    set(before);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_the_constants_and_keys_parse() {
        assert!((win_margin() - crate::WIN_MARGIN).abs() < f64::EPSILON);
        let mut t = Tuning::default();
        t.set_key("win_margin", "0.9").unwrap();
        assert!(t.set_key("nope", "1").is_err());
        with(t, || assert!((win_margin() - 0.9).abs() < f64::EPSILON));
        assert!((win_margin() - crate::WIN_MARGIN).abs() < f64::EPSILON);
    }

    /// The Leadership purchase knobs (docs/MCTS_RB_TOKENS.md) keep the purchase of every version as it was.
    #[test]
    fn leadership_purchase_knobs_are_off_in_every_version() {
        for v in 1..=9 {
            let t = for_version(v);
            assert_eq!(t.enough_tokens, crate::ENOUGH_TOKENS, "v{v}");
            assert_eq!((t.lead_min_buy, t.lead_mecatol_reserve, t.lead_saving, t.lead_reserve_fix), (0, 6, true, false), "v{v}");
        }
    }

    /// The v10 knobs (docs/MCTS_RB_V10.md) keep versions 1-9 as they were; version 10 is version 9 plus exactly those knobs.
    #[test]
    fn v10_knobs_are_off_in_versions_1_to_9_and_on_in_10() {
        for v in 1..=9 {
            let t = for_version(v);
            assert!(!t.close_first && !t.reserve_round && !t.imperial_yield && !t.mecatol_retake && !t.mecatol_camp && !t.marvel_flagship, "v{v}");
            assert!(!t.mecatol_guard && !t.mecatol_imperial_priority && !t.lead_reserve_fix, "v{v}");
            assert!((t.imperial_ready_bonus - 12.0).abs() < f64::EPSILON && t.raise_fleet_pool == 0, "v{v}");
        }
        let v10 = for_version(10);
        assert!(v10.close_first && v10.reserve_round && v10.lead_reserve_fix && v10.marvel_flagship && v10.raise_fleet_pool == 5);
        // Items 3 and 4 were dropped after their arms (docs/MCTS_RB_V10.md): staged, off in v10.
        assert!(!v10.imperial_yield && !v10.mecatol_retake && !v10.mecatol_imperial_priority && !v10.mecatol_guard && !v10.mecatol_camp);
        assert!((v10.imperial_ready_bonus - 12.0).abs() < f64::EPSILON);
        let back = Tuning { close_first: false, reserve_round: false, lead_reserve_fix: false, marvel_flagship: false, raise_fleet_pool: 0, ..v10 };
        assert_eq!(back, for_version(9), "v10 = v9 + the item knobs only");
        let mut dropped = v10;
        for (_, key, value) in V10_DROPPED {
            dropped.set_key(key, value).unwrap();
        }
        assert_ne!(dropped, v10, "the dropped knobs are real knobs");
        let mut t = Tuning::default();
        t.set_key("bot_version", "10").unwrap();
        assert_eq!(t, v10);
        assert_eq!(BOT_VERSION, 6, "the shipped version does not move");
    }

    #[test]
    fn bot_version_key_sets_that_version() {
        let mut t = Tuning::default();
        t.set_key("bot_version", "1").unwrap();
        assert_eq!(t, for_version(1));
        assert_eq!(for_version(4), Tuning::default());
        assert!(!for_version(1).vote_rule && !for_version(1).casualty_rule);
        assert!(
            for_version(2).vote_rule && !for_version(2).r1_tech && !for_version(2).tech_pick_rule
        );
        assert!(
            for_version(3).r1_tech
                && for_version(3).tech_pick_rule
                && for_version(3).nekro_tech
                && !for_version(2).nekro_tech
        );
        assert!(
            for_version(3).nekro_tech
                && !for_version(3).bw_enabled
                && (for_version(3).planner_gap - 3.0).abs() < f64::EPSILON
                && !for_version(3).bw_ttfd
        );
        let v4 = for_version(4);
        assert_eq!(v4, Tuning::default());
        assert!(!v4.land_all && for_version(5).land_all);
        assert!(!v4.agenda_value && !v4.agenda_budget && !v4.agenda_riders);
        assert!(
            for_version(5).agenda_value
                && for_version(5).agenda_budget
                && for_version(5).agenda_riders
        );
        assert_eq!(
            Tuning {
                land_all: false,
                agenda_value: false,
                agenda_budget: false,
                agenda_riders: false,
                ..for_version(5)
            },
            v4
        );
        assert_eq!(
            Tuning {
                muaat_keeps_note: false,
                rift_risk: false,
                agenda_second_vote: false,
                ..for_version(6)
            },
            for_version(5)
        );
        assert!(for_version(6).muaat_keeps_note && !for_version(5).muaat_keeps_note);
        assert!(for_version(6).rift_risk && !for_version(5).rift_risk && !for_version(1).rift_risk);
        assert_eq!(for_version(9), v9());
        assert_eq!(for_version(11), for_version(6));
        assert_eq!(Tuning { capacity_removal_rule: false, other_rerolls: false, legendary_rule: false, window_cards: false, sabotage_sees_targets: false, ..v9() }, v8());
        for v in 1..=8 {
            let t = for_version(v);
            assert!(!t.capacity_removal_rule && !t.other_rerolls && !t.legendary_rule && !t.window_cards && !t.sabotage_sees_targets, "the v9 heuristics are off in v{v}");
        }
        assert!(for_version(9).capacity_removal_rule && for_version(9).other_rerolls && for_version(9).legendary_rule && for_version(9).window_cards);
        for k in HEURISTIC_KNOBS {
            assert!(for_version(9).entries().iter().any(|(key, v)| key == k && v == "true"), "{k}");
        }
        assert_eq!(for_version(7), v7());
        assert_eq!(for_version(8), v8());
        assert!(for_version(8).commander_free_infantry && for_version(8).jolnar_commander_reroll && !for_version(7).commander_free_infantry);
        assert_eq!(Tuning { commander_free_infantry: false, jolnar_commander_reroll: false, ..v8() }, v7());
        for v in 1..=7 {
            assert!(!for_version(v).no_support_trade, "no_support_trade is off in v{v}");
        }
        for v in 1..=MAX_BOT_VERSION {
            let t = for_version(v);
            assert!(
                !t.xxcha_peace_accords && !t.xxcha_quash && !t.xxcha_agent_rule && !t.xxcha_commander
                    && !t.commander_free_infantry && !t.jolnar_commander_reroll,
                "the v7 staging knobs are off in v{v}"
            );
        }
        assert_eq!(
            Tuning {
                xxcha_peace_accords: false,
                xxcha_quash: false,
                xxcha_agent_rule: false,
                xxcha_commander: false,
                ..for_version(7)
            },
            for_version(6)
        );
        assert!(!v4.nekro_tech && v4.tech_pick_rule && v4.r1_tech);
        assert!((v4.planner_gap - 5.0).abs() < f64::EPSILON);
        assert!(v4.bw_enabled && v4.bw_prep_build && v4.bw_prep_warfare && v4.bw_agenda);
        assert!(v4.bw_prep_tech_range && v4.bw_prep_tech_strength && v4.bw_combat_abilities);
        assert!(v4.bw_holdings && v4.bw_ttfd && v4.bw_production);
        assert!(!v4.bw_fleet_shape);
    }
}
