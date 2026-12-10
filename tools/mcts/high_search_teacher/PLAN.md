# high-search-teacher experiment (branch mcts-high-search-teacher-experiment-1)

Question: at EQUAL game count and equal training budget, does data from a 4x stronger search (1024/256) teach a student better than standard 256/64 games?

Design (written 2026-12-10 13:50 Berlin)
* Tables: 600 rows sampled (fixed rng) from the live pool tables (type allnet/netpool: 4 pool nets per table, nets copied to nets/), IDENTICAL rows in both arms
  (same nets per seat, same places, same seeds 6,400,000-6,400,599); only `sims=` differs.
  Arm control `hst-sims-256-64-control`: sims 256/64 (the generator key). Arm `hst-sims-1024-256-high-search`: sims 1024/256 + TI4_MAX_NODES=8192 (as the earlier teacher-bench sims-1024 arm; its win share vs 256 was 56 % at ~4.2x time).
* Generation: bin-speed mcts_tables, v5 record format, nice 10, 3 workers (B) + 1 worker (A) = 4. Cost per game from time.log (CPU) and wall clock.
* Students: init scratch-20261204 (league leader scratch net), selfplay_train fine-tune with the warm-lane hyperparameters (lr 3e-4, imitation 5 %, 1-2 threads), same samples per arm
  (scaled to the data: the 28,788-game window gave 4M samples; 600 games are ~2 % of that, so samples are scaled to a fixed number of epochs), 2 training seeds if budget allows.
* Measure (fresh seeds 6,500,000+ with search, 6,600,000+ prior-only): student B vs student A, each vs untouched init, with-search >= 960 games (generator key, recorded, source= tag), prior-only 3,840 if affordable. 95 % intervals.
* Seeds: generation 6,400,000-6,400,599 (extend 6,400,600+ only with both arms), with-search benches 6,500,000+, prior-only 6,600,000+.
* Constraints: <= 4 worker processes nice 10, training threads <= 2, experiment dir < 3 GB, stop when / free < 11 GB.
* Power caveat: 600 games is ~2 % of the 28k-game windows of the recency lane, so absolute student gains are expected to be small; the comparison B vs A is paired by data (same seeds, tables).
