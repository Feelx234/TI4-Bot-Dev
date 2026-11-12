# MCTS goal heads: ten additional weird opponents (design, phase 1)

Branch `core-mcts-goalheads-1` (cut from `core-mcts-rulebot-leadership-1`). Purpose (user 2026-11-12): DIVERSITY in the opponents the MCTS nets
train and are benched against, not better bots; "as long as it's decent it goes into the mix". Decent = no errors, finishes games, at least
about 15 % win share against 3 rule bots v7 (all-rule table: 25 %), and the head's counter visibly different from the normal bot.
Not in this document: land grab (agent A, framework), Mecatol camper (B), home invasion (C).

STATUS: design only. The framework interface (agent A, branch `core-mcts-goalbots-1`, doc `docs/MCTS_GOALBOTS.md`) did not exist when this was
written (`git log` of that branch: unknown revision). Everything below about the hook is therefore an ASSUMPTION to be re-checked in phase 2.

## 0. Grounding (what the code gives a head)

* The tree decides 13 kinds (`ti4-mcts-features/src/kind.rs`): Draft (strategy card pick), Menu (action menu: tactical, strategic, pass, component
  actions), Closing, Activate (tactical activation, also TE Warfare's free one), Move (one hull per ask), Score, Imperial, PeaceAccords, AgentPlanet,
  AgentInfantry, Secondary (follow a secondary, Crisis Pact), Research (which technology), Construct (where a structure goes).
* Everything else is answered by the rule bot through `RuleBotAgent::decide` (`ti4-engine-search/src/agent.rs`): production windows
  (`produce_unit` runs), payments, placements, the Leadership token purchase, the token split, retreats, hits assignment, agenda votes.
* Seat-level non-tree levers that already exist and need NO rule-bot edit: `ProdAgent` (`ti4-mcts/src/prodplan.rs`) wraps a seat, finds a production
  WINDOW, enumerates its legal purchase BUNDLES (`enumerate`, `classify`, `parse_label`) and plays a chosen one; `ChooseSpec` (`choose.rs`) picks a
  bundle or a Leadership purchase by 1-ply afterstate value with a margin and linear option weights (`prodw`, `leadw`); `lead=product|plain` set the
  token count. A goal head's non-tree behaviour should reuse that wrapper: replace the "value of the afterstate" by the goal value (plus the head's
  bundle features). No change to the rule bot, none to the core.
* The goal value is read from the typed core state (`ti4-engine-core::state`, `query::{board,fleet,economy,tech,objectives,reach,seats}`): units per
  type and system, planets controlled, trade goods and commodities, tokens per pool, technologies owned, objectives scored, strategy cards held and
  used, pass flags and pass order.
* Assumed framework hook (A's design decides the names): a head is one file implementing a trait with (a) `value(pos, seat) -> f32`, the hand-coded
  goal value, evaluated on a short lookahead (the search with the goal value in place of the net value, with probability `gp` per decision, else the
  normal search), and optionally (b) `bias(kind, option) -> f32`, an additive option score on chosen tree kinds (prior shaping), and (c)
  `produce(window) -> bundle score` for the seat-level production script. A head implements only what it needs; the registry is one line.

## 1. The ten heads, ranked by diversity value x ease

Effort = lines of Rust for the head file + tests (framework excluded). "Engine gap risk" = the chance that the core lacks a rule the head leans on
(the rule: no bails except Thunder's Edge; TE is off the table).

| # | head | diversity | ease | decent? | effort |
|---|---|---|---|---|---|
| 1 | `doom` dreadnought doom stack | high (heavy ships, few units) | very easy | likely decent | 120 lines, 0.5 d |
| 2 | `swarm` fighter maxing, upgraded carriers | very high (fighter spam, capacity) | easy | decent-ish | 180 lines, 1 d |
| 3 | `warsun` war sun rush | very high | medium (tech path) | risky, slow start | 220 lines, 1.5 d |
| 5 | `frontline_pds` PDS II at the frontline (was turtle) | high (structures at the border) | easy | weak-to-ok | 170 lines, 1 d |
| 4 | `explorer` exploration and relic hunter (was banker) | very high (an unused card layer) | medium | weak-to-ok | 180 lines, 1.5 d |
| 6 | `starve` Leadership withholder | very high (pass-order play) | hard (timing) | unknown, likely ok | 250 lines, 2 d |
| 7 | `raider` many cheap ships, weak planets | high | medium | ok | 200 lines, 1.5 d |
| 8 | `techrush` technology rush | medium-high | easy | ok | 140 lines, 1 d |
| 9 | `leech` secondary follower (Diplomacy/Politics/Tech) | medium (the strategy-card layer) | easy | likely decent | 130 lines, 1 d |
| 10 | `factory` production-first / dock spammer | medium | medium (production script) | ok | 190 lines, 1.5 d |

Note: the table row numbers keep the first ranking; the implementation order of section 3 decides (frontline_pds is 5th there).

Considered and dropped: flagship rusher (merged into `doom`: a flagship is just the best heavy ship; separate head would be the same counter);
Xxcha peace/voting (faction-gated: only 1 of the 4 table factions, PeaceAccords/AgentPlanet kinds only; folded into `leech` as an optional
Diplomacy bias); secret-objective hunter (affects only Score + Draft, needs a per-objective condition evaluator, overlaps `frontline_pds` and `techrush`
objectives; revisit if a slot frees); Construction/PDS fortress (the old home-side `turtle`, replaced by `frontline_pds`).

### 1. `doom` : dreadnought doom stack
* Playstyle: builds dreadnoughts (and the flagship) first, keeps them in one fleet that moves together and attacks only systems where the stack
  wins big; few, expensive ships, cruisers and fighters only as capacity filler.
* Goal value: `sum(dreadnought*3 + flagship*4 + cruiser*1 ...)` hull-weight in the largest single-system fleet (query `fleet`), plus `0.5 *
  planets` so it still expands; penalty when ships are spread (stack share of all ships below 0.6).
* Kinds: Draft (prefer Warfare/Technology/Construction), Activate (systems adjacent to the stack, enemy-held with the lowest defender strength),
  Move (all hulls to the stack's system: bias toward joining), Research (Dreadnought II, Sustain/Assault upgrades), Closing/Menu unchanged.
* Non-tree: production = dreadnoughts when cost fits, else save (production script: bundle score = dreadnought count, then capacity); token
  split unchanged.
* Metric: `dn_built` per game, `stack_max` (max hull weight in one system at each round end), average attackers per invasion.
* Strength: decent (heavy fleets are strong against the rule bot's mixed fleets). Gap risk: low (all in core). Separable: one file, one line.

### 2. `swarm` : fighter maxing with upgraded carriers
* Playstyle: researches Fighter II, Carrier II and capacity techs (Carrier II capacity 6, Fleet Logistics-style), builds carriers and fills them to the
  brim with fighters; fights with sheer count and uses fighters (no cost to capacity limits for space-dock supply notwithstanding) as the main damage.
* Goal value: `fighters + 2*carriers_with_capacity_used + 3*(fighter II) + 2*(carrier II) + capacity_used_ratio`; supply cap term (do not overbuild
  beyond the 10/12 limits: supply is a legality check the core enforces).
* Kinds: Research (Fighter II, Carrier II, Cybernetics, Advanced Carrier, Integrated Economy), Draft (Technology, Warfare, Construction), Move
  (fighters ride on carriers: bias toward movements keeping carriers loaded), Activate (reach, with weak-defence targets), Secondary (follow Technology).
* Non-tree: production script buying "2x fighter" bundles (two per resource-cost slot) and carriers; `prodw` style linear weights on bundle features
  (fighters up, dreadnoughts down). Placement/capacity stay with the rule bot (it already fills capacity).
* Metric: `fighters_peak`, `fighter_share` of built units (counter: units built by type), `carrier2_round`.
* Strength: decent-ish; Fighter II and capacity cost three tech picks early, so a slow first three rounds. Gap risk: medium (Fighter II
  without a carrier-bound capacity corner cases; ground-force transport uses capacity too: check that fighters cannot starve infantry transport).
* Separable: one file, one line; no core change.

### 3. `warsun` : war sun rush
* Playstyle: follows the Technology path to War Sun (needs the four prerequisites: Plasma Scoring/Magen-style yellow-red-blue combination per the card
  data in `generated/technologies.rs`), then builds war suns at every dock it owns and sends them as a single doom fleet.
* Goal value: `4*war_suns + 1.5*(war sun prerequisites owned, capped at the requirement) + 0.3*docks + 0.5*planets`; zero war sun before the tech
  means the value reads the prerequisite count only.
* Kinds: Research (prerequisite order: the tech tree's shortest path to War Sun given owned colours; the biggest influence), Draft (Technology
  first, Construction/Warfare second), Secondary (follow Technology), Activate/Move (stack the war suns, as `doom`), Construct (docks on high
  resource planets).
* Non-tree: production script = war sun whenever affordable, else save the commodities (do NOT spend on cruisers); the cost (12) means saving across
  turns, which the existing "tree decides nothing" production loop would otherwise spend: the script is the essential part.
* Metric: `warsun_round` (first built), `warsuns_built`, `tech_path_progress` (prerequisites at the end of round 3).
* Strength: risky (a slow start and a 12-cost unit); expect near the 15 % line, partly because of its very big late fleet. Gap risk: medium (War
  Sun tech data present; engine's war sun handling in production and in combat, `query/neutral.rs`/`units.rs`, confirm sustain and 3-dice
  combat with the first measure). Separable: one file; the tech-path function lives inside it.

### 5. `frontline_pds` : PDS II (Deep Space Cannon) at the frontline (replaces `turtle`, user 2026-11-12; position 5 in the order)
* Playstyle: researches PDS II early (technology `PDSII`, prerequisites 1 red + 1 yellow in `generated/technologies.rs`; its ability is the engine's
  `deepSpaceCannon` unit field in `generated/units.rs`: the PDS fires its space cannon at ships in ADJACENT systems too, which is the point of
  placing it at the border) and builds PDS on planets near the frontline instead of at home; a small defensive fleet covers the PDS and takes
  border planets.
* Goal value: `sum over own PDS of w(d)` with `w = 2.0` at distance 1 from the nearest enemy fleet or enemy-held system (hop distance by `query/reach`),
  `1.2` at 2, `0.4` at 3 or more (home PDS count little), `+1.5` for PDS II owned, `+0.5*border planets held`, `-2*(PDS lost)`, `+0.7*VP`.
  The frontline proxy: systems at hop distance <= 2 from an enemy fleet or an enemy home system, recomputed each round.
* Kinds: Construct (the main lever: the Construction primary and secondary PlaceStructure asks go to frontline planets, PDS before docks),
  Research (PDSII first when red+yellow prerequisites are in reach; then the missing prerequisite), Draft (Construction, then Technology), Menu
  and Secondary (Construction primary/secondary, Technology secondary), Activate/Move (modest: only systems adjacent to an own PDS or a
  border planet, ships end the turn in or next to a PDS system), Closing (pass early when nothing to do).
* Non-tree: production script favours cheap defensive hulls (carriers, fighters, cruisers) in the dock systems nearest the frontline; unchanged otherwise.
* Metric: `pds_by_dist` (own PDS count by hop distance 1, 2, 3+ to the nearest enemy, at each round end), `pds2_round`, space cannon shots and hits by the
  seat's PDS per game (`sc_shots`, `sc_hits`; taken from the combat log of the result line if the event is there, else a counter added to the head).
* Strength: weak-to-ok; the PDS shots add free damage to every defence, attackers pay. Engine coverage risk: low-medium. Check in the first
  measure: (a) the Construct asks list non-home planets as PlaceStructure options for primary AND secondary, (b) the core resolves space cannon
  from an ADJACENT system for PDS II (`rules/combat/mod.rs`, `kernel/ability.rs`; if only same-system cannon fire exists the head still works on
  same-system defence but its Deep Space part is dead), (c) the PDS limit (6 in supply) and one-PDS-per-planet limit are enforced and visible to the filter.
* Separable: one file; hop distances come from the existing `query/reach`; no core change.

### 4. `explorer` : exploration and relic hunter (replaces `banker`, user 2026-11-12; position 6 in the order)
* Playstyle: sends cheap ships and a few ground forces to explore every unexplored planet and frontier system in reach (planet traits give explore
  cards, relic fragments, attachments), collects relic fragments to craft relics, and plays the attachment/relic lottery rather than fighting for
  position. Picked over the other candidates because nothing else in the twelve touches the explore/relic layer at all (`state/explore.rs`,
  `query/explore.rs`, `query/relic.rs`), so its games differ in cards, not just in ship mix.
* Goal value: `explored planets*1.0 + relic fragments*1.5 (cultural/hazardous/industrial/unknown sets: bonus for matching sets) + relics held*3 +
  attachments on own planets*0.7 + planets*0.5 + 0.7*VP`; `-` for ships lost.
* Kinds: Activate (systems with unexplored planets, frontier tokens, or an own landing target: the main lever), Move (the explorer ships and one
  infantry carrier), Draft (Exploration-friendly cards: Warfare/Politics/Imperial less, Construction/Technology), Research (propulsion: Gravity Drive,
  Light-Wave Deflector, anything raising move/reach), Secondary (Technology/Construction), Menu (component actions: relic use, crafting).
* Non-tree: production script cheap movers (cruisers, carriers with a few infantry); relic-use asks and fragment crafting are answered by the
  rule bot unless the first measure shows they get skipped.
* Metric: `explores` per game, `fragments_end`, `relics_crafted`, `attachments_placed`, `frontier_explored`.
* Strength: weak-to-ok (some VP via relic effects like Shard of the Throne, Crown of Emphidia); decent only if the explore lottery gets played well.
  Engine coverage risk: medium (explore decks, relic effect coverage, the TE-off card set; exploration events with hidden effects. Check which
  relic effects are implemented in `rules/` before the first run and list the dead ones in the doc).
* Separable: one file reading `query/explore.rs` and `query/relic.rs`; no core change.

### 6. `starve` : Leadership withholder
* Playstyle: picks the Leadership strategy card but delays its strategic action until the opponents have passed, so the enemies' strategy
  tokens cannot be spent on the follow-up; it then takes the primary and its own secondary token purchase (tokens come with a multi-count
  purchase), starving enemy token pools of the Leadership secondary.
* Goal value: `own_strategy_tokens*1 + own_command_tokens*0.5 - sum(enemy tokens remaining at the time the card is played)*0.8*(card played
  after >= 2 enemies passed) + 0.7*VP`; most of its effect is the timing, not the value.
* Kinds: Draft (Leadership at priority), Menu (the key lever: while Leadership is ready and fewer than 2 enemies have passed, prefer tactical
  actions or other component actions over the strategic action; once enemies have passed, play it; late rule: play before the round ends,
  do not lose the card), Closing (do not pass while Leadership unused), Secondary (follow others normally).
* Non-tree: Leadership purchase with `lead=product` for the primary (the product count); no pass logic needed outside the menu.
* Metric: `lead_played_pass_count` (passed enemies when the card was played, mean), `enemy_follow_rate` of Leadership (follows/seats), `enemy_tokens_gained_from_lead`.
* Strength: unknown; it gives up the action tempo, so it must also act tactically in the meantime. Expect ok-to-weak. Gap risk: medium-high (needs
  the pass order in the typed state (`query/seats.rs`), and the exact legality of playing the strategic action after others passed; the engine
  already implements a strategy card's one use per round). Effort includes a replay test of the timing with a scripted opponent order.
* Separable: one file; the Menu bias only. Do this head after the framework's `bias` hook is proven (see ranking).

### 7. `raider` : many cheap ships, picks off weakly held planets
* Playstyle: builds cruisers/destroyers/fighters, spreads them as hunter groups and invades planets with 0 or 1 defender (and no PDS), changing
  targets each turn; avoids fights with a stronger local fleet.
* Goal value: `planets_controlled*2 + 0.5*weakly_held_enemy_planets_in_reach + 0.2*fast_ships` minus `1*(lost fleet cost)`; the head keeps a
  "raid score" for every planet: `defender_strength` from the query `reach` and `fleet`.
* Kinds: Activate (the weakest reachable planet with a landing: the main lever), Move (infantry shuttles on carriers/cruisers), Closing (take
  the second action), Draft (Warfare, Construction, Politics), Secondary (Warfare/Construction).
* Non-tree: production script favouring cruiser+fighter+infantry over dreadnoughts; the retreat decision stays with the rule bot.
* Metric: `planets_taken_from_enemies`, `avg_defender_strength_at_invasion`, `raid_losses`.
* Strength: ok. Overlaps land grab partially (planets), so the shares of both in one mix should be small (see 3). Gap risk: low.

### 8. `techrush` : technology rush
* Playstyle: takes Technology every round (primary or secondary), researches as many techs as possible, prefers cheap-to-use upgrades and
  prerequisites of unit upgrades; fights only with what it researched.
* Goal value: `techs*2 + upgrades_owned*1.5 + colours_balance + 0.5*planets + 0.7*VP`; technology count objectives are a free source of VP.
* Kinds: Draft (Technology, then Warfare), Research (the biggest: the cheapest completing prerequisite order), Secondary (follow Technology
  always, Imperial never), Menu (Technology strategic action as soon as possible).
* Non-tree: production unchanged; token split unchanged.
* Metric: `techs_owned` by round, `techs_researched_by_seat`, `research_actions`.
* Strength: ok (technology counts toward several public objectives). Gap risk: low-medium (some techs have rule text the core approximates; the
  zero-bail rule covers them). Separable: one file.

### 9. `leech` : secondary follower (Diplomacy, Politics, Trade, Technology)
* Playstyle: never picks a card that matters to its own tempo; follows every secondary it can afford, picks Diplomacy/Politics/Trade/Technology
  and uses the Diplomacy primary to read planets (and to deny the system the table leader needs).
* Goal value: `secondaries_followed + tokens_efficiency + 0.5*planets + 0.7*VP`, minus a penalty if the strategy pool drops below 1.
* Kinds: Draft (Diplomacy/Politics/Trade/Technology), Secondary (always follow if the token cost <= pool), Menu (strategic action first), Closing,
  PeaceAccords/AgentPlanet (Xxcha only, annex when offered: a gratis planet).
* Non-tree: `lead=product` so it buys tokens (it burns them every round).
* Metric: `follow_rate` per card, `strategic_actions_played`, `diplomacy_planets_gained`.
* Strength: likely decent (follows are cheap value), but low initiative. Gap risk: low. Separable: one file (Secondary and Draft biases only).

### 10. `factory` : production-first / dock spammer
* Playstyle: maximises production capacity first: space docks (and the Construction card), Fleet Logistics-type effects, Sarween Tools-like cost
  reducers (the tech data lists them), then outbuilds enemies by sheer volume every turn.
* Goal value: `production_capacity (sum of dock production, units per activation) * 2 + resources_spent_last_round*0.5 + 0.5*planets + 0.7*VP`.
* Kinds: Draft (Construction, then Warfare/Technology), Construct (docks on high-resource planets, including non-home), Research (production
  techs), Activate (production-capable systems or the ones next to docks), Menu (Construction primary).
* Non-tree: production script: always spend the full budget (maximal units), cheapest-unit-per-resource mix; ties to cruisers/destroyers. Reuse of
  `ChooseSpec` with `prod=budget` and the goal value instead of the net value.
* Metric: `docks_built`, `units_built_per_round`, `unspent_resources_at_pass`.
* Strength: ok; a pure economy shape. Gap risk: low-medium (dock count/supply limit; the 3-dock cap per player if the core enforces it). Separable: one file.

## 2. Interactions, seat spec grammar, mixing shares

Assumed grammar (extends A's `goal=NAME,gp=P`; the final names come from A's doc): `goal=NAME[:W][+NAME[:W]...],gp=P`, e.g.
`mcts:net=scratch-v3.t4w,sims=64/16,goal=raider:1+landgrab:1,gp=0.5`. At each goal decision the framework draws a head with probability proportional to its
weight (one head per decision, so the goal value is not a sum of two inconsistent values); a head chosen at a decision stays chosen for the same
ask kind within that round, to avoid flip-flopping inside one turn (e.g. Draft of a card then a different head's Menu).

Compatibility (G = goes together, C = conflicts in one seat, same-kind levers contradict):

| head | combines well with | conflicts with |
|---|---|---|
| `doom` | `warsun`, `swarm` (as fleet-mass heads: pick by ship class), `landgrab` | `raider` (cheap vs heavy), `frontline_pds` |
| `swarm` | `raider`, `landgrab`, `leech` | `doom`, `factory` bundle script |
| `warsun` | `techrush`, `doom` | `raider`, `swarm` |
| `frontline_pds` | `leech`, `techrush`, `factory` | `raider`, `doom` |
| `explorer` | `raider`, `swarm`, `leech`, `techrush` (propulsion) | `doom`, `frontline_pds` |
| `starve` | `leech`, anything (acts on the Menu timing only) | none, but not with `techrush` for the Menu priority |
| `raider` | `landgrab`, `swarm`, `explorer` | `frontline_pds`, `warsun` |
| `techrush` | `warsun`, `frontline_pds`, `swarm` | none |
| `leech` | `starve`, `frontline_pds`, `explorer` | none |
| `factory` | `swarm`, `raider`, `frontline_pds` | none |

Seat-level production scripts: only one script per seat; if two heads of a seat both carry one, the head chosen for the Draft of the round owns the
production script for that round.

Default mixing shares for the diversity lane's training-game tables (shares of the non-net opponent seat-kinds; the three planned heads included in the
weird share). Weird bots are a minority of the opponent seats, so the nets still see mostly normal play: of the opponent seats, 25 % weird (the three
planned + these ten), 75 % normal. Within the weird share:
land grab 12 %, Mecatol camper 10 %, home invasion 10 %, doom 10 %, swarm 9 %, warsun 6 %, frontline_pds 8 %, explorer 5 %, starve 6 %, raider 7 %, techrush
6 %, leech 6 %, factory 5 %. Heads that fail the decency check (below 15 % win share or errors) drop out and their share goes to the others. `gp`
0.5 by default (the user's number); a second tier gp 1.0 for the strongest-different heads, in a 1:3 ratio to gp 0.5.

## 3. Implementation order for phase 2 (REVERSED by the user 2026-11-12: hardest and most different first)

1. `starve` (2 d): needs the pass order first: use the framework's read if it has one, else ONE small read-only accessor in the core (a single commit); if
   neither is available with reasonable effort, starve is skipped, said so in the report, and the order goes on with factory.
2. `factory` (1.5 d): the production-script heavy one.
3. `raider` (1.5 d): needs the target-weakness helper from `reach`.
4. `warsun` (1.5 d): the tech-path helper plus a "save for a big unit" production script.
5. `explorer` (1.5 d): the explore/relic layer.
6. `frontline_pds` (1 d): the Construct lever.
7. `leech` (1 d): Secondary/Draft only.
8. `techrush` (1 d): Research-only lever.
9. `swarm` (1 d): fighter share counter.
10. `doom` (0.5 d): the smallest value.

The cheapest heads come last, so decency checks of the early ones may fail more often: non-decent heads are listed in the rows and not integrated, and the
work goes on with the next. Defaults for every check: `--no-support-trade`, goal seat `lead=product`, rule opponents `--rule-leadership-multi`, `gfrom=2|3`
(the head starts at that round; counters reported from it on), ONE worker/thread, `CARGO_INCREMENTAL=0`.

ACTIVE WINDOW (user 2026-11-12, framework keys of agent A): a head acts from round `gfrom` (2 or 3) until `guntil` (default 6, drawn from 5|6|7)
and stops when any seat has `ghand` VP (default 8); outside the window the seat plays its normal search. Every head must end cleanly at the
hand-back: no half-finished plan (a doom stack, a PDS build or a war sun save simply stops being prioritised and the normal search takes the units and
resources as they are; `starve` releases the Leadership card at once, i.e. plays it at the first ask after the hand-back; `explorer` stops sending
explorers). Counters are reported from `gfrom` to the hand-back round (and the value at the hand-back round is logged). All seat-spec strings in
integration notes carry `gfrom`, `guntil`, `ghand`, e.g. `goal=doom,gp=0.5,gfrom=2,guntil=6,ghand=8,lead=product`.

Each head ends with its decency check (240 paired seeds, 1,000,000-1,000,239; goal seat vs 3 rule bots v7; TI4_MCTS_CARD_SET=te; `--no-support-trade`;
gp 0.5 on the search base (scratch-v3 or te-s3 64/16) and on the rule base), the row going into the table below, one commit per head. Total effort
about 12 working days at the estimates; at the 6-hour cap of phase 2 realistically 4 to 6 heads (the compute budget of 2 workers, 240 seeds x 2 bases per head,
dominates; each search-base check is a many-minute run).

## 4. Rows (filled in phase 2)

Setup: 240 seeds 1,000,000-1,000,239, tested seat vs 3 rule bots v7, `TI4_MCTS_CARD_SET=te`, `--no-support-trade --rule-leadership-multi`, window `gfrom=2|3,guntil=5|6|7,ghand=8`.
Counters read at the hand-back round (tested seat / mean of the 3 rule seats, same games). Implementation: heads act through the tree kinds only
(framework: lookahead + `score_option`); production is not scripted by a head (the framework has no produce hook), so factory/warsun/swarm
steer builds only through Construct/Research/Draft/Activate. Rows script: `rows.py` (scratch).

| head | base | errors | win share | VP | counter (head vs normal) | decent? |
|---|---|---|---|---|---|---|
| starve | rule base, gp 1 | 0 | 21.2 % | 6.92 | my tokens 10.4 vs 7.9 (rule seats); enemy strategic tokens 2.10 vs 2.50 | decent |
| starve | te-s3 64/16 lead=product, gp 0.5 | 0 | 47.1 % | 8.15 | my tokens 10.9 vs 8.0; enemy strategic tokens 2.11 vs 2.59 | decent |
| (next) | | | | | | |

## 5. Risks and open points

* Framework hook unknown (A): `bias` on tree kinds and the production script may be framed differently; effort numbers assume both exist.
* Several heads rely on "build X with all the money" scripts: `ProdAgent` is wrapped only when the staged `prod_*` knobs or `prod=budget` are
  set; a head must install the wrapper itself (a framework line, not a rule bot change).
* A `gp` below 1 turns the weird behaviour into a drift; counters must be reported per head-chosen decision, not per game, to read the effect.
* Strategy-card timing for `starve` is the one place where the pass-order may need a typed-state accessor (read-only, in the head file via
  `query/seats.rs` if present; else a one-line pub accessor, the only possible core touch of the ten).
