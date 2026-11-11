# Lane L8 (self-play loop and training): resume

Branch `core-mcts-selfplay-1`, cut from `core-integration-30` (`9af209f48`). Not pushed, not deployed, live checkout untouched. Plan:
`git show core-theory-mcts:docs/MCTS_BOT_PLAN.md` 4.2-4.4; decisions in memory `project_mcts_bot_decisions`; the search `docs/L6_RESUME.md`,
the determinisation `docs/C8_RESUME.md`, the harness and the imitation net `docs/MCTS_PREP2_RESUME.md`. No heavy gate (by the brief):
targeted tests only. These crates stay out of production and the wasm (production graph check green).

## 1. What there is

| piece | where | what |
|---|---|---|
| determinised roots | `crates/ti4-mcts/src/agent.rs` | `Determinize::root(pos, seat, rng) -> Position`; `Hidden` (= `ti4_engine_search::determinize` from the searching seat, once per search, from the search's own stream) is `MctsAgent::new`'s default: **the search no longer peeks**. `PerfectInformation` only on request (`peek=1`, `mcts_selfplay --peek`) |
| scoring fallback | same | a determinised Score / Imperial root that refuses one of the candidates' picks (a C8 gap, section 5) is searched on the real position instead (`Counts::undetermined`, about 0.25 % of searches) |
| recorder | `crates/ti4-mcts/src/selfplay.rs` | `Recorder` (kept by `MctsAgent::recorder`): every search's root value (normalised, absolute seats); for the **full** searches of the playout cap the root's features (L1 `Encoder`, the actor's `Seen` of the real game, which the determinised root shows alike), the Gumbel improved policy over the candidates spread on the options (0 elsewhere), the meta (`net` = generation, `sims` = budget, `picked` = `played` = the searched pick); `td_lambda`; `Recorder::finish` into a `ShardWriter` |
| shards | `crates/ti4-mcts-features/src/shard.rs` | unchanged L1 format; `ShardWriter::push_finished` (a value target per record) and the optional `zo` column (the outcome, actor-relative); `z` holds the TD(lambda) target in self-play shards. The Python loader ignores `zo` unless asked (old shards and the imitation data load as before) |
| seat specs | `crates/ti4-mcts/src/seats.rs` | `SeatSpec::parse`: `rule` or `mcts:net=W.t4w,sims=F/S,full=0.25,gumbel=0,m=8,seed=..,peek=0,reuse=1` (or `eval=uniform|rule|...`); `NetCache`; `play_table(seed, specs, limits, record)`; `score` |
| generator | `crates/ti4-mcts/src/bin/mcts_selfplay.rs` | all four seats search with the net; `--mix 0.2` of the tables (by seed) have 1-2 rule-bot seats (not recorded; their win shares are a free strength signal); playout cap `--full` with `--sims F/S`; Gumbel `--gumbel 1` at the root; TD(`--lambda 0.95`); shards per worker per `--per-shard` games; `--max-secs` time box; `summary.json` |
| harness | `crates/ti4-mcts-lab/src/bin/mcts_eval.rs` | `mcts:` agents: when `--agent` or `--vs` is `mcts:...` every game of the run (baseline included, so pairs stay paired) goes through the core driver; bench (agent at each of 4 places, paired all-rule baseline) and gate (2 vs 2, swapped); all 24 seatings over seeds `s % 24`; per-faction, per-place, Wilson, paired deltas, SPRT; `--baseline-cache FILE` (all-rule games by seed, played once for the whole series); `--sprt-stop` (stop dispatching once the SPRT over the completed job prefix decides); `--max-rounds` (12); search counters in the report. The lab's `policy:` / `rule` / `random` path is unchanged |
| trainer | `tools/mcts/ti4mcts/selfplay_train.py` | from net_k's `.t4w`; the replay buffer (the shard directories of the last N generations) mixed per pool with `--imit-frac 0.25` imitation records (one-hot rule-bot targets + their outcomes: the regulariser); `model.losses` (policy CE vs the search target, smoothing 0.05; value CE on the 4-seat vector vs the TD target; 0.1 VP MSE); value subsampled per game (40 self-play, 10 imitation); AdamW lr 3e-4, warmup + cosine to 0.1; samples `min(--samples, --ratio x new records)`; held out: the newest generation's last shard (policy CE / top-1 vs the search, value CE vs TD and vs outcome) and 3,000 imitation held-out records (top-1 vs the rule bot = drift), before and after |
| loop | `tools/mcts/selfplay_loop.py` | gen 0 = the imitation net, benchmarked; gen k: self-play with the best net -> train net_k from the best on the window -> gate (candidate vs best, SPRT 0.5/0.55, early stop, at most `--gate-seeds`) -> bench (fixed seeds for every generation, cached baselines). Promote on H1, or undecided at the cap with share >= 0.5 (`undecided-kept-better`). Resumable (`state.json`, one JSON per finished step), prunes shards outside the window, `--workers` = half the cores, `--hours` budget, `report.json` + `report.html` after every step |

## 2. Tests

| test | what |
|---|---|
| `every_search_root_is_determinised_for_the_searching_seat` (ti4-mcts `tests/games.rs`) | a spy determiniser: one call per search, always the searching seat, `seen_digest` of the root = the game's for that seat, hidden state differs in >= 90 % |
| `a_determinised_root_that_refuses_a_scoring_option_falls_back_to_the_real_position` | over the scoring questions of rule-bot games seeds 7000-7005 the refusal is found (3 of 99), the agent's searches there fail no expansion and count their fallbacks (before the fix: a dead root edge, the search could not score that objective) |
| `self_play_tables_record_full_searches_into_shards` | 3 searching seats + 1 rule bot: one sample per search, one record per full search, pi sums to 1 inside the mask with mass on the played option, TD targets sum to 1, `zo` rotated to the actor (the winner's records have 1 at block 0), lambda 1 = the outcome, shard shapes as the loader checks |
| `seat_specs_parse`, `td_lambda_ends_in_the_outcome_and_mixes_the_next_values` | spec defaults (no noise, determinised), unknown keys refused; TD(lambda) by hand |
| L6's tests | all pass with determinised roots (13 + 1 unit, 5 game tests: rollouts to the end with 0 failed expansions, replay, determinism, 4 searching seats, A/B smoke) |
| `tools/mcts/tests` `SelfPlay` | a generation trains on the window with the imitation mix (held shard, samples of both kinds, the net loads back) |

`cargo test --profile gate -p ti4-mcts` (15 unit + 8 game tests, ~35 s); `VENV/bin/python -m unittest discover -s tools/mcts/tests` (12, 1 skipped).

## 3. Results

Run `/root/deploytmp/mcts-selfplay/loop1` (`state.json`, `report.json`, `report.html`, `loop.log`, per generation `gen<k>/{selfplay/summary.json,
net/{weights.t4w,model.pt,train.json},gate.json,bench.json,*.log}`), 08:25-13:39 UTC, 5.2 h, stopped by the 6 h budget before a 7th
generation. 4 workers / 4 torch threads (half of the 8 cores); the box was shared (load 8-11). Artifact page:
https://claude.ai/artifact/Pid2mStHMUNp9tMgZCrf3E (private).

Settings: self-play 32/8 simulations, full fraction 0.25, Gumbel scale 1, 20 % mixed tables, lambda 0.95, 30-minute time box (~650 games,
~75 k records per generation); training from the best net, window 3 generations, 2 samples per new record (~160 k samples, ~80 s at
~1,900 records/s), imitation mix 25 %, lr 3e-4; gate and bench at **64/16 simulations, no Gumbel noise, determinised roots**; gate at most
48 seeds x 2 (96 games, 4 searching seats); bench 96 seeds x 4 places = 384 agent games, the same seeds every generation (all 24
seatings x 4), paired with the cached all-rule games. About 51 minutes per generation (self-play 30, train 1.5, gate 10, bench 9).

Budget choice (24-seed probe, imitation net): 32/8 sims -> 33.3 % (Wilson 24.7-43.2), 64/16 -> 44.8 % (35.2-54.7); ~600 sims/s per worker
with the net (0.8 ms evaluator + 0.9 ms engine per simulation), 3.2 / 5.6 s per one-searcher game. `core-mcts-data-2` had no commit when
the run started: the run-v1 net was used throughout.

**Learning curve** (one MCTS seat against three rule bots; win share, ties split, round cap 12 by points; the rule bot's own share on these
seats is 25.0 %):

| net | win share | Wilson 95 % | paired Δ vs the rule bot on that seat | Δ VP | Δ vs gen 0 (same seeds, places) | mean VP | gate (cand. share, 96 games) |
|---|---:|---|---:|---:|---:|---:|---|
| gen 0 (imitation net + search) | 50.8 % | 45.8-55.7 | +25.8 ± 6.3 | +1.02 ± 0.27 | | 8.43 | |
| gen 1 | 56.8 % | 51.8-61.6 | +31.8 ± 6.3 | +1.18 ± 0.26 | +6.0 ± 6.0 | 8.59 | 55.2 %, kept (undecided) |
| gen 2 | 59.9 % | 54.9-64.7 | +34.9 | +1.20 | +9.1 ± 6.0 | 8.61 | 57.3 %, kept (undecided) |
| gen 3 | 60.4 % | 55.4-65.2 | +35.4 | +1.38 | +9.6 ± 6.2 | 8.80 | 39.6 %, **rejected** |
| gen 4 | 58.1 % | 53.1-62.9 | +33.1 | +1.30 | +7.3 ± 6.3 | 8.72 | 52.1 %, kept (undecided) |
| gen 5 | 59.6 % | 54.7-64.4 | +34.6 | +1.29 | +8.9 ± 6.0 | 8.71 | 55.2 %, kept (undecided) -> **best** |
| gen 6 | 65.9 % | 61.0-70.4 | +40.9 | +1.52 | +15.1 ± 6.0 | 8.94 | 47.9 %, rejected |

(Generation k's net is trained from the best before it; gen 6 was trained from gen 5. Each generation's candidate is benched, promoted or
not.) By faction, gen 6 vs the rule bot on the same faction: Sol 81 % (49 %), Letnev 78 % (20 %), Jol-Nar 76 % (16 %), Xxcha 28 % (16 %).
0 engine errors and 0 failed expansions in all runs; ~0.25 % of searches fell back from a refusing determinised scoring root.

Reading, honestly:

* **The search is the big step**: the imitation net alone (greedy) was 22.8 % (prep 2); the same net under 64/16 Gumbel search with
  determinised roots is 50.8 %, already two rule bots' worth. This needs 64/16 sims; at 32/8 it is ~33 %.
* **Self-play helps, modestly and noisily**: +6 to +15 pts over gen 0 on the same seeds (each Δ ± 6). Gens 2-5 sit on a plateau near
  58-60 %; gen 6 is the best bench (65.9 %), but one bench draw; the gate rejected it against gen 5. Six generations of ~650 games are
  ~4 k games: far less than the plan's 500-1,000 games per generation for many generations.
* **The gate is too small to mean much**: 96 games give ±10 pts; one SPRT never decided; gen 3 (bench 60.4 %) lost its gate 39.6 % and gen 6
  (65.9 %) 47.9 %. Head-to-head among similar nets and the benchmark against the rule bot need not agree (non-transitive), but mostly this is
  noise. The promotion rule (point estimate when undecided) is a weak filter; a bigger gate or promoting on the rule-bot bench would be
  sounder.
* **Imitation drift**: top-1 agreement with the rule bot on held-out imitation records went 81.7 % -> 73-76 % (the 25 % imitation mix
  holds it there); the net is moving away from the rule bot while winning more against it.
* **Value head**: CE against the outcome on one held self-play shard varies 0.48-1.14 between generations (one shard of ~20 games: too
  noisy to read a trend); the TD target CE improves within each generation's training.
* Self-play's own mixed tables (32/8 sims with Gumbel noise) give the MCTS seats 26-32 % against the rule bots' 23 %: exploration play
  is weaker than benchmark play, as expected.
* Xxcha stays weak (19-28 % vs the rule bot's 16 %), Sol strong for every player.

## 4. Checks

| check | result |
|---|---|
| `check_layers.py` mcts / search / core | 15 / 12 / 576 files, 0 violations |
| `check_production_graph.sh` (strict) | 0 violations, 0 failed controls |
| `clippy_core.sh` | ok, engine warnings 41 = baseline |
| `cargo clippy -p ti4-mcts-lab --all-targets` | no warning |
| `lint_core.sh` | 578 files, 0 hits |

## 5. Remaining / open

* **C8 gap (scoring):** `determinize` sometimes yields a copy whose stop refuses a Score option the question lists (a revealed public
  objective or the seat's own secret; depends on the draw; ~2 searches per 4-seat self-play game). Worked around in `MctsAgent` (fallback
  to the real position, counted); the root cause in `determinize.rs` / `rewrite_card_states` is not found. Repro: the regression test above.
* The gate is small (at most 96 games): with SPRT 0.5/0.55 it rarely decides; the loop keeps the point-estimate winner when undecided. A
  bigger gate (300-800 games) is the plan's number once the per-generation time allows.
* Next run: resume the same root (`selfplay_loop.py --root .../loop1 ...` continues at generation 7 from best gen 5; raise `--hours`), or
  start from gen 6's net. Better use of time: more self-play per generation (the trainer takes 80 s; self-play is the cost), a gate of
  200+ games or promotion on the rule-bot bench, the search budget 64/16 also at self-play if the box allows.
* Not done: the Plackett-Luce ladder (4.3), batched leaf evaluation, the faster net of `core-mcts-data-2` (no commit there when the run
  started), more self-play per generation (one night per generation in the plan).

## 6. Join notes

* `ti4-mcts`: `Determinize` changed shape (`root(pos, seat, rng) -> Position` instead of mutating a copy); `MctsAgent` gains `recorder`,
  `error_samples`; `Counts::undetermined`; `Searcher::first_error`; new modules `seats`, `selfplay`; new bin `mcts_selfplay`; dep `mimalloc`.
* `ti4-mcts-lab` now depends on `ti4-mcts` and `ti4-engine-search` (a dev-dependency cycle with `ti4-engine-search`'s dev-dep on the lab,
  which cargo allows).
* `ti4-mcts-features::shard`: the `done` tuple gains the optional outcome; `end_game` unchanged in output.
* With `core-mcts-data-2`: no file overlap expected except possibly `tools/mcts/ti4mcts/*` (this branch only adds `selfplay_train.py`).

Disk: target dir `/root/deploytmp/l8-target` deleted at the end; kept `/root/deploytmp/mcts-selfplay` (loop1 with the shards of the last
3 generations, the binaries used in `bin/`, the tools snapshot the loop ran from in `tools-mcts/`, probes; `loop1-old-bin` is the first
start with the binary before the scoring fallback, stopped after its gen-0 bench: 50.8 % as well).
