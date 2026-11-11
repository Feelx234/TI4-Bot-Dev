# MCTS bot on the `te` strategy cards

Question (user 2026-11-11): the net was trained only on `pok` cards; alpha lobbies default to `te`. The map (Learn to Play), the
four factions and everything else stay; only the strategy card set changes. Branch `core-mcts-te-cards-1` (from `core-mcts-alpha-1`).

## 1. The two card sets

`crates/ti4-content/content/strategy_card_sets.json`: both sets have eight cards, initiative 1 to 8 in the same order. They share six
cards (`pok1leadership`, `pok2diplomacy`, `pok3politics`, `pok5trade`, `pok7technology`, `pok8imperial`). Two differ:

| initiative | `pok` | `te` | core enum (`StrategyCard`) | core asks that are new under `te` |
|---|---|---|---|---|
| 4 | `pok4construction`: primary 1 PDS **or** 1 space dock, then 1 PDS; secondary: token into any system, 1 space dock or PDS there | `te4construction`: primary 1 structure **or** the PRODUCTION ability of one space dock, then 1 structure; secondary: 1 structure on a planet you control | `Construction` vs `ConstructionThundersEdge` | `Strategy(ConstructionAbility)` (structure or production), then `PlaceStructure` (no `only_pds`) |
| 6 | `pok6warfare`: remove 1 command token from the board, gain 1; redistribute | `te6warfare`: a free tactical action in any system without a command token (the system counts as activated), redistribution before and after; secondary: PRODUCTION in the home system (same text) | `Warfare` vs `WarfareThundersEdge` | `TeWarfareRedistribute`, `TeWarfareTactical` (the system), the whole tactical move/land/produce chain on the seat's turn, `TeWarfareRedistributeAfter` |

Everything else in the strategy phase is identical (draft order by speaker, trade goods on unpicked cards, Imperial, Leadership, ...).
The core handles both fully (`rules/strategy_primaries.rs` `TeWarfare`, `rules/production/strategy_cards.rs`, `kernel/children.rs`).

### The rule bot

`ti4-rule-bot` (the string bot; the typed crate `ti4-rule-bot-typed` is still the self-check wrapper of it) has dedicated logic for
the te cards: the draft (tests `the_first_draft_takes_expansion_cards...`, `te6warfare`/`te4construction` in the picks),
`warfare_free_tactical` (`pick_free_tactical`), `construction_choose_ability` (`pick_construction`) and the warfare redistribution
(`pick_redistribution`). Nothing there answers by a default or at random. 240 rule-bot-only games on `te` (the bench below) ran without an error.

## 2. Where the bot touches strategy cards

| tree kind | strategy card involvement under `te` |
|---|---|
| `Draft` | picks the card; options carry `card_initiative` (initiative / 8) and `draft_card_goods` |
| `Menu` | the `Strategic{card}` option: same `card_initiative`; the first-pick of te Warfare/Construction is a different action than pok's |
| `Secondary` | follow a card's secondary: `follow_card_1..8` one-hot by initiative (Construction's and Warfare's secondary are new texts) |
| `Activate` | already includes `Strategy(TeWarfareTactical)` (the free action's system, hard-filtered like a tactical activation) |
| `Construct` | `PlaceStructure` for the primary and secondary; te allows any structure (Space Dock too) as the primary's first step |
| `Move`, `Closing`, `Score`, `Imperial`, `Research`, `Peace`, `Agent*` | no card identity (Imperial/Research are the same cards in both sets) |

Card identity in the encoder (`crates/ti4-mcts-features/src/encode.rs`): only by **initiative number** (`holds_card_i`,
`used_card_i`, `card_initiative`, `follow_card_i`, i = 1..8). The `StrategyCard` enum index (`ptr[2]`) is written but the net never
reads it (`ti4-mcts-net` uses pointers 0 and 1 only). So there is no out-of-vocabulary id: te Warfare and Construction share the
id of the pok card with the same initiative (6 and 4), and the net cannot tell the sets apart. The net therefore sees te Warfare
as "the card at 6" with the pok card's learned value, and the new asks arrive as the kinds it knows (`Activate` for the free action
system; `ConstructionAbility` and the redistributions are answered by the rule bot, kind-less). No error path: 0 errors, 0
undetermined roots, 0 unfinished games in every bench below.

## 3. Damage (net-gb, 64/16, m 8, gumbel 0, 3 rule bots v7; paired seeds 1,000,000.., 24 seatings, 4 places)

Seed list `tables-*.jsonl` in `/root/deploytmp/te-cards`; engine switch `TI4_MCTS_CARD_SET=te|pok` (read by `mcts_spec`, default
unset = `pok`). Tool: `mcts_tables`. n = 240 games.

Win share of the net's seat (95 % interval), mean VP of it, paired against the stated row on the same seeds, P(improve) = share of seeds
where the first row's seat has more VP (ties half), bootstrap interval. "rule" = the same seat played by the rule bot v7.

| row (n) | win % | VP | vs | paired d win | paired dVP | P(improve) |
|---|---|---|---|---|---|---|
| pok, rule alone (240) | 25.0 +-5.5 | 7.20 | | | | |
| pok, net-gb (240) | 72.9 +-5.6 | 9.32 | pok rule | +47.9 +-7.5 | +2.12 +-0.32 | 77.9 [73.8,82.1] |
| te, rule alone (240) | 32.9 +-6.0 | 7.55 | | | | |
| **te, net-gb (240)** | 69.2 +-5.9 | 9.25 | te rule | +36.2 +-8.3 | +1.70 +-0.36 | 69.6 [64.6,74.4] |
| te, net-gb vs pok, net-gb (240) | | | pok net | -3.8 +-7.8 | -0.07 +-0.24 | 48.1 [44.0,52.5] |
| **te vs pok, net-gb (720)** | 69.0 +-3.4 vs 70.4 +-3.3 | 9.20 vs 9.22 | pok net | -1.4 +-4.6 | -0.02 +-0.15 | 49.3 [46.9,51.8] |
| te, net-gb, draft + secondary to the rule bot (240) | 51.2 +-6.3 | 8.42 | te net-gb | -17.9 +-8.3 | -0.83 +-0.32 | 37.7 [33.1,42.3] |

Counters per MCTS seat per game (te, 240 games): 231.5 questions to the rule bot (not tree kinds), 2.6 forced, 164.1 searched, 0
undetermined roots, 0 failed expansions. Errors: 0 in the 480 net-gb games of seeds 0-239 (both sets); in the 480 extra seeds one te game
(seed 1000280, place 3) stopped: the rule bot of seat 2 answered `remove|0` to `Tactical(Remove{over: Capacity})` (a capacity removal after
a move) and the core refused it. The rule bot alone on that seed plays it through, and no pok game of the 720 failed; it is a rule-bot /
core mismatch in a rare removal question, not a card-specific path (cause not investigated; the driver's error message now names the
ask and the answer). That is 1 in 720 games.

### What it says

* The net does not break on `te`: no errors in the strategy-card paths, and the paired difference to `pok` is -1.4 win points and
  -0.02 VP (720 games, MDE about 9 points), i.e. parity within noise. The relative gain over the rule bot is smaller on `te`
  (+36 instead of +48 win points at n = 240) because the rule bot itself wins more on `te` (32.9 against 25.0 per seat; Warfare's
  free action suits its plans), not because the net lost strength.
* Step (a), rule bot for the draft and the secondaries, is clearly worse (-17.9 points): the net's pick and follow decisions are
  worth much more than any card-set mismatch costs. The seat key `rule=draft+secondary` stays in the code (default off).
* Step (b), te identities in the features plus a fine-tune, and step (c), a retrain, were NOT run: there is no measurable damage to
  repair, and a features bump (v4) costs a new net input width, a te data set (1,000-2,000 games) and a fine-tune. The one place the
  net could still be improved on `te`: it cannot tell te Warfare (4: structure/production, 6: free tactical) from pok's, so its value of
  initiative 4 and 6 is the pok one. If a later bench with more games shows a loss, add `holds_te_card`, `card_is_te` bits to the
  option and global blocks (a v3 -> v4 bump like `docs/MCTS_FEATURES_V3.md`), generate te games with `mcts_selfplay`
  (`TI4_MCTS_CARD_SET=te`) and fine-tune from the net-gb weights.

## 4. Cost

Everything here is bench work: 6 x 240 + 2 x 480 net games and 480 rule-only games, about 8 s per MCTS game at 64/16 on the loaded
box: roughly 3 CPU hours in total. No training.

## 5. Lobby and offline check

* Server (`crates/ti4-mcts-bot/src/lib.rs` `table_problem`): the card-set rule accepts `pok` and `te` now (`CARD_SETS`); `base_game*`
  stay refused; players 4, map `4pLearnToPlayPoK`, the four factions and no Thunder's Edge are unchanged. The refusal wording names both
  sets. Tests `mcts_bots` and `mcts_lobby` updated (default `te` lobby accepted, `base_game_codex1` refused).
* Offline (wasm): the offline single-player mode does not ship the MCTS bots in this branch (no `table_problem` use in `ti4-wasm` or
  `web/`), so there is no card-set check to change there; when it does, reuse `table_problem`.
* The playing code needs no change: the bots play whatever set the table holds. `TI4_MCTS_CARD_SET` is for the bench tools only.
* Not deployed.
