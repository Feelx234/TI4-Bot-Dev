# high-search-teacher RESULTS (branch mcts-high-search-teacher-experiment-1)

Status 2026-12-10 13:55 Berlin: generation running (detached), pipeline.sh waiting. Benches append to bench/RESULTS.md (stat.py --append-results).

| item | value |
|---|---|
| tables | 300 per arm, identical rows (nets/seats/seeds 6,400,000-6,400,299), only sims differ |
| control | sims 256/64 (1 worker) |
| high search | sims 1024/256 + TI4_MAX_NODES=8192 (3 workers) |
| early cost (13 min, loaded box, nice 10) | control ~41 games/h/worker-equivalent ~ 90 s wall per game per worker; high search ~ 8 games/h per worker (~ 10 min wall); CPU/game of earlier bench: 54 s vs 235 s (4.3x) |
