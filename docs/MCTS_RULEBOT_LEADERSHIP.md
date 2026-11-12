# Rule-bot knob `leadership_multi` (staging for the next bot version)

Question (docs/MCTS_BUDGET_BUILD.md section 10): the harness's rule bot answers the Leadership token purchase with ONE atom (0 or 1 token per
purchase point); the product function `ti4_rule_bot::multi_answer` buys several (tokens while tactic + strategy pools are below `enough_tokens`,
nothing saved, six influence kept while Mecatol Rex is in reach). Branch `core-mcts-rulebot-leadership-1`, cut from `core-mcts-budget-build-1`.
`BOT_VERSION` / `MAX_BOT_VERSION` unchanged: a staging knob (thread-global, default off in every version, set by the bench harness like the v7 knobs).

## Definition

* Tuning key `leadership_multi` (bool, false in all versions, asserted in the tuning test). Place mask `tuning::lead_multi_for(place)`: the knob on for
  every rule-bot seat, or the place flagged for this table (`set_lead_multi_places`).
* Wiring: `RuleBotAgent::decide` (`crates/ti4-engine-search/src/agent.rs`), the path every rule-bot seat, every fork of a search and the MCTS seats'
  non-tree asks take. At a `Production::Purchase` ask (Leadership primary and secondary; the secondary's yes/no is unchanged and the purchase that follows has
  min 1) with the knob on for the actor, the answer is the purchase set for `product_tokens(pos)` tokens = the `buy:N` of `multi_answer` on the rendered
  question, clamped to the ask's `[min, max]`, paid starting from the atom the one-atom path would have picked. `lead=product` of the MCTS seat spec now calls the
  same `ti4_engine_search::agent::product_tokens`, so both agree on the count by construction. The server's `smart` bot / MCTS seats are not changed.
* Harness: `mcts_tables --rule-leadership-multi` (all rule-bot seats), `--rule-leadership-multi-seat N` (repeatable; place N), a table line's `"lead_multi": [places]`
  (rule-bot seats at those places; also what a net seat's opponents use: the search forks model them with the knob too), `--lead-log` (adds `"lead": [[seat, round, tokens], ...]`
  to a line; rule-only tables).
* Tests: `leadership_multi_off_plays_the_seeing_game_and_on_buys_the_product_count` (engine-search: off = no multi purchase answer, flagged place and global on buy exactly the
  `multi_answer` count at every purchase question, off again replays the first game identically); the quick-game pin `fd54dc6c956758bc` (blind agent, unchanged) passes;
  48 all-rule tables with the knob off are identical (vp, round, z) to the same tables on the parent branch's binary. No heavy gate was run.

## Rows (Support knob `no_support_trade` ON everywhere; seeds 1,000,000-1,000,959, 24 seatings x 4 places; rule bots v7)

a. Rule-bot seat: four rule bots, the tested seat (the place of the table line) with the knob on, others off; paired by seed against the all-off table.

| row | win share | paired d share (SE) | VP | dVP (SE) | P(improve) | tokens/game |
|---|---|---|---|---|---|---|
| all off (tested seat) | 25.4 % | | 7.26 | | | 4.96 |
| tested seat `leadership_multi` | 31.9 % [29.0, 34.9] | **+6.5 (1.7)** | 7.66 | **+0.40 (0.08)** | 54.6 % [52.0, 57.4] | 15.34 |

(240 seeds: 32.1 % vs 26.2 %, +5.8 +- 3.3, +0.37 VP.) Tokens by round R1..R9 (tested seat): off 0.13 / 0.49 / 0.84 / 0.88 / 0.90 / 0.83 / 0.55 / 0.27 / 0.06;
on 0.17 / 0.96 / 2.80 / 2.90 / 3.02 / 2.85 / 1.75 / 0.73 / 0.15. Purchase points per game 5.2 off, 4.8 on (the seat buys more, so it has less influence at later points).
By faction (d share / dVP, n=240 each): Xxcha +13.8 / +0.86, Letnev +10.4 / +0.47, Jol-Nar +3.8 / +0.20, Sol -2.1 / +0.07.

b. Opponents get it: scratch-v3 64/16 net seat against three rule bots with the knob on (net seat off); reference row is the 960-seed knob-on `base_ns960` (55.7 %, 8.54 VP, opponents off).

| row | win share | d share vs reference (SE) | VP | dVP (SE) | P(improve) |
|---|---|---|---|---|---|
| reference (opponents off) | 55.7 % | | 8.54 | | |
| opponents `leadership_multi` | 44.5 % [41.4, 47.6] | **-11.2 (2.0)** | 8.16 | **-0.38 (0.08)** | 44.7 % |
| opponents on, net seat `lead=product` | 51.4 % [48.2, 54.5] | -4.4 (2.0) | 8.26 | -0.28 (0.09) | 46.6 % |
| `lead=product` vs opponents on, paired | | **+6.9 (1.9)** | | +0.10 (0.08) | 52.0 % |

By faction of the net seat, opponents-on d share / dVP: Sol -15.0 / -0.59, Letnev -11.2 / -0.43, Xxcha -10.8 / -0.35, Jol-Nar -7.9 / -0.15.
The benchmark opponents get about 11 points stronger against our net; with `lead=product` the net recovers 6.9 of them (the same size as its earlier +6.4 gain), so the
"net vs rule bots" win share falls from 55.7 to 44.5 % if the knob is shipped and the net seat is left at one atom. Caveat (memory project_mcts_opponent_model_rule): inside the net
seat's forks the opponents are modelled with the knob on (their real policy), which is correct.

c. Symmetric: all four rule bots with the knob on vs all off (table level, 960 tables).

| row | total VP / table | rounds / game | tokens / game (all seats) | finished |
|---|---|---|---|---|
| all off | 28.77 | 7.16 | 19.8 | 100 % |
| all four on | 28.89 | 6.97 | 60.1 | 100 % |

Tokens by round all on: 0.73 / 3.89 / 11.06 / 11.89 / 12.16 / 10.71 / 6.96 / 2.19 / 0.47. The seat-level share in this table is symmetric (all-on vs off place-seat d +0.9 +- 1.8, noise).
Games are 0.19 rounds shorter (about 2.6 %), the VP total is unchanged: a symmetric knob does not change who wins on average, it speeds the game up.

## Other single-atom answers that may under-answer (listed, not changed; expectations, only Leadership was measured)

`multi_answer` / `answer_text` handle only kinds `payment` and `purchase`; every other ask is answered with the one `choose` option by every bot today.

| multi-ask (docs/MULTI_ASK_THEORY.md) | answered today | expected size |
|---|---|---|
| Leadership purchase (C) | one atom = 0 or 1 token (this doc) | measured: +6.5 points, +0.40 VP |
| payment of a bill (D), about 594 asks in the suite | one atom (`pick_pay`), the engine fills the rest in canonical order; `pay_set` repeats `pick_pay` on what is left | small: differs only when the bill needs 2+ atoms (which planets/trade goods), a few asks per game; no effect on counts, only on what stays unexhausted |
| hand-limit discard (G), removal of units over capacity/supply (H) | one atom; the engine completes the set canonically (not in `multi_answer`: kind `discard` and `RemoveSet` return None) | small to medium for removal (which ships die, 232 asks / suite, k mostly 1-3); small for discards (k mostly 1) |
| gain pools (A, B, E), restack (F) | answered one token / one move at a time by `pick_token_pool` / the restack rule, which is the same sequential policy `multi_answer` would apply | none expected (already the multi answer in sequence) |
| Politics (P) | two single asks, one per agenda | none expected |
| production build loop (Q), combat hits (R), movement (S) | single asks by design (order dependent, not multi-asks) | n/a |

## Recommendation

Stage `leadership_multi` for the next bot version: +6.5 +- 1.7 points of win share and +0.40 VP for one seat against three bots that do not have it, and no change
to who wins when all four have it (rounds -0.19). It is a cheap change with a positive estimate (user rule 2026-11-09). Two consequences to decide when it ships:
(1) the net-vs-rule-bot benchmark falls by about 11 points (55.7 -> 44.5 %) unless the MCTS seat also buys by the product count (`lead=product`, 51.4 %): re-baseline the
benchmark rows with the knob on or report both; (2) for the server's `smart` bot and the MCTS seats the product count has to be wired into the live answer path
(`answer_text` has no caller outside tests; only the harness path `RuleBotAgent::decide` is changed here). Data: `/root/deploytmp/rulebot-lead/results/` (off, tested, all, net, netprod; analysis
`tools/mcts/choose/leadmulti_analyze.py`, tables `leadmulti_tables.py`).
