# New tree kinds (core-mcts-newkinds-1)

User decision 2026-11-15: decisions the rule bot answered by its seeded random pick (docs/MCTS_RANDOMAUDIT.md) get tree search, in ONE
batch so the net is retrained once. Branch off core-mcts-diversity-1. Nothing changes for any net or shard of the 13 old kinds: an old net
(W5f, ck9, ck10) plays byte-identical games, and the recorder writes byte-identical shards unless `MCTS_RECORD_KINDS=18` is set.

## Kind table

`TreeKind::ALL` is 18 long; the five new kinds are appended (ids 13..17, never reorder; shards store the id in `meta.tree_kind`).

| id | name | engine asks (`ti4-engine-core/src/choice`) | options | round mode | default budget | per game (audit, net seat-game) |
|---|---|---|---|---|---|---|
| 13 | `diplomacy` | `Strategy(DiplomacySystem)` | `System(s)` | minor | plain (S5: 64/16) | 1.5 (Xxcha holds Diplomacy most) |
| 14 | `jolnar_hero` | `Leaders(JolnarSwap { held })`, Rin's only question (one per held non-unit-upgrade technology; the hero's use itself is a Menu option) | `Trade(tech)`, `Keep` (decline) | **MAJOR** | **256/64** | 1.4 (5.7 per Jol-Nar seat-game, about 7 per use) |
| 15 | `target` | action cards `Cards(Pick { card, what })` (every `What`); legendary follow-ups `Legendary(Exterrix, ArmsVault, PlaceOnPlanet, PlaceFighters, Acropolis, Council, Maxis, Salvage, Aurex)` (not the `Offer`); relics `Relic(DominusOrb, CrownOfEmphidia, Neuraloop, Codex, TitanPrototype, StellarConverter, GainTechnology, NanoForge)` (not `FragmentType`, `TokenPool`, `GainTechnologyFrom`, `DeviceTechnology`) | seats, systems, planets, units, cards, techs, answers | minor | at most 16/4 | 2.95 cards + 4.2 legendary follow-ups (only after the offer is taken; the offer stays a rule-bot coin flip) + 0.19 relics, about 7 |
| 16 | `retreat` | `Combat(RetreatTo)`, Skilled Retreat's `Combat(Withdraw)` (the announcement `AnnounceRetreat` stays with the rule bot) | `RetreatTo/Withdraw { system, there }` | minor | plain (S5: 64/16) | 0.3 Skilled Retreat + the plain retreat destinations (few; most retreats are not announced) |
| 17 | `jolnar_agent` | Doctor Sucaban: `Strategy(SucabanOffer)` (holder: exhaust or decline) and `Strategy(SucabanTrade)` (researcher: which infantry, or stop) | `Exhaust`/decline; `Infantry { system, planet }`/decline | minor | **at least 64/16** | offer 3.9 (14 per Jol-Nar seat-game), trades only after an exhaust |

One `target` kind for the three target families: their options are all "pick one of these things", the option features below are generic,
and the ask embedding (`ask_emb`, the hashed `Area.Variant`) already separates the families and cards. Separate kinds where the
semantics differ (diplomacy, hero, retreat, agent). Measured in the smoke (4 games): every new kind searched, see Tests.

Budgets (user correction 2026-11-15): the Jol-Nar hero is a one-off power spike, a major decision with the deep budget of S5's menu +
activate (256/64); Sucaban trades a resource for board presence: at least 64/16; only the pure targets keep the minor-kind 16/4 (capped
by the seat's budget). Diplomacy and retreat take the seat's plain budget (S5's "rest"). `crate::search::new_kind_sims` holds this; a `kb=`
rule that NAMES a new kind wins over the default; `kb=all@..` covers the 13 old kinds only (so an existing schedule leaves the new kinds
at their defaults). Seat-key examples:

    # S5-adapt as benched (speed lane C), the new kinds at their defaults (hero 256/64, Sucaban/diplomacy/retreat 64/16, target 16/4):
    mcts:net=W18.t4w,sims=64/16,kb=menu+activate@256/64,kb=secondary+score+imperial+peace+agent_planet+agent_infantry+research+construct@16/4,...
    # the same, spelled out:
    mcts:net=W18.t4w,sims=64/16,kb=menu+activate+jolnar_hero@256/64,kb=secondary+score+imperial+peace+agent_planet+agent_infantry+research+construct+target@16/4,...
    # an 18-kind net that should not search the new kinds (old tree): kinds=13

Round mode (`round.rs`): `MAJOR` is the 12 old majors plus `jolnar_hero`. The other new kinds are minor: inside a round tree the policy
(`minor=policy`) answers them, so a target never costs depth; at the real root they get the default search with their budget.

Two-step backup (user 2026-11-15, flattening item 1): a decision node's option whose child is the SAME seat's `target` or `diplomacy`
question (play card X, then which target) counts with the MAX over that child's visited options' Q instead of the child's visit mean
(`Searcher::follow_up_max`, in `child_stats`, so the root's completed Q and the in-tree selection both see it). Such nodes exist only for
a net that knows the new kinds.

## Who searches what

* `kind::ask_tree_kind(ask)` is the full mapping. `kind::tree_kind(ask)` / `tree_kind_of(choice)` (every caller of the search) see only the
  kinds of the thread's scope: `kind::scope(known, own)`, default 13 (env `TI4_TREE_KINDS=18` for tools). `MctsAgent::decide` / `observe`
  open the scope with the seat's `cfg.kinds` (= its net header's `dims.kinds`, at most the seat key `kinds=N`) and the own seat.
* A new kind is a tree decision only at the scope's OWN seat: inside the search an opponent's new-kind question goes to the rule bot (the
  opponent model, docs memory "MCTS opponent model rule"); the old kinds keep branching at every seat as before.
* `default_tree` keeps refusing tree questions asked under an action card for the old kinds, but accepts them for the new kinds (the card
  targets and Skilled Retreat are such questions).
* Fallback: a net whose header has no `kinds` (every net before this) reads as 13: the new kinds go to the rule bot exactly as before.

## Encoding (`ti4-mcts-features/src/encode.rs`)

`Layout { .., kinds }`; `Layout::of(v)` is the old 13-kind layout of version `v`, `Layout::with_kinds(v, 18)` adds:

* **global**: `kinds - 13` = 5 columns `ask_diplomacy .. ask_jolnar_agent` AFTER every other global column (after the v3/v4/v5 extras), so
  the widening is a zero-column insertion at `fg_old` in `glob_in` (whose input is `[global block, ask embedding]`). The old one-hot
  `ask_draft..ask_construct` and `ask_delegated` keep their places; a new-kind ask is `ask_delegated = 1` under 13 kinds (as before) and
  its own column under 18. The encoder reads the kind with `ask_tree_kind` (no thread scope): the record describes the ask.
* **option**: `NK_COLS` = 29 columns after every other option column (end of `p1`'s input): `nk_seat_r0..r3` (the seat an option names,
  relative), `nk_tech` + 5 colours + `nk_tech_prerequisites`, `nk_held_prerequisites` (Rin: the technology given up), `nk_unit_*` (11 base
  types) + `nk_unit_mine`, `nk_count` (ships already in a retreat system, a card's number), `nk_action_card`, `nk_yes`, `nk_sucaban_exhaust`,
  `nk_researcher_self`. Zero on every old-kind option.
* On a new-kind question (and only there, so no old encoding changes) the existing generic columns also cover the new options: the system
  pointer and `has_system` (retreat systems, card/legendary systems, ships), the 13 planet columns and the pointer of the planet's system
  (card spots and troops, legendary planets, relic planets, Sucaban's infantry planets). Diplomacy's `System(s)` had the pointer already.
* Header: `dims.kinds` (written only when != 13, by Rust `schema.rs` and Python `Schema.dims()`, so old headers and schemas stay byte for
  byte). Rust `ti4-mcts-net::Dims.kinds` (absent: 13); every `fits` check and every net encoder (`NetEvaluator`, greedy, lab agents) uses
  `Layout::with_kinds(version, dims.kinds)` / `Encoder::with_kinds`.

## Records

* `MCTS_RECORD_KINDS` (13 or 18, default 13): the layout the recorder writes. 18: all records (old kinds too, extra columns 0) in the
  18-kind layout and the new kinds' searches recorded with their policy targets like the others. A search of a kind beyond the recorder's
  layout is noted for the TD value chain but not recorded. `schema.json` has `"kinds": 18`; `ShardWriter::write` detects the layout over
  versions x {13, 18}.
* One game = one shard: every seat of a game records in the same layout (the env, not the seat's net, decides), so an 18-kind shard may
  mix records of an 18-kind teacher and of 13-kind seats (those have only old kinds).
* Answer log unchanged (per choice). `replay_extract` keeps the original shard's kinds when re-encoding.
* Python: `stream.py` / `train.py` `TREE_KINDS` have the 5 names; `schema.py` reads `kinds` (default 13); `TI4_TARGET_KINDS=18` (or
  `data.set_target_kinds(18)`) views a 13-kind shard as 18-kind records (zero glob and option columns appended: exactly the encoder's
  output for an old-kind question, and old shards hold only old-kind questions), so old v5 and new shards train together. `as_version`
  of an 18-kind schema refuses a narrower global view (v5 -> v3), v4 <-> v5 works.

## Expansion (warm start)

    /root/mcts-venv/bin/python tools/mcts/expand_kinds.py IN.t4w OUT.t4w [--check OLD_SHARD_DIR]

zero columns into `glob_in` at `fg_old` (5) and at the end of `p1` (29), header `kinds: 18`, `fg +5`, `fa +29`
(`v3.expand_kinds_state`; `export.load_net` also expands a 13-kind net loaded on an 18-kind schema, so `train_reach.py W` warm-starts from
an old net directly). Made: `/root/deploytmp/newkinds/w5f-k18.t4w` (W5f, v5: fg 32 -> 37, fa 81 -> 110) and `ck10-k18.t4w`.
An expanded net plays the old kinds exactly as the old net (test below) and the new kinds with an untrained prior (its value head is the
old one; the search's leaf values are real, so its new-kind decisions are already searched, not random).

## How to train (what main / the diversity agent must do)

1. Generator switch (the only one): teacher seats get the expanded net (`net=/root/deploytmp/newkinds/w5f-k18.t4w`, or `expand_kinds.py`
   on the current teacher), and the generator env gets `MCTS_RECORD_KINDS=18` next to `MCTS_RECORD_FEATURES=5` (in `gen_v5b.py`'s
   `env=dict(..)`), with a binary of this branch. Other seats (ck9, te-s3, greedy, rule) stay as they are; they keep the old tree.
   Write the new data into a new directory (18-kind schema; do not mix into a 13-kind reshard).
2. Train: warm start from the expanded net (or from the 13-kind net: `load_net` expands), on the new shards plus old v5 shards viewed with
   `TI4_TARGET_KINDS=18`. Resharding old and new shards together needs the same view (pad 13-kind arrays: glob +5, opt +29 columns of 0).
3. The trained 18-kind net is the next teacher; it searches the new kinds by its header. `kinds=13` on a seat disables them.
Expected volume: about 10-15 new-kind records per 18-kind seat-game (smoke: 45 of 460 records, Jol-Nar seats most: Sucaban 25-29, hero 7-9).

## Not done in this batch: flattening (user 2026-11-15, items 2 and 3)

Implemented: item 1 (targets non-major, the max backup over follow-up target nodes). NOT implemented (too large to do safely in this
batch; needs its own lane and a second retrain, or must land before the first new-kind data is generated if the fused layout is wanted
in it):

* **Look-ahead summaries** on menu options that open a follow-up ask (play action card X, use relic / component Y): one peek fork per such
  option in the evaluator (`NetEvaluator::evaluate` has the `Position`), apply it, advance through forced questions, and if the next
  question is the same seat's `target`/`diplomacy` question: number of valid targets and a cheap best-target score (the policy's top logit,
  or the target's planet worth). Two new option columns of the Menu options (zero-weight in an expanded net, so old-kind outputs stay
  identical); the recorder and `replay_extract` need the same fork (they have a `Position`; the plain `Encoder` has only `Seen`, so the
  values must be passed in as per-option extras). Cost: one fork + advance per such option per evaluation (a few per menu node).
* **Fusion in the search layer**, only for (a) action-card reaction windows (pass / play card on target X: replaces the rule bot's coin flip
  for "play or not"), (b) retreats (stay / retreat + destination), (c) legendary activations (decline / use + target). Node expansion forks
  per first-level option, applies it, and fuses only if the NEXT question is the SAME seat's expected follow-up with no intervening question
  of another seat and no chance request (randomness) in between; otherwise the node stays two-step. The pair is one candidate (`Pick` pair),
  applying it applies both picks in order; option features = both options' features concatenated (a fused layout `2 x FA`), the recorder
  writes the pair list and the policy over pairs (a new shard field), the answer log stays per choice (the agent answers the follow-up from
  a pending second pick, checked against the real follow-up question; if it differs it falls back to the search/rule bot). Fused kinds would
  be new kind ids (append) with 16/4 default, a header flag for the fused layout, and the rule-bot fallback for nets without it. Tests needed:
  pair enumeration, apply-pair equals the two picks applied in lockstep with the engine, replay of old games unchanged.
  Cost: one extra fork + advance per first-level option at every expansion of such a node (windows: one per held reaction card).

## Tests (all targeted; no heavy gate)

* `cargo test -p ti4-mcts-features --lib`: kind mapping (`the_new_kinds_map_and_stay_off_outside_a_scope`: every new ask maps, off outside a
  scope, own-seat only, a 13-kind scope never searches it; old ids unchanged), schema. 9 passed.
* `cargo test -p ti4-mcts-lab --test features`: `the_new_kinds_append_columns_and_leave_the_old_layout_alone` (rule-bot games, seeds 11-13,
  v3 and v5: widths, unique names, an old-kind record of the 18 layout = the 13 record + zero columns, a new-kind ask is delegated under 13
  and its own column under 18) and the 10 old tests. 11 passed.
* `cargo test -p ti4-mcts-lab --test newkinds_expand`: W5f vs `w5f-k18.t4w` (Rust forward): bit-identical win/vp/logits on 1,279 old-kind
  questions of 2 rule-bot games; 102 new-kind questions run.
* `cargo test -p ti4-mcts --lib`: `round::` (the major set), `speed::` (new-kind default budgets, `all` leaves them, a named rule wins).
* Python `tools/mcts/tests/test_newkinds.py` (4: names, header unchanged for 13, expansion exact, 13-kind shard viewed as 18) and the old
  `test_v3`, `test_v4`, `test_trainer` (20, OK). `expand_kinds.py --check` on a v5 shard: max diff 1.9e-6 (torch float order; Rust is exact).
* Replay of old games: 20 v5 tables (`/root/deploytmp/newkinds/replay/tables2.jsonl`, searching net seats, 13 with a Jol-Nar net seat) re-run
  with this build and the v5 flags (`TI4_MCTS_CARD_SET=te MCTS_RECORD_FEATURES=5 --bot-version 7 --no-support-trade`): answer logs 20/20
  identical to `/root/deploytmp/diversity/v5/answers.jsonl` (answers, end digest, vp), searched counts equal, shards 20/20 byte-identical to
  the original v5 shards.
* Smoke (`/root/deploytmp/newkinds/smoke`, `MCTS_RECORD_KINDS=18`, bot version 8): 3 games W5f-k18 64/16 as Jol-Nar vs 3 rule bots, 1 game
  4 x W5f-k18 16/4; all finished, 0 errors, 0 undetermined. Searches per seat (`counts[].by_kind` of the result line): jolnar_agent 25/26/29
  (Jol-Nar seats), jolnar_hero 9/9/7, target 1/8/5, diplomacy 0-3, retreat 0-2; the all-net game: every new kind searched. Shards: 460
  records, 18-kind schema, new-kind records with policy targets: diplomacy 3, jolnar_hero 6, target 5, retreat 1, jolnar_agent 32; loaded by
  the Python loader and the expanded net. `replay_extract --check` on the smoke's answer log: 4 games replayed, 76 files equal, no drift.

## Risks

* Sucaban: the offer goes to the agent HOLDER, the trade to the RESEARCHER; with own-seat-only branching a friendly research's trade is
  the other seat's (rule bot). Replay drift of the Ssruu copy (`FACTION_AGENTS_EARLY.md`) is unchanged (the ask's availability is the
  engine's). The search cost of Jol-Nar seats rises (about 25 extra 64/16 searches per game).
* An expanded net's new-kind prior is uniform-ish (zero weights on the new columns, but the ask/option embeddings are shared): the first
  data's new-kind policy targets come from the search with that prior; the 16/4 targets are weak labels.
* The hero at 256/64 in every game it is used (7 questions): about 1,800 extra simulations per Jol-Nar game.
* `target` lumps three families; per-family stats need the ask name (`meta.ask_kind`).
* Action-card questions inside the tree are new nodes (the old tree played past action cards): more nodes per search at the own seat.
* Shards of 13 and 18 kinds must not be resharded together without the view.
