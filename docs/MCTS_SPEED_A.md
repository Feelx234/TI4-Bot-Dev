# MCTS speed, lane A: everything around the net and the search (2026-11-15)

Branch `core-mcts-speed-a` (from `core-mcts-diversity-1`). Request (Felix, 2026-11-15): speed up the training-data generation. Lane A:
engine steps, forks, the delegated rule-bot segments, the feature encoder, recording, hashing, allocation, harness. Lane B has the net
forward pass (`docs/MCTS_SPEED_B.md`), lane C the search algorithm and the build flags. Not pushed, not deployed; nothing of the
generator's live binaries or worktree was touched.

**Result: the same games, 12.5 % fewer instructions at 64/16 and 11.6 % at 256/64; CPU per game 6.11 -> 5.05 s at 64/16 (-17 %)
and 20.1 -> 17.0 s at 256/64 (-16 %), medians; cycles -14 % at both budgets. Every change is exact: result lines, answer logs and shards byte-identical, answer-log replay clean.**

## Setup

* Bench: the first 10 tables of `diversity/loop/b960-ck9.tables.jsonl` (ck9 at 64/16 vs 3 rule bots), and the same 10 with
  `sims=256/64`. Flags and env as the production generator (`tools/mcts/diversity/gen_v5b.py`) plus the bench's own:
  `--bot-version 7 --no-support-trade --rule-leadership-multi --record DIR --answer-log FILE`, `TI4_MCTS_CARD_SET=te
  MCTS_RECORD_FEATURES=5 TI4_REACH_CACHE=1`, 2 workers on the two cores reserved for this lane (`taskset -c 12,13`).
  Script: `/root/deploytmp/speed-a/bench/run.sh`, comparison `cmp.py`, profile classifier `classify.py` (same folder).
* Build: the release profile (thin LTO, 1 codegen unit, default `x86-64` target as the live `mcts_tables`; lane B measured with
  `x86-64-v3`, which is why its net share is lower) with line tables; for the profile the same with `-C force-frame-pointers=yes`
  (DWARF unwinding gave no user stacks for the worker threads). Separate target dirs `/root/deploytmp/speed-a-target{,-fp}`.
* The box was fully loaded (load 15-19 on 16 cores). CPU time (user+sys) moves by +-8 % between runs of the same binary, so the
  deterministic number is the **user-mode instruction count** (`perf stat -e instructions:u`, identical to 0.1 G between runs of one
  binary), and user-mode cycles are the honest cost.
* Baseline check: the base binary reproduces `b960-ck9.jsonl` (vp, z, round, counts) on all 10 tables.

## Profile (before), top-down by component

`perf record -g` (999 Hz) on 3 tables, one worker, each sample charged to the innermost frame that belongs to a component (so the
allocator, `memcpy` and the engine queries a component calls count for it). 64/16: 20,828 samples; 256/64 (2 tables): 28,950.

| component | 64/16 | 256/64 | notes |
|---|---:|---:|---|
| net forward (`ti4_mcts_net`) | 27.4 % | 25.4 % | gemm alone 19.8 %; lane B |
| rule bot (delegated + the 3 rule seats) | 24.6 % | 29.1 % | in a search 15.6 % / 28.9 %; `backward::verdict` (PlanCtx) 13.5 % / 15.1 %, ~1.9 ms per call |
| engine step (answer, resume, drivers) | 17.4 % | 17.0 % | combat texts interned every run 3.3 %; ability registry 1.7 %; core clones inside the drivers 2.7 % |
| encode (frame, blocks, reach counts) | 13.2 % | 12.5 % | `movable_counts` route search 3.7 % |
| f16 rounding of the net input | 3.4 % | 2.8 % | software round trip with `powi` |
| fork/clone + drop of positions | 5.2 % | 5.5 % | |
| search bookkeeping | 3.9 % | 3.6 % | lane C |
| render (the rule bot's question) | 1.4 % | 1.6 % | |
| waste filter / candidates | 1.1 % | 0.9 % | |
| determinize | 0.8 % | 0.2 % | |
| recording, answer log, result JSON | 0.5 % | 0.1 % | shard writing is negligible |
| allocator (self, all components) | 4.7 % | 5.4 % | mimalloc is already the allocator |

After (b3, the same 3 tables, 16,884 samples against 20,828: -19 % cycles in this profile run): net forward 5,386 samples (unchanged
code; -6 % is the noise of the box), rule bot 5,124 -> 3,866 (-25 %), engine step 3,624 -> 2,701 (-25 %), encode 2,749 -> 2,043 (-26 %),
f16 708 -> 186 (-74 %), fork/clone 708 -> 625, the rest unchanged. Shares after: net 31.9 %, rule bot 22.9 %, engine 16.0 %, encode 12.1 %.

Per-game fixed costs are negligible (the net is loaded once per process, `NetCache`; a game start is ~4 ms). The answer log and the
shards cost < 0.2 %.

## Changes (in order of gain), each exact

| # | change | where | gain (instructions, 64/16) | exactness argument |
|---|---|---|---:|---|
| 1 | interned combat texts with remembered indices: `Interner::intern_hinted` / `Render::code_hinted` | `ti4-engine-core` interner, `ti4-engine` `combat_live` | ~2.7 % (combat texts 3.3 % -> 0.6 %) | a hint is used only when the table holds exactly that text at that index; the texts of a table are distinct (flag `distinct`, false for a table sealed with a repeat), so it is the index `intern` finds; else `intern` as before. Test `intern_hinted_is_intern` |
| 2 | the actor's `moves` column (`Seen::movable_counts`) through the reach cache | `ti4-mcts-features` `reach_cache::movable_counts`, `encode` | ~2.1 % (route search in the encode 3.7 % -> 1.5 %) | same key as the reach tables (`ReachFacts`, the movement inputs of that seat; `==` on everything but the board digest): the count of a destination is the number of ships `movable_each` reports, so the key is sound for it; also only with `TI4_REACH_CACHE` on. `TI4_REACH_CACHE=verify` recomputes every hit: 3 tables, no mismatch |
| 3 | `f16_round` fast path (zero, normal half range) | `ti4-mcts-features` `npy` | ~2.3 % (3.4 % -> 1.1 %) | bit-identical to `f16_value(f16_bits(x))` for all 2^32 inputs (run once standalone in release, 25 s; tests `f16_round_is_the_round_trip` and the ignored exhaustive one). Lane B wrote the same idea (`/root/deploytmp/speedb-f16.patch`) |
| 4 | `backward::verdict` once per decision | `ti4-rule-bot` `backward`, `lib::choose_explained_view` | ~1.6 % | 562 verdicts per game, 68 of them repeats in the same decision (uprobes); the verdict is a function of the view, the seat and the tuning; the memo is keyed by the view's address inside the scope of one `choose_explained_view` (the view outlives the scope) and the seat; a repeat sets the same gather/pile memory |
| 5 | content lookups by id hashed | `ti4-content` `loader` | 2.0 % (b1 -> b2) | a second index (`HashMap`, own multiply-rotate hasher) answers `get` / `resolve_id`; the `BTreeMap`s stay the ones iterated; ids are unique (the loader refuses a duplicate) |
| 6 | the real board's goal list once per decision | `ti4-rule-bot` `objectives::goals` | 1.4 % (b2 -> b3) | 42,778 `goals` calls per game for 9,345 decisions; only `Imagined` empty is memoised, in the same scope as 4 |
| 7 | agenda vote `cheapest_planet`: subset sums one addition per mask | `ti4-rule-bot` `agenda_vote::best_subset` | small at 64/16, ~2.5 % of 256/64 before | same masks in the same order, same totals (integer sums), so the same tie-break; test `best_subset_is_the_plain_enumeration` (3,000 random cases) |

Changes 1, 4, 5, 6, 7 live in crates of the browser build. They are compiled out of the wasm target
(`cfg(not(target_arch = "wasm32"))`; the wasm path keeps the old code) because the raw wasm size budget has no margin
(`crates/ti4-wasm/size-budget.json`).

## Measurements (CPU seconds per game = user+sys / 10; instructions and cycles for all 10 games)

| binary | 64/16 CPU s/game (runs) | median | 64/16 instructions | 64/16 cycles |
|---|---|---:|---:|---:|
| base | 7.04 6.18 6.25 6.03 5.96 6.28 5.86 5.77 | 6.11 | 578.2 G | 202-214 G |
| b1 (1-4, 7) | 5.28 5.48 5.76 5.64 | 5.56 | 523.4 G (-9.5 %) | 190 G |
| b2 (+5) | 5.35 5.28 | 5.32 | 512.9 G (-11.3 %) | 182-184 G |
| **b3 (+6) = branch head** | 5.05 5.16 4.91 | **5.05 (-17 %)** | **505.7 G (-12.5 %)** | 171-179 G (-14 %) |

Second set of 10 tables (ids 10-19, 64/16, one run each): base 6.19 s, 593.6 G instructions; b3 5.14 s, 518.8 G (-12.6 %).

| 256/64 | CPU s/game (runs) | median | instructions | cycles |
|---|---|---:|---:|---:|
| base | 21.68 20.14 19.39 | 20.14 | 1,966.2 G | 676-739 G |
| b3 | 16.86 17.01 16.98 | **16.98 (-16 %)** | 1,738.5 G (-11.6 %) | 588-592 G (-14 %) |

The first base runs were made while this lane's own builds ran on the same two cores (their CPU time is inflated a little, the instruction
counts are not); the spread of CPU time between runs of one binary is up to 8 %, so read the instruction and cycle counts first.
Expected effect on the generator: the share of these components is the same in its all-net tables (the rule bot is a smaller part when
fewer seats are rule bots, the encode and engine parts larger), so about -12 % instructions / -14 % cycles, i.e. roughly 1.15x more
games per core hour, on top of lanes B and C.

Exactness of the final binary (b3) against the base binary:
* 64/16, 20 tables (two sets of 10): result lines (vp, z, round, counts, finished, factions, records, win, vp_t, acts_total), the
  answer-log lines and all shard files (decompressed) identical. 256/64, 10 tables: identical. Every intermediate binary was checked the
  same way on its runs.
* 256/64: two runs of b3 against two of base: identical.
* Answer-log replay (`replay_extract --features 5 --check`) with the new engine and encoder: the base run's logs (10 games), the b2 run's
  (10) and the b3 run of tables 10-19 (10): 190 / 190 files equal each time, no drift, end digests equal, no errors.
* Targeted tests: `ti4-engine-core` interner (incl. `intern_hinted_is_intern`), `ti4-rule-bot` `best_subset`, `ti4-content` loader,
  `ti4-mcts-features` npy: all pass. `cargo check -p ti4-wasm --target wasm32-unknown-unknown`: compiles, no new warnings (the wasm size itself was not built). No heavy gate.

## Not done (with the reason), and what is left

* **Lane B's measured repeat of net inputs (23-27 %)**: B caches the forward output on a hash of the encoded record (its branch).
  A key in front of the encoder would also save the encode (~60 us of each repeated evaluation), but an exact position key is not
  cheap: the only exact digests are `state_hash` (prints the core) and the movement-only `ReachFacts`. Left open.
* The rule bot is still ~23 % (64/16) of the samples: `PlanCtx::new` (1.9 ms per call: goals, `prep::prepared`, the routes
  through `rift::prune`/`activation_value_with`), the typed view's model conversions (`SeenView::model_system`, `IdStr::from_id`,
  `Record::int`). Faster means changing its algorithms (a greedy loop of O(k^2) fleet evaluations in `rift::prune`), with the
  rule-bot output to be proven identical; not attempted here.
* Engine: core clones inside the drivers (rollback snapshots, 2.7 %), `AbilityTable::registry` rebuilt per `env_for` (1.7 %): deep
  engine changes, not attempted.
* Fork/drop of positions (5 %): already Rc/Cow-shared; no cheap win seen.
* mimalloc: already the allocator of `mcts_tables`. Recording/answer log/JSON: < 0.5 %, nothing to gain.
* Build flags (`target-cpu`): lane C. The live binary is built for plain `x86-64` (same AVX use as this lane's builds); lane B
  measured -5 % CPU in the forward with `znver4`.
