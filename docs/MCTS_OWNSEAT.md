# Own-seat rules in delegated answers (W5f, step 4)

## Decision (user, 2026-11-16): `own_split` adopted, default ON for every MCTS seat

* **What it does.** At the round-2 status redistribution (`status_redistribute_tokens`) an MCTS seat plays its answer's split with one
  token moved to tactic (from fleet when fleet >= strategy, else from strategy), when that split is an option; typically 1/3/1 -> 2/2/1.
  Every other question is untouched. Code: `crates/ti4-mcts/src/diversity.rs` (`own_split`, `plus_tactic`), applied in
  `MctsAgent::decide` (`crates/ti4-mcts/src/agent.rs`) when `Config::own_split` (default `true`) is set.
* **Where it is on.** Every seat that plays through `MctsAgent`: the harness's MCTS seats (`mcts_tables`, `mcts_selfplay`, the league /
  fork / throwaway tables) and the server's net bot (`ti4-mcts-bot`, which builds its `Config` from the default). Rule-bot seats
  (opponents) are unchanged. The offline wasm build has no net seat (rule bot only), so nothing there.
* **Off switch** (old references stay reproducible):
  * seat key `split=off` (`mcts:...,split=off`; `split=on` is the default);
  * the table line's per-seat xp object `"own_split": false` (overrides the seat key; `"own_split": true` switches it on, also on a
    rule seat, as in the bench).
* **Rules / replays.** No rules-version change (`RULES_VERSION` / `MIN_SUPPORTED_RULES_VERSION` untouched): the rule only changes which
  legal answer the bot gives. Old games, their replays, `replay_extract` and answer logs are unaffected (they carry the answers given).
* **Result lines.** `mcts_tables` writes `"own_split": [0|1 per seat]`; lines without the field are split off.
  `tools/mcts/diversity/paired_diff.py` and `eval_summary.py` add the net seats' state (`split` / `nosplit`) to the flag tuple, and
  `paired_diff` warns when two files differ.
* **References.** From now on a bench reference is **split on**. `b960-w5f-S2` was played split OFF: keep it as the
  **`S2-nosplit`** reference (compare it only with `split=off` / `"own_split": false` runs). Not re-run; whoever re-baselines next
  names the split-on reference here (e.g. `S2-split`).
* `own_capital` (production "capital" bundle) was dropped (flat) and is not ported; it lives only on `core-mcts-ownseat-1`.

## Gate (3,694 seeds, paired vs b960-w5f-S2)

| flag | win % | VP | margin |
|---|---|---|---|
| own_split | +0.95 +- 0.79 | +0.07 +- 0.03 | +0.12 +- 0.05 |

## History: the step-4 bench (`core-mcts-ownseat-1`, commits 3c3031f30, 4cf89c0f0)

Two per-seat xp flags, set only on the net seat: `own_split` (above) and `own_capital` (at a production window play the "capital"
candidate of `prodplan::candidates` when it spends more than the rule bot's bundle). Bench scripts `tools/mcts/ownseat/bench.py` /
`paired.py` on that branch (b960-w5f-S2 tables, seeds 1,000,000-1,000,959; results in `/root/deploytmp/ownseat/`). The knob-off run on
the new binary was identical to b960-w5f-S2 in all 812 pairs it played.

| flag | pairs | win % | VP | margin |
|---|---|---|---|---|
| own_split | 849 / 960 | +1.65 +- 1.61 | +0.11 +- 0.06 | +0.19 +- 0.10 |
| own_capital | 617 / 960 | +0.00 +- 1.86 | +0.02 +- 0.07 | -0.10 +- 0.12 |

own_split passed the +1 bar on its point estimate and went to the gate (above); own_capital showed nothing and was dropped.
