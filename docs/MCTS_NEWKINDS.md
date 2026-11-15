# New tree kinds and fusion (core-mcts-newkinds-1)

User decisions 2026-11-15: decisions the rule bot answered by its seeded random pick (docs/MCTS_RANDOMAUDIT.md) get tree search, in ONE
batch so the net is retrained once; then (same day) the flattening: two-step decisions get a max backup, menu options a look-ahead, and
three decisions are FUSED with their follow-up in the search layer. Branch off core-mcts-diversity-1. Nothing changes for any net or
shard of the 13 old kinds: an old net (W5f, ck9, ck10) plays byte-identical games, and the recorder writes byte-identical shards unless
`MCTS_RECORD_KINDS` is set.

**Final layout: 21 kinds** (`kinds: 21` in the net header and `schema.json`). The intermediate 18-kind layout (no fusion, no look-ahead)
still loads and works (`w5f-k18.t4w`), but the data and the training should use 21.

## Kind table

`TreeKind::ALL` is 21 long; the new kinds are appended (ids 13..20, never reorder; shards store the id in `meta.tree_kind`).

| id | name | engine asks (`ti4-engine-core/src/choice`) | round mode | default budget | per game (audit, net seat-game) | smoke: searches per seat-game |
|---|---|---|---|---|---|---|
| 13 | `diplomacy` | `Strategy(DiplomacySystem)` | minor | plain (S5: 64/16) | 1.5 | 0-3 |
| 14 | `jolnar_hero` | `Leaders(JolnarSwap { held })`, Rin's only question (one per held non-unit-upgrade technology; the use itself is a Menu option) | **MAJOR** | **256/64** | 1.4 (5.7 per Jol-Nar seat) | 7-10 (Jol-Nar) |
| 15 | `target` | `Cards(Pick)` (every card target); the legendary follow-ups `Legendary(Exterrix, ArmsVault, PlaceOnPlanet, PlaceFighters, Acropolis, Council, Maxis, Salvage, Aurex)`; relics `Relic(DominusOrb, CrownOfEmphidia, Neuraloop, Codex, TitanPrototype, StellarConverter, GainTechnology, NanoForge)` | minor | at most 16/4 | about 7 | 1-13 |
| 16 | `retreat` | `Combat(RetreatTo)`, Skilled Retreat's `Combat(Withdraw)` | minor | plain | 0.3 + plain retreats | 0-1 |
| 17 | `jolnar_agent` | Doctor Sucaban `Strategy(SucabanOffer)` (holder) and `Strategy(SucabanTrade)` (researcher) | minor | **at least 64/16** | 3.9 (14 per Jol-Nar seat) | 13-41 (Jol-Nar) |
| 18 | `window` (fused) | a `Reaction(Window)` whose options include the seat's action-card slot (`reaction:`; other ability windows stay rule bot) and its follow-up `Reaction(PlayCard)` (which card) | minor | at most 16/4 | 10.7 random windows | 5-31 |
| 19 | `legendary_use` (fused) | `Legendary(Offer)` (use a legendary ability or decline), fused with its follow-up target question | minor | at most 16/4 | 7.1 | 3-10 (holders) |
| 20 | `retreat_announce` (fused) | `Combat(AnnounceRetreat)` (stay or retreat), fused with the destination when it is asked at once | minor | plain | few (most combats) | 1-16 |

One `target` kind for the three target families (generic "pick one of these" options; the ask embedding separates them). Separate kinds
where the semantics differ.

Budgets: `crate::search::new_kind_sims`. The Jol-Nar hero is a one-off power spike (user: a MAJOR kind, deep budget 256/64 like S5's menu
+ activate); Sucaban trades a resource for board presence (at least 64/16); a retreat announcement decides a fleet's fate (plain budget);
the pure targets and the two cheap fused kinds (`window`, `legendary_use`) 16/4 capped by the seat's budget; diplomacy and retreat the plain
budget (S5's "rest"). A `kb=` rule that NAMES a new kind wins; `kb=all` covers only the 13 old kinds. Seat-key examples:

    # S5-adapt (speed lane C) on a 21-kind net; the new kinds at their defaults:
    mcts:net=W21.t4w,sims=64/16,kb=menu+activate@256/64,kb=secondary+score+imperial+peace+agent_planet+agent_infantry+research+construct@16/4,...
    # the same spelled out:
    mcts:net=W21.t4w,sims=64/16,kb=menu+activate+jolnar_hero@256/64,kb=secondary+score+imperial+peace+agent_planet+agent_infantry+research+construct+target+window+legendary_use@16/4,...
    # a 21-kind net on the old tree: kinds=13 (or kinds=18: the first new kinds without the fused ones)

Round mode (`round.rs`): `MAJOR` is the 12 old majors plus `jolnar_hero`; every other new kind is minor (inside a round tree the policy
answers it, so it costs no depth; at the real root the default search with its budget).

## Who searches what

* `kind::ask_tree_kind(ask)` / `kind::choice_tree_kind(choice)` (the window needs the options) are the full mapping. `tree_kind_of(choice)`
  (every caller of the search) sees only the kinds of the thread's scope `kind::scope(known, own)`, default 13 (env `TI4_TREE_KINDS`).
  `MctsAgent::decide` / `observe` open it with `cfg.kinds` (= the net header's `dims.kinds`, at most the seat key `kinds=N`) and the seat.
* New kinds branch only at the OWN seat: in the search an opponent's new-kind question goes to the rule bot (the opponent model).
* `default_tree` refuses tree questions asked under an action card for the old kinds only (card targets, Skilled Retreat are such).
* A header without `kinds` reads as 13: the new kinds go to the rule bot exactly as before.

## Two-step decisions: max backup

A decision node's option whose child is the SAME seat's `target` or `diplomacy` question (play card X, then which target) counts with the
MAX over that child's visited options' Q, not the child's visit mean (`Searcher::follow_up_max` in `child_stats`: the in-tree selection and
the root's completed Q). Target nodes are minor (no depth in round mode).

## Fusion (`crates/ti4-mcts/src/fuse.rs`; no engine change)

* At a question of a fused kind the node's expansion forks the position per first-level candidate, applies it and looks at the next stop.
  **Fused** when the next stop is the SAME seat's expected follow-up (window -> `Reaction(PlayCard)`, legendary offer -> the ability's
  target question, announcement -> `Combat(RetreatTo)`): each `(option, follow-up option)` is one candidate. **Refused** (the option stays a
  single candidate, the follow-up stays its own question, searched as `target`/`window`/`retreat` later) when the next stop is another
  seat's question, a chance request (randomness), the end, or another question. A node with no fused option is an ordinary single-step node
  of its kind. At most 48 pairs per node.
* Applying a pair applies both picks in order (`Dec::second`); the answer log stays per question: the agent keeps the chosen pair's second
  option and answers the next question of its seat with it when it is asked (`counts.fused_second`; `fused_missed` if the game asks
  something else, then it decides normally; smoke: 23 chosen, 23 answered, 0 missed).
* Encoding: one row per pair = the first option's row, then the follow-up option's columns (encoded on the fork) and a pair flag
  (`encode::fuse_rows`). Pointers: the first option's, missing ones from the follow-up option. Logits are per pair.
* Records: the rows are the pairs, `pi` and `picked` over the pairs, plus `opt_pair.npy` `[K, 2]` (first option, follow-up option or -1;
  written only in a shard that has a fused record). The recorder re-derives the pairs at the REAL position (`fuse::refuse_at`: the search
  ran on a determinised copy; a pair whose follow-up differs there makes the record skipped, `skipped_fused`). `replay_extract` rebuilds
  them from `opt_pair` (`fuse::from_pairs`).
* Evaluators: `Evaluator::evaluate_fused` (default: the first options' logits shared by their pairs, minus `ln(count)`); the net evaluator
  encodes the pairs when its net has the fused layout, else the default. The goal wrapper forwards it.
* Measured: rule-bot games (test, 6 games): 594 fused-kind questions, 103 fused, 445 pairs. Smoke: only `legendary_use` fused in practice (8
  of 8 recorded offers); windows and retreat announcements were refused every time (the card's `PlayCard` choice is rare, and the other
  seats' Sabotage windows / the combat dice come between), so they are single-step searched kinds with their follow-ups two-step.
* Cost: one fork + one answer per first-level option at every expansion of a fused-kind node (in the smoke 7-135 fused nodes per seat-game).

## Look-ahead summaries

Per option of an action menu that opens a follow-up question (an action card, leader, relic, component, technology, faction ability):
one peek fork (`fuse::lookahead`), other seats' questions on the way answered with their decline (a decline changes nothing, so no hidden
information flows in), stopped by randomness or a question without a decline, at most 16 steps; at the actor's next question: `look_follow`
1, `look_targets` `ln(1+options)/3`, `look_best` the best planet worth among its options `/6`. Computed by the net evaluator (fused layout
only), the recorder and `replay_extract`; the greedy encoders and the lab agents write 0. Smoke: 69 of 409 recorded menu option rows.
Cost: one fork per opening option at every menu evaluation.

## Encoding (`ti4-mcts-features/src/encode.rs`)

`Layout { .., kinds }`; layouts 13, 18 and 21 exist (`Layout::with_kinds`):

* **global**: `kinds - 13` columns `ask_diplomacy .. ask_retreat_announce` AFTER every other global column, so a widening is a zero-column
  insertion at `fg_old` in `glob_in`. A new-kind ask is `ask_delegated = 1` under 13 kinds (as before).
* **option** (each part appended after the previous, so widening appends zeros to `p1`): 18+: `NK_COLS` 29 (the seat an option names,
  technology, held technology's prerequisites, unit, count, card, yes, Sucaban exhaust, researcher self); 21: `LOOK_COLS` 3 and `PAIR_COLS`
  111 (the follow-up option's 81 + 29 columns, named `pair_*`, and `pair_has_second`). W5f: fg 32 -> 40, fa 81 -> 224. Everything new is
  zero on the old kinds' options (the look-ahead is nonzero on menu options with a follow-up; its weights start at 0).
* On a new-kind question the existing generic columns also cover the new options (system pointer and `has_system`, planet columns).
* Header: `dims.kinds` (written only when != 13 by Rust `schema.rs` and Python `Schema.dims()`, so old headers stay byte for byte).

## Expansion (warm start)

    /root/mcts-venv/bin/python tools/mcts/expand_kinds.py IN.t4w OUT.t4w [--kinds 21|18] [--check OLD_SHARD_DIR]

13 -> 21 or 18 -> 21 (both give the same bytes). Made: `/root/deploytmp/newkinds/w5f-k21.t4w`, `ck10-k21.t4w` (and the kept `w5f-k18.t4w`,
`ck10-k18.t4w`). `export.load_net` expands a smaller-kind net loaded on a 21-kind schema by itself.

## How to train (exact switch for main / the diversity agent)

1. Build `mcts_tables` (and `replay_extract`) from this branch (`cargo build --release -p ti4-mcts --bin mcts_tables --bin replay_extract`;
   the PGO+v3 recipe of the generator applies unchanged). Smoke-tested binaries: `/root/deploytmp/newkinds/mcts_tables.nk21`,
   `replay_extract.nk21` (plain release, no PGO).
2. Teacher seats get the expanded net: `net=/root/deploytmp/newkinds/w5f-k21.t4w` (or `expand_kinds.py` on the current teacher, e.g. ck10
   -> `ck10-k21.t4w`). The seat searches all 21 kinds by its header. Other seats (ck9, te-s3, greedy, rule) keep the old tree.
3. Generator env: add `MCTS_RECORD_KINDS=21` next to `MCTS_RECORD_FEATURES=5` (in `gen_v5b.py`'s `env=dict(..)`). Write into a NEW
   directory (21-kind schema).
4. Train: warm start from the expanded net (or the 13-kind net: `load_net` expands it), on the new shards plus old v5 shards viewed with
   `TI4_TARGET_KINDS=21` (zero-fill; old shards hold only old-kind records, without look-ahead values). Resharding old and new shards
   together needs that padding (glob +8, opt +143 for 13-kind shards). Keep `opt_pair.npy` with the shard (only `replay_extract` reads it;
   the trainer treats pairs as ordinary rows).
5. The trained net (header `kinds: 21`) is the next teacher; `kinds=13` on a seat disables the new kinds.

Expected volume: about 50-120 new-kind records per 21-kind Jol-Nar seat-game, fewer elsewhere (smoke: 105 of 467 records; Sucaban,
windows, retreat announcements and the hero most).

## Tests (all targeted; no heavy gate)

* `cargo test -p ti4-mcts-features --lib`: kind mapping (every new ask incl. the fused ones, off outside a scope, own seat only, 13-kind
  scope never searches them, old ids unchanged), schema. 9 passed.
* `cargo test -p ti4-mcts-lab --test features`: `the_new_kinds_append_columns_and_leave_the_old_layout_alone` for layouts (v3, 18), (v5, 18),
  (v5, 21): widths, unique names, an old-kind record = the 13 record + zero columns, a new-kind ask is delegated under 13 and its own column
  under 18/21; plus the 10 old tests.
* `cargo test -p ti4-mcts-lab --test newkinds_expand`: W5f vs `w5f-k18.t4w` and vs `w5f-k21.t4w` (Rust forward): bit-identical win/vp/logits
  on 1,279 old-kind questions of 2 rule-bot games each.
* `cargo test -p ti4-mcts --lib`: `fuse::pairs_are_enumerated_and_apply_in_lockstep_with_the_engine` (6 rule-bot games: pairs exactly for
  options with an immediate same-seat follow-up, refused options have none; applying a pair = the engine answering both questions in turn =
  the follow-up fork answered (state hashes); fused encoding one row per pair with the flag; `from_pairs` rebuilds the same encoding;
  look-ahead per menu option), `round::` (major set), `speed::` (new-kind budgets), and the rest of the crate's tests.
* Python `tools/mcts/tests/test_newkinds.py` (names, header unchanged for 13, expansion exact 13->18, 13->21, 18->21, a 13-kind shard viewed
  as 18) and the old `test_v3`, `test_v4`, `test_trainer`.
* Replay of old games (final build): 20 v5 tables (`/root/deploytmp/newkinds/replay/tables2.jsonl`, searching net seats, 13 with a Jol-Nar
  net seat) with the v5 flags (`TI4_MCTS_CARD_SET=te MCTS_RECORD_FEATURES=5 --bot-version 7 --no-support-trade`): answer logs 20/20
  identical to `/root/deploytmp/diversity/v5/answers.jsonl`, shards 20/20 byte-identical to the original v5 shards.
* Smoke (`/root/deploytmp/newkinds/smoke21`, `MCTS_RECORD_KINDS=21`, bot version 8): 3 games W5f-k21 64/16 as Jol-Nar vs 3 rule bots, 1 game
  4 x W5f-k21 16/4: all finished, 0 errors, 0 undetermined, every new kind searched (result line `counts[].by_kind`, `counts[].fused` =
  [chosen pairs, follow-ups answered, missed, fused nodes, pairs]). 467 records, new-kind records with policy targets: diplomacy 3,
  jolnar_hero 6, target 11, retreat 2, jolnar_agent 26, window 33, legendary_use 8 (all 8 fused), retreat_announce 16; loaded by the Python
  loader and the expanded net; `replay_extract --check`: 79 files equal (incl. `opt_pair`, the pair rows, the look-ahead), no drift.

## Risks

* Fusion of windows and retreats is refused in practice (see above); they are still searched as single steps (play or pass; stay or
  retreat), which replaces the coin flip, but the follow-up target is a separate node (max backup applies to `target` children).
* Look-ahead skips other seats' questions by their decline: a follow-up that exists only after an opponent's non-declinable answer reads 0.
* Search cost: forks per fused-kind expansion and per opening menu option; the hero at 256/64 (about 1,800 extra simulations per Jol-Nar
  game); about 25-40 Sucaban searches per Jol-Nar game at 64/16.
* An expanded net's new-kind priors start untrained (zero weights on the new columns; shared embeddings); the 16/4 targets are weak labels.
* Sucaban: the offer goes to the holder, the trade to the researcher (another seat's trade is the rule bot's).
* Old 13-kind shards in a 21-kind training have no look-ahead values on their menu rows.
* Do not mix layouts in one reshard without the padding view.
