# Token split as a tree kind (core-mcts-tokensplit-1)

User decision 2026-11-15: TREE-SEARCH the command-token split. Background: docs/MCTS_WEAKNESS.md (branch core-mcts-weakness-1): the
status-phase split was a delegated (rule-bot) ask with the second highest flagged regret (9 of 20 fork points flagged, mean +0.17 win
share, 3 clear; the rule bot's "tactic 1 / fleet 3 / strategy 1" in R2 was beaten 5 times). Branch off core-mcts-diversity-1 (with the
merged new-kinds lane, 21 kinds). Nothing changes for any net or shard of 13/18/21 kinds.

## What the engine asks (verified; no engine change)

The multi-ask conversion (docs/MULTIASK1_RESUME.md, rules version 36, merged long before the v5 data) already made EVERY command-token
allocation ONE question whose options are complete allocations; the answer is one ordinary option pick (`Pick::Opt`), logged as one index
in the answer log like any other answer. Nothing is sequential any more, so there is nothing to fuse and no protocol to unify:

| ask (`choice/strategy.rs`) | where | options | wire id |
|---|---|---|---|
| status gain (81.5, first sentence) | `rules/token_gain.rs` | NO question: every owed token goes to the tactic pool (`STATUS_GAIN_POOL`), the redistribution follows | none |
| `StatusRedistribute { total, floor }` (81.5) | `driver/windows/status_finish.rs` `Redistribute`, every seat in initiative order | `Opt::Split{tactic,fleet,strategic}`: every final split of the sheet's `total`, fleet >= `floor` (2; Letnev 0 from rules 4) | `t\|f\|s` |
| `WarfareRedistribute { total, floor }` | Warfare primary (`rules/strategy_primaries.rs`) | the same `Split`s | `t\|f\|s` |
| `TeWarfareRedistribute{,After}` | Thunder's Edge Warfare, before / after the free tactical action | the same `Split`s | `t\|f\|s` |
| `GainPool { left }` (52.4) | Leadership's 3 free + bought tokens, Warfare's 1, Summit, explorations, agenda riders, Lead from the Front, ... | `Opt::Gain{tactic,fleet,strategic}`: every split of the `left` gained tokens (`gain_pool_choice`) | `t\|f\|s` (kind `gain`) |
| Predictive Intelligence `Technology(Restack)` | end of turn | `TOpt::Split` (floor 0, keeping the split keeps the card ready) | not in the kind (the rule bot keeps the split; it is an exhaust-the-card decision) |
| Leadership purchase `Production(Purchase)` | Leadership | one multi-pick (`buy:N+atoms`) | not in the kind (handled by `lead=product` / the Secondary kind) |

So the coordinator's "change the engine to get uniform" condition does not apply: all token distributions are already the same shape
(one ask, the whole allocation as one answer; constraints: the sum and the fleet floor), no RULES_VERSION step is needed, nothing composes
with the Sabotage-order bump (36 -> 37), and saves / alpha / wasm / web are untouched. The web client already shows the split as one plan
(`web/src/components/StatusTokenPlanHost.tsx`: pool steppers over the final pools, `redistributionProblem` checks the floor; the gain uses
the same pools UI in `CommandTokenPanel.tsx`): no UI change. The rule bot answers `status_redistribute_tokens` / `warfare_redistribute_tokens`
with `pick_redistribution` (fleet at `fleet_wanted`, the rest split evenly, an odd token to tactic; opening: tactic heavy) and
`gain_command_token` with `pick_token_pool`.

## The kind

`TreeKind::TokenSplit`, name `token_split`, id **21**, appended (layout **22**). `ask_tree_kind`: `Strategy(StatusRedistribute |
WarfareRedistribute | TeWarfareRedistribute | TeWarfareRedistributeAfter | GainPool)`. A new kind: searched only by a net whose header has
`kinds: 22`, only at the own seat (an opponent's split stays the rule bot's, the opponent model); every older net (13/18/21) delegates it
exactly as before (scope check `k.index() < known`).

**Options = the engine's options** (every option is already one complete allocation, a distinct multiset of pools). Candidates
(`ti4_mcts::canon::candidates` -> `token_split_cap`): all options when at most `TOKEN_SPLIT_CAP` = 12, else 12: the rule bot's own split
always, then the fewest tokens moved away from it (L1 of the pools; from the pools now if the rule bot gives nothing), a fleet pool below
the biggest supply-counting stack after, then the option order. Deterministic in the position (the rule bot's pick has no random part
here; the thread's rule-bot memory is saved and restored), so the recorder and `replay_extract` derive the same set. Example: total 8,
floor 2 has 28 splits; the 12 kept are the rule split, its 6 one-token moves and the closest two-token moves.

**Option features** (`encode::TS_COLS` = 10, layout 22 only, after the pair columns; zero on every other kind's options):
`ts_tactic/fleet/strategy` (pools after the option, /8; a gain is now + gain), `ts_delta_*` (after - now, /4), `ts_supply_headroom` (fleet
after - most supply-counting ships in one system, /4), `ts_sheet` (tokens on the sheet after, /16), `ts_spent` (own command tokens on the
board, /8), `ts_gain` (a gain split, not a redistribution). Global: `ask_token_split` (the last global column).

**Records**: an ordinary single-step record (no `opt_pair`); every option is a row, the option mask is the candidate set (a capped node's
other rows are masked, `Recorder::note`), `pi` over the candidates. `replay_extract` carries the mask over for token-split records (no
filter check there).

## Budget

Plain seat budget (`new_kind_sims` default: 64/16 on the S5 seats); `kb=token_split@F/f` sets it (a rule naming it wins; `kb=all` still
covers only the 13 old kinds). It is **not MAJOR** (`round.rs`): at the status phase the round horizon (the next strategy phase) comes right
after the split, so a round tree over it would be one ply of net leaf values, which is what the default search at the root does anyway; and
inside an action-phase round tree, branching on a status split just before the horizon only divides the visits without adding depth (the
policy answers it there). At the real root it gets the default search with the plain budget. It is **not minor** for the adaptive
schedule: do not put it in `MINOR` of `make_v5c.py` (16/4) nor in the policy-loss mask list of `selfplay_train.adapt_mask` (unchanged; the
comment says so). Example seat key:

    mcts:net=/root/deploytmp/tokensplit/w5f-k22.t4w,sims=64/16,kb=menu+activate+jolnar_hero@256/64,kb=secondary+score+imperial+peace+agent_planet+agent_infantry+research+construct+target+window+legendary_use@16/4,...
    # explicit (same as the default): ...,kb=token_split@64/16
    # the same net without the kind: kinds=21

## Switch steps for main

1. Build `mcts_tables` and `replay_extract` from this branch (the PGO+v3 recipe applies unchanged). Smoke-tested plain release binaries:
   `/root/deploytmp/tokensplit/mcts_tables.ts22`, `replay_extract.ts22`.
2. Teacher nets: `/root/deploytmp/tokensplit/w5f-k22.t4w`, `ck10-k22.t4w` (made by
   `tools/mcts/expand_kinds.py IN-k21.t4w OUT-k22.t4w`; 13 -> 22 gives the same bytes as 21 -> 22). For a newer teacher:
   `/root/mcts-venv/bin/python tools/mcts/expand_kinds.py NET.t4w NET-k22.t4w` (default `--kinds 22`).
3. Generator env: `MCTS_RECORD_KINDS=22` (instead of 21) next to `MCTS_RECORD_FEATURES=5` (`gen_v5c.py`, `loop_v5k.py`'s `run_tables`);
   write into a NEW shard directory (22-kind schema).
4. Train with `TI4_TARGET_KINDS=22` (instead of 21 in `loop_v5k.py`): 13/18/21-kind shards are viewed zero-filled (+1 global, +10 option
   columns from 21); warm start from the expanded net (`load_net` expands a smaller-kind net on a 22-kind schema by itself).
5. The trained net (header `kinds: 22`) is the next teacher; `kinds=21` on a seat switches the token split back to the rule bot.

## Engine detail: the tape

The engine keeps a job's answers on its tape and commits them when the job ends: a seat's status split shows in the pools only after
every seat has redistributed (Leadership's free gain: after the purchase and its gain; TE Warfare's "before" split: after the free
tactical action). So inside one job a later question sees the pools from before the job (also the `ts_*` "now" pools). The lockstep test
plays on to the commit.

## Window loop (found by the smoke, fixed in the agent)

The 4 x MCTS 16/4 smoke game hung (one table running > 8 min; the engine's `Resolver::run_window` re-running an ever longer job). Cause,
in the `window` kind of docs/MCTS_NEWKINDS.md, not the token split: a `Reaction(Window)` searched by the net picks the action-card slot
(`reaction:sol:SYSTEM_ACTIVATED:after`), the follow-up is `Cards(PlayCard {..})` (NOT `Reaction(PlayCard)`, which is what `kind.rs`
maps and what `fuse::is_follow` expects, so windows are never fused and the card question goes to the rule bot), the rule bot declines,
the engine re-asks the same window, the net picks the slot again: forever (here from decision 764 on, 165 times in 40 s). The 21-kind net
can hit it too (it did not in the earlier smoke by chance). Fix here (`MctsAgent::decide`, `play_declined`): after the seat declined a
`Cards(PlayCard)`, the window asked at once again is answered by the rule bot (the decline). It fires only in that slot-then-decline
pattern (13-kind seats never search windows; the v5 replay below is byte-identical). Proper fix for the window lane: map
`Cards(PlayCard)` as the window's follow-up (kind and fusion) and drop the (slot, decline) pair.

## Tests (all targeted; no heavy gate)

* `cargo test -p ti4-mcts-features --lib`: 9 passed (kind mapping: the five token asks -> `token_split` id 21, off under 21 kinds and
  outside a scope, not fused).
* `cargo test -p ti4-mcts --lib canon::`: `token_splits_are_complete_allocations_capped_with_the_rule_bots_split` (6 rule-bot games:
  148 GainPool, 120 StatusRedistribute (2,110 options, 75 capped), 35 + 35 TE Warfare before/after; every option a distinct complete
  allocation within its constraints; candidates = min(options, 12), sorted, deterministic, always the rule bot's split; 1,570 candidate
  redistributions answered and committed exactly as the encoder's pools; the rule bot's answer = its candidate (state hash)).
  `fuse::` (pair flag position for layout 22), `round::` (not major), `speed::`, `agent::` (the window-loop guard's decline reading); the
  whole `ti4-mcts --lib`: 33 passed.
* `cargo test -p ti4-mcts-lab --test features`: 12 passed, incl. `the_token_split_appends_columns_to_the_fused_layout` (216 token splits,
  2,860 other questions: 22 = 21 + `ask_token_split` + 10 option columns; every other question's 21-kind record + zeros; delegated under
  21, own column under 22; `ts_*` = the allocation) and the updated layout test with (5, 21) and (5, 22).
* `cargo test -p ti4-mcts-lab --test newkinds_expand`: the old checks (W5f vs k18 / k21: 1,279 questions bit-identical) and
  `the_token_split_net_is_the_fused_net_elsewhere`: `w5f-k22` vs `w5f-k21` and `ck10-k22` vs `ck10-k21`, 1,574 non-token-split
  questions (old and other new kinds) bit-identical win/vp/logits each; 119 token splits run.
* Python `tests.test_newkinds` (names 22, `extra_opt(22)`, expansion exact 13/18/21 -> 22, a 21-kind shard viewed as 22 is a zero fill),
  `test_v3`, `test_v4`, `test_trainer`: 25 OK.
* Expansion: 13 -> 22 (`reach-w5f/weights.t4w`) gives the same bytes as 21 -> 22.
* Replay of 20 old v5 games (`/root/deploytmp/newkinds/replay/tables2.jsonl`, `TI4_MCTS_CARD_SET=te MCTS_RECORD_FEATURES=5 --bot-version 7
  --no-support-trade`, final binary): answer logs 20/20 identical to the originals, shards 20/20 (400 files) byte-identical to
  `/root/deploytmp/diversity/v5/shards`.
* Smoke (`/root/deploytmp/tokensplit/smoke22`, `MCTS_RECORD_KINDS=22`, bot version 9): 3 games W5f-k22 64/16 vs 3 rule bots, 1 game
  4 x W5f-k22 16/4: all finished (7-8 rounds, 8-9 s each), 0 errors, 0 undetermined; token-split searches per seat-game 11-16 (about
  two per round: the status split and the gains); 443 records, 20 token-split records (full searches), 17 of them capped (masked rows, no
  policy mass outside the candidates); loaded by the Python loader on the 22-kind schema and run through `w5f-k22`; `replay_extract
  --check`: 79 files equal, no drift.

## Risks

* The expanded net's token-split prior starts untrained (zero weights on the new columns): until trained, the search's prior on splits is
  the shared option embedding; at 64/16 the search mostly decides.
* The cap keeps splits near the rule bot's; a far-away split (e.g. all-in fleet) is only a candidate when the question has at most 12.
* Gains (`GainPool`) are searched too: more searches than one per round (Leadership's gains of every follower).
