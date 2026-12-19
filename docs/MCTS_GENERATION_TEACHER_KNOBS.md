# Teacher search knobs for data generation (branch mcts-generation-improvement-teacher-search-knobs-1)

Lane goal: a stronger TEACHER (net + search that picks the move and writes the policy / value targets of the generated games). This branch
(1) writes down every setting of the search teacher, (2) adds four default-off seat keys (`kavg`, `ens`, `nodes`, `cvisit`/`cscale`), (3) builds
the generator-style binaries, (4) smokes and prices them. Run 2026-11-28 20:50 - 22:20 Berlin, 4 threads, nice 10. Scratch:
`/root/deploytmp/generation-improvement/` (bin/, smoke/<arm>/, determinism/, pgo/). Tools: `tools/mcts/teacher/` (`make_smoke_tables.py`,
`run_arm.sh`, `summarize.py`, `build_pgo.sh`).

## A. Inventory: what the teacher does and every knob

### A.1 How one decision is answered (`MctsAgent::decide_inner`, `crates/ti4-mcts/src/agent.rs`)

* Not a tree question (`default_tree`, `ti4-engine-search/src/advance.rs:17`: a tree kind, not an action card's, 2+ legal answers), or a kind in
  `rule=`: the **rule bot** with its view answers (production, payments, small asks). Production / leadership spending go through the `ProdAgent`
  wrapper (`lead=product`, `crate::prodplan`), outside the search.
* One candidate after the canonical move order + waste filter (`crate::waste::candidates`): played, no search.
* Else `MctsAgent::search` (agent.rs ~line 212): root stream `SearchRng::at(seed, [decisions, actor, "root"])`; first draw = playout cap
  (`full` with probability `full`, agent.rs:220); budget `Config::budget_at` (search.rs:183: `kb=` rule, else new-kind default
  `new_kind_sims`, else `sims` FULL/FAST, **halved for Move and Closing**: `half_kinds`, default on, no seat key); root = determinised copy
  (`Hidden` -> `ti4_engine_search::determinize`: unseen secret / objective / agenda / relic / exploration decks redrawn from the same stream);
  the tree of the last search is **reused** if the game followed a line of it (`reuse=1` default, subtree <= 1536 nodes); then
  `Searcher::run` (search.rs ~1397).

### A.2 Inside a search (`crates/ti4-mcts/src/search.rs`, `gumbel.rs`)

* **Root**: Gumbel-top-k: `g_a = Gumbel * gumbel` (search.rs:1404) added to the logits, the top `m` taken, **sequential halving**
  (`halving_plan`, gumbel.rs) over them, survivors ranked by `g + logit + sigma(completedQ)` (`root_scores`, search.rs:1381).
* **Below the root**: Gumbel MuZero's deterministic rule `argmax improved(a) - n(a) / (1 + sum n)` (`NonRoot::Gumbel`, `select_decision`
  search.rs:1098; PUCT exists but no seat key). Chance nodes: hit classes (classes < 1 % merged, `chance_min_p`), `argmax p - n/(1+N)`, a fresh
  node draws its class by probability from its key (`select_class` search.rs:1152).
* **Who plays the opponent nodes in the tree**: every seat's questions of the 13 base tree kinds are decision nodes of the tree; the
  opponent's move there is selected by the same rule from **the searching seat's own net** (its prior and value; max^n backup: each node's
  actor maximises its own component of the 4-seat value). The new kinds (index >= 13: diplomacy, targets, retreat, token split, ...) are tree
  nodes only at the searching seat's own questions (`kind::scope(kinds, Some(actor))`, ti4-mcts-features `kind.rs:116/285`); at opponents they and
  every non-tree question are answered by the **rule bot delegate** with its view, seeded by the node key (search.rs:719). So opponents are
  modelled by our own net at the major questions and by the rule bot elsewhere, never by the opponent's actual net.
* **Leaf evaluation**: the net's value at a new decision node (win probabilities of the 4 seats, `NetEvaluator::evaluate_buf`); a terminal is the
  exact outcome; **no rollouts** in the default mode (rollouts / greedy lines only with `mode=round,leaf=policy`, `fakeopp=1`, `eval=rollout:H`).
  The net's output cache (exact, `TI4_NET_CACHE`, 16,384 entries) makes repeated records free. `waste=both` subtracts `wpen` per wasted own
  action along the path from the own seat's backed-up value (`crate::waste`), and prunes dead options at the own seat (root and tree).
* **Tree cap** `max_nodes` (default 2048, env `TI4_MAX_NODES`, now seat key `nodes=`): an expansion at a full tree stops the search
  (`Sim::Full`, counted as `full`). Chance nodes count as nodes, so ~1,000+ simulations already hit 2048.
* **Played move** (search.rs:1493): argmax over the halving survivors of `g + logit + sigma(completedQ)` - with `gumbel=1` a Gumbel-max
  SAMPLE of (roughly) the improved policy over the survivors; `gumbel=0` the argmax. (`fb=` can override the top-2 choice, off in generation.)
* **Recorded policy target** (search.rs:1522): the completed-Q **improved policy** `softmax(logit + sigma(completedQ))` over ALL root candidates
  (unvisited ones get `v_mix`), without the Gumbel noise; NOT the visit counts. `sigma(q) = (c_visit + max_n) * c_scale * q`, completed Q
  rescaled to [0,1] per node (`rescale_q`, gumbel.rs:40). Recorded only for FULL searches (`Recorder::note`, selfplay.rs:83).
* **Value target**: TD(lambda = 0.95, `--lambda`) over the seat's sequence of root values (every search, fast ones too, normalised) towards the game
  outcome z (`Recorder::finish`, selfplay.rs:175-180); z itself is stored too. The root value is the root node's mean backed-up value
  (all visits, a reused tree's old visits included).

### A.3 Knob table (seat key = `mcts:KEY=VALUE,..`, parsed in `seats.rs` `SeatSpec::parse` ~line 333; Config defaults search.rs:136-176)

| setting | seat key / env / CLI | default (seat parse) | generator | where |
|---|---|---|---|---|
| full / fast sims | `sims=F/f` | 32/8 | 256/64 | Config::budget, search.rs |
| full probability (playout cap) | `full=` | 0.25 | 0.25 | agent.rs:220 |
| Move/Closing half budget | none (`half_kinds`) | on | on | search.rs:144 |
| per-kind budgets | `kb=KINDS@F/f[@rA-B][@end|@noend]`, repeatable | none (new kinds: `new_kind_sims`) | even seeds: menu+activate+jolnar_hero@256/64, 11 minor kinds@16/4; odd: none | search.rs KindRule |
| Gumbel candidates m | `m=` | 8 | 8 | search.rs:145 |
| Gumbel scale | `gumbel=` | **0** (Config default 1, the seat parse sets 0) | 1 | seats.rs:345 |
| c_visit / c_scale | `cvisit=`, `cscale=` (NEW) | 50 / 1.0 | 50 / 1.0 | gumbel.rs:32 |
| completed-Q rescale | `qnorm=minmax|none|floorEPS` (NEW) | minmax | minmax | gumbel.rs:40 |
| target-only c_scale | `tcscale=` (NEW) | = cscale | = cscale | search.rs run |
| non-root rule | none (`non_root`) | Gumbel | Gumbel | search.rs:150 |
| chance class merge | none | 1 % | 1 % | search.rs:151 |
| tree cap | `nodes=` (NEW), env `TI4_MAX_NODES` | 2048 | 2048 | search.rs:153 |
| tree reuse | `reuse=0/1`; max reused 1536 nodes (no key) | on | on | agent.rs reusable |
| sharp-prior shortcut | `ptop=`, `ptopn=` | off | off | agent.rs |
| rule-bot kinds | `rule=KINDS` | none | none | search.rs rule_kinds |
| waste prune / penalty | `waste=prune|pen|both|off`, `wpen=`, `wmove=`, `wdip=`, `tokv=` | off | both, 0.02, wmove=1 | waste.rs |
| leadership / production chooser | `lead=pay|product|plain|off`, `prod=budget|off` + `po`, `phor`, ... | off | product | choose.rs, prodplan.rs |
| home gate / reach features | `hgate=1`, `reach=1` | off | on | encoder flags |
| kinds searched | `kinds=N` (<= net's) | net's | net's | seats.rs |
| own-seat split rule | `split=on|off` | on | on | diversity.rs |
| fallback compare | `fb=`, `fbz`, `fbtol`, `fbstart`, `fbopp` | off | off | search.rs fallback_pick |
| round-deep / fake-opponent search | `mode=round` (+ keys), `leaf=greedy`, `fakeopp=1` (+ keys) | off | off | round.rs, fakeopp.rs |
| perfect information | `peek=1` | off | off | agent.rs |
| noise streams (study) | env `TI4_NOISE_SPLIT`, `TI4_SALT_DET/GUMBEL/CHANCE`, `TI4_ORACLE` | off | off | agent.rs noise_knobs |
| K-averaged search | `kavg=K`, `kmul=M`, `kavgk=KINDS`, `kpick=` (NEW) | off | off | agent.rs search_averaged, kavg.rs |
| net ensemble | `ens=P1+P2+..` (NEW) | off | off | eval.rs Ensemble |
| record / value target | CLI `--record DIR`, `--lambda 0.95`, env `MCTS_RECORD_FEATURES`, `MCTS_RECORD_KINDS` | | 5 / 22 | mcts_tables.rs |
| wall limits | CLI `--game-timeout`, `--max-decisions` | | 1200 / 15000 | driver watchdog |
| reanalyse averaging | `mcts_reanalyse --repeats N --salt S` | 1 | | mcts_reanalyse.rs |

### A.4 Where the time goes (profile)

Baseline seat key, 4 games (seeds 8,090,000-003), `TI4_MCTS_SPEED=1` (diag counters only; search timers `Stats::eval_ns` / `engine_ns`): of the
search time, **42 % is net evaluation** (encoding + forward pass + output cache; ~1 evaluation per simulation: evals/search = sims/search) and
**55 % engine stepping** (fork, answer, play-on to the next tree question incl. the rule-bot delegate, determinisation), ~3 % tree bookkeeping.
About 0.8 ms per simulation (menu full: 211 ms / 255 sims; move full 139 ms / 128 sims: moves are engine-heavy, 34 % eval; draft / construct
50-62 % eval). Outside the searches (delegated questions, production chooser) the game takes the rest: ~49 CPU-s per 4-seat game at 256/64.
Root Q gap between the played candidate and the best other visited one (win probability): menu 0.009-0.013, closing **0.004-0.006**,
move 0.015, activate 0.012-0.015, draft 0.016-0.021, secondary 0.015, score 0.05 (means; per kind fast/full) - i.e. 0.5-2 pp, which
minmax + `cscale=1` turns into a 50+ logit gap.

## B. New knobs (all default off; absent = bit-identical behaviour and RNG streams)

* **`kavg=K`** (K >= 2; 0/1 = off). For a searched decision of an averaged kind: K independent **fresh-tree** searches; search j uses
  `seed_j = kavg::sub_seed(cfg.seed, j)` and derives its root stream (determinisation, then Gumbel), its chance / node-key stream and (with
  `TI4_NOISE_SPLIT`) its salted streams from `seed_j` exactly as the single search does from `cfg.seed`. The `full` draw and the budget B
  are the single search's (drawn from `cfg.seed`), so the playout cap and `kb=` / half-kind budgets compose unchanged; each search gets
  `max(ceil(B * kmul / K), min(8, B * kmul))` simulations (rounded up, floor 8, never above B * kmul). Combined (`kavg::average`): **policy target
  = mean of the K improved policies** over the root candidates (identical candidate list in every search: the agent's; a fused root whose pairs
  differ between determinisations falls back to search 0, counted `kavg_mismatch`), prior = mean, visits = sum, Q = visit-weighted mean,
  **root value = mean** (enters the TD(lambda) value target), sims / budget / Stats summed (`Stats::searches` counts the K searches).
  **Played move** (`kpick=sample`, default): `argmax_a ln(mean_pi(a)) + gumbel * G_a` over the candidates visited by some search (a Gumbel-max
  sample of the averaged policy, like the single search which samples over its visited survivors; `G` from its own stream
  `[decisions, actor, "kavg"]`); `kpick=argmax`: the argmax of the averaged policy. No tree is kept after an averaged decision (independence),
  the next decision starts fresh. Round mode and fake-opponent roots ignore `kavg` (single search). Results lines: `counts[i].kavg =
  [averaged decisions, mismatches, searches, simulations]` (only for seats with `kavg`).
* **`kmul=M`** (float > 0, default 1): per-search budget multiplier. `kavg=4,kmul=4` = four full-budget searches (reference-quality teacher, 4x cost).
* **`kavgk=KINDS`**: averaged kinds only (`menu+activate+closing+move`; `-draft` = all but draft; names of `TreeKind::name`); others get the single search
  (and tree reuse) unchanged.
* **`ens=P1+P2+..`**: `crate::eval::Ensemble` of `net=` and the listed nets at every node evaluation (root, tree nodes, fused nodes): **prior =
  probability average** (`ln(mean_i softmax_i(logits))`), value = mean of the members' win probabilities. All members must have identical input
  `Dims` (feature version, kinds, widths, slots) - checked at seat parse, error otherwise (`ens=` without `net=` is an error too). Members keep their
  own output caches. The recorder encodes with the seat's net layout (unchanged).
* **`nodes=N`**: the tree cap per seat (overrides `TI4_MAX_NODES` and 2048).
* **`cvisit=`, `cscale=`**: sigma's constants (root ranking, played move, policy target, selection below the root).
* **`qnorm=minmax|none|floorEPS`**: the completed-Q normalisation, everywhere it is used today (root halving scores, played move, target,
  interior improved policy, fallback). `minmax` (default): per node `(q - min) / max(max - min, 1e-6)` to [0, 1]. `none`: raw Q (`rescale_q = false`).
  `floorEPS` (EPS > 0, e.g. `qnorm=floor0.05`): divide by `max(max - min, EPS)`, so a spread below EPS stays small instead of being blown up to the
  full [0, 1] (`gumbel::completed_q_floor`; floor 0 = the old function bit for bit). **Q units: the actor's win probability** (one component of
  the net's 4-seat win-probability vector, backed up as a mean over visits, minus `wpen` = 0.02 per wasted own action with `waste=pen|both`), so
  EPS is in win-probability units (0.05 = 5 pp).
* **`tcscale=F`**: the `c_scale` used ONLY for the recorded policy target; the halving, the played move and the selection keep `cscale`
  (play strength and target softness separated). (`tscale` was taken: the solo time head's scale.) With `kavg`, the pick uses the averaged
  play-policy and the target the averaged `tcscale` policy (`SearchResult::play_policy`).

Tests (`cargo test --profile lockstep -p ti4-mcts --lib`, 50 pass, 1 ignored as before): `kavg::tests` (mean policy / Q / value, argmax pick, sampled pick proportional
to the mean policy over visited candidates, candidate mismatch, sub-seeds), `eval::ensemble_tests` (probability average), `gumbel::tests` (qnorm floor,
floor 0 bit-identical), `tests::teacher_knobs` (seat keys and defaults, budget split, `kavg=1` == single search bit for bit, `kavg=2` deterministic and
budget-split, `kmul`, `kavgk`, `tcscale` keeps the search and the move and only softens the target, ensemble of copies == the net and layout refusal,
a 2-round table with all knobs: no error, records).

**Determinism check** (knobs absent; same table, same flags): the generator binary `/root/deploytmp/diversity/bin-speed/mcts_tables` vs this
branch's binaries gives IDENTICAL games: 6 games (seeds 8,090,100-105) with the plain x86-64-v3 release build and 8 games (seeds 8,090,000-007,
the baseline arm) with the final PGO build: every winner, VP vector, decision / delegated / searched count per seat, record count and the whole
answer log equal (`summarize.py compare`; `/root/deploytmp/generation-improvement/determinism/{old,new}`, `speed/` vs `smoke/baseline-256`).
So the base commit matches bin-speed's behaviour and the knobs are inert when absent.

### B.1 Example seat keys (append to the generator's key `mcts:net=W.t4w,sims=256/64,m=8,gumbel=1,full=0.25,lead=product,waste=both,wpen=0.02,wmove=1,hgate=1,reach=1`)

* equal-cost averaged teacher: `,kavg=2` (2 x 128/32) or `,kavg=4` (4 x 64/16)
* "two full searches": `sims=512/128,kavg=2` (= `sims=256/64,kavg=2,kmul=2`)
* reference teacher, 4 full-budget searches, draft kept single and deep: `,kavg=4,kmul=4,kavgk=-draft`
* averaged with the noise study's kinds only: `,kavg=2,kavgk=menu+activate+closing+move`
* deterministic pick of the averaged policy: `,kavg=2,kpick=argmax`
* 3-net ensemble: `,ens=/root/deploytmp/diversity/nets/warm-start-20261128-1200/weights.t4w+/root/deploytmp/diversity/nets/warm-start-20261128-0600/weights.t4w`
* deep uncapped: `sims=1024/256,nodes=8192`
* soft targets: `,cscale=0.1` (play and target), `,tcscale=0.1` (target only, play unchanged), `,qnorm=floor0.05`, `,qnorm=none`, `,cvisit=25`
* composes with the schedule: `,kb=menu+activate+jolnar_hero@256/64,kb=<minor kinds>@16/4,kavg=2,kavgk=menu+activate` (each averaged search gets the kb budget / K)

## C. Binaries

`/root/deploytmp/generation-improvement/bin/{mcts_tables,mcts_reanalyse}`: built by `tools/mcts/teacher/build_pgo.sh`, the generator's recipe
(`tools/mcts/diversity/build_pgov3_int.sh`: `--release`, `-C target-cpu=x86-64-v3`, PGO profile from the 6 training tables of
`/root/deploytmp/diversity/pgo/train.jsonl` at rule bot v10, `CARGO_INCREMENTAL=0`, -j4, nice 10) with `mcts_reanalyse` added.
`bin/mcts_tables.v1` is the first build (kavg/ens/nodes/cvisit/cscale, without qnorm/tcscale; it played the first six smoke arms);
`*.nopgo` the plain x86-64-v3 release build (about 20 % slower: 325 vs 269 CPU-s on 6 identical games).

**Speed vs bin-speed** (8 identical games, seeds 8,090,000-007, both at 2 workers side by side): bin-speed 363.9 CPU-s, ours (v1 PGO)
380.0 CPU-s = 0.0220 vs 0.0211 games/CPU-s, i.e. **about 4 % slower** (one paired run; within what a fresh PGO profile changes; same games
move for move). The final build (with qnorm / tcscale) on the same 8 games: identical games and answer logs again, 373.2 CPU-s at 4 workers (2.6 % above
bin-speed's 363.9 at 2 workers).

Target dir `/root/deploytmp/generation-improvement/target` (peak 2.9 GB) is deleted after the final install (see the end of the report).

## D. Smoke and cost

8 games per arm (seeds 8,090,000-007, the same seeds in every arm; all four seats the same seat key: the generator's plain recipe
`mcts:net=/root/deploytmp/diversity/nets/warm-start-20261128-1800/weights.t4w,sims=256/64,m=8,gumbel=1,full=0.25,lead=product,waste=both,wpen=0.02,wmove=1,hgate=1,reach=1`
+ the arm's keys), te cards, `TI4_REACH_CACHE=1`, `--bot-version 10 --no-support-trade --game-timeout 1200 --max-decisions 15000`, recording on
(`MCTS_RECORD_FEATURES=5 MCTS_RECORD_KINDS=22 --record shards --answer-log answers.jsonl`), 4 workers, nice 10. CPU = user + sys of the whole run
(`/usr/bin/time`) / games; per searched decision = CPU / searched decisions (includes the game's non-search work, so it overstates pure search
cost evenly across arms). Target entropy / one-hot share = over all recorded policy-target rows (segments of `pi` by `opt_off`).
Every arm: 0 errors, 8/8 finished, every shard file loads (np.load), every target row sums to 1.000. `kavg` arms: 0 candidate mismatches.

| arm (extra keys) | CPU-s / game | searched dec. / game | CPU-ms / searched dec. | x baseline per dec. | sims / searched dec. | records | target entropy (nats) | one-hot targets (max > 0.99) |
|---|---|---|---|---|---|---|---|---|
| baseline-256 (none) | 48 | 774 | 61 | 1.00 | ~97 | 1530 | 0.041 | 90.6 % |
| kavg2-equal-cost-256 (`kavg=2`: 2 x 128/32) | 44 | 791 | 56 | 0.92 | 97 | 1595 | 0.288 | 58.7 % |
| kavg4-equal-cost-256 (`kavg=4`: 4 x 64/16, floor 8) | 40 | 783 | 51 | 0.84 | 95 | 1526 | 0.413 | 47.4 % |
| kavg2-two-full-searches-512 (`sims=512/128,kavg=2`: 2 x 256/64) | 85 | 777 | 109 | 1.79 | 194 | 1567 | 0.269 | 60.4 % |
| ensemble3-256 (`ens=warm-1200+warm-0600`, 3 nets) | 79 | 789 | 100 | 1.64 | ~97 | 1638 | 0.037 | 91.1 % |
| nodes8192-1024 (`sims=1024/256,nodes=8192`) | 212 | 853 | 249 | 4.08 | ~390 | 1727 | 0.016 | 96.4 % |
| cscale0.1-256 (`cscale=0.1`) | 57 | 894 | 63 | 1.03 | ~97 | 1789 | 0.214 | 61.5 % |
| cscale0.3-256 (`cscale=0.3`) | 46 | 756 | 61 | 1.00 | ~97 | 1578 | 0.094 | 80.0 % |
| qnorm-floor0.05-256 (`qnorm=floor0.05`) | 54 | 854 | 63 | 1.03 | ~97 | 1690 | 0.151 | 74.2 % |
| target-only-cscale0.1-256 (`tcscale=0.1`) | 47 | 774 | 60 | 0.99 | ~97 | 1530 | 0.225 | 61.2 % |
| default-cap-1024 (`sims=1024/256`, cap 2048: the control of the nodes arm) | 190 | 846 | 224 | 3.67 | ~390 | 1747 | 0.022 | 95.4 % |

Reading:
* **K-averaging at equal sims is not more expensive, it is cheaper** (-8 % / -16 % per decision): smaller trees are cheaper per simulation
  and the K roots share the net's output cache. It loses tree reuse (no reuse after an averaged decision). It softens the targets a lot
  (one-hot 91 % -> 59 % / 47 %): the averaged targets are what the noise study recommends.
* **Ensemble of 3 nets costs 1.64x per search** (not 3x: evaluation is 42 % of the search, plus the per-member cache); targets stay as sharp
  as the single net's (the sharpness is the Q transform, not the prior).
* **`nodes=8192` at 1024/256** costs 4.1x (the same budget under the 2048 cap: 3.7x, so lifting the cap costs +11 %) and makes targets even sharper (96 % one-hot: more visits -> larger `max_n` in sigma).
* **c_scale is the target-sharpness lever**: `cscale=0.1` 61.5 % one-hot, `0.3` 80 %, `qnorm=floor0.05` 74 % at no cost. `tcscale=0.1` gives the
  same target softness as `cscale=0.1` (61.2 %) while playing the baseline games move for move (774 decisions, 1530 records, identical
  results), so play and target softness are separable. Whether softer targets train a stronger net is NOT measured here (8 games each;
  the win/VP columns of 8 self-play games say nothing).

## E. Teacher weaknesses seen while reading the search

Not bugs that break games, but things a teacher study should know (none changed here; the new keys make the first three testable):

1. **`c_scale = 1.0` is 10x mctx's default (`value_scale = 0.1`), on min-max-rescaled Q.** With `rescale_q` the visited candidates' completed Q span
   exactly [0, 1] at every node, so `sigma` adds up to `(50 + max_n) * 1.0` = 50-300 logits between the best and worst visited candidate,
   however small the real Q gap is (closing, move: gaps of 0.001 win share are typical). The improved policy is then nearly one-hot on
   the noisy argmax Q: a large part of the 65-69 % argmax disagreement between two searches is this transform turning noise into hard
   targets. `cscale=0.1` (mctx) or a non-rescaled Q would give soft targets that average noise instead of amplifying it. Worth a target-quality
   test (cheap: reanalyse the 960 held rows of docs/MCTS_DETERMINISATION_NOISE.md with `cscale=0.1,0.3` vs the 8192 reference).
2. **Tree reuse leaks the previous determinisation and sharpens targets.** A reused subtree keeps the visits and values of the last search's
   determinised world (only the root position is replaced; children re-derive lazily but keep their stats), and `max_n` in `sigma` counts
   them, so a reused decision's target is sharper and more correlated with the previous search than its budget implies, and its root value
   (-> TD value target) partly reflects the old hidden state. `kavg` decisions never reuse; `reuse=0` is the clean single-search control.
3. **Opponents in the tree are modelled by the searching seat's own net** (max^n with its prior/value) at the 13 base kinds and by the rule bot
   elsewhere. In 4-net pool tables the real opponents are other nets; a weak or idiosyncratic searching net also mispredicts opponents.
   `ens=` partly mitigates (averaged opponent prior); there is no per-seat opponent net.
4. **`gumbel` defaults to 0 at the seat parse** (Config's default is 1): any generator seat key that forgets `gumbel=1` silently plays the argmax
   (no exploration) while the halving still runs. The generator sets it.
5. **Played move vs target**: the move is a Gumbel sample over the halving SURVIVORS (1-2 candidates at the end), the target is the improved policy
   over ALL candidates incl. unvisited ones (they get `v_mix`; with rescale `v_mix` sits mid-range, so unvisited options keep non-trivial
   target mass that the search never examined). Consistent with Gumbel AlphaZero, but with point 1 the visited ones dominate anyway.
6. **Move and Closing get half the budget** (`half_kinds`, no seat key), while the noise study found closing is the noisiest kind (53 % agreement)
   - the budget is cut exactly where the target is worst. `kb=closing@...` can override per kind (the half still applies to kb rules).
7. **The 2048-node cap binds from ~1,000 simulations** (chance nodes are nodes). `nodes=` now lets a deep teacher lift it per seat
   (docs/MCTS_BUDGET_TARGETS.md measured the uncapped reference with the env).
8. Root value for the TD target is the root's mean over all visits including the halving's forced visits of poor candidates, i.e. a
   pessimistic mixture, not the value of the played move (standard, but with K-averaging the mean of K such values is what enters).
