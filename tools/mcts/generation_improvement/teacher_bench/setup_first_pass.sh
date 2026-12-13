#!/bin/bash
# setup_first_pass.sh: the tables of the first pass (arms 1-8), seed blocks of docs/MCTS_GENERATION_TEACHER_BENCH.md. Run ONCE (the league
# leader is resolved at this moment and frozen into the rows). Smoke seeds 8,089,990-8,089,993 are burned (harness smoke test).
set -eu
# The leader at the first set-up (netpool-status 2026-11-28 20:07): scratch-20261125, fixed by name so a rerun uses the same net.
L=scratch-20261125
# 2026-11-28 21:30: h2h tables remade with the balanced place layout (mk_tables.py); the first null (8,000,000-8,000,239) and 9 games of arm 2
# (8,001,000-8,001,008) used the confounded i % 2 layout and are kept in teacher-bench/confounded-layout/; their seeds are burned.
T=$(dirname $(readlink -f $0)); M="python3 $T/mk_tables.py"
$M --arm null-leader-vs-leader            --candidate gen:$L      --baseline gen:$L   --seeds 8000240 240 --mode h2h
$M --arm search-256-vs-prior-only-leader  --candidate gen:$L      --baseline prior:$L --seeds 8011000 960 --mode h2h
$M --arm search-256-vs-prior-only-leader  --candidate gen:$L      --baseline prior:$L --seeds 8002000 480 --mode rulebots
$M --arm search-256-vs-prior-only-leader  --candidate gen:$L      --baseline prior:$L --seeds 8010000 24  --mode timing
$M --arm w5f-teacher-vs-leader-teacher    --candidate gen:w5f         --baseline gen:$L   --seeds 8003000 960 --mode h2h
$M --arm search-256-vs-prior-only-w5f     --candidate gen:w5f         --baseline prior:w5f    --seeds 8004000 960 --mode h2h
$M --arm search-256-vs-prior-only-w5f     --candidate gen:w5f         --baseline prior:w5f    --seeds 8005000 480 --mode rulebots
$M --arm adaptive-schedule-vs-plain-256   --candidate adaptive:$L --baseline gen:$L   --seeds 8006000 960 --mode h2h
$M --arm adaptive-schedule-vs-plain-256   --candidate adaptive:$L --baseline gen:$L   --seeds 8010100 24  --mode timing
$M --arm draft-deep-1024-only             --candidate gen:$L+kb=draft@1024/256 --baseline gen:$L --seeds 8007000 960 --mode h2h
$M --arm draft-deep-1024-only             --candidate gen:$L+kb=draft@1024/256 --baseline gen:$L --seeds 8010200 24  --mode timing
$M --arm sims-64-vs-256                   --candidate gen@64/16:$L --baseline gen:$L  --seeds 8008000 960 --mode h2h
$M --arm sims-64-vs-256                   --candidate gen@64/16:$L --baseline gen:$L  --seeds 8010300 24  --mode timing
$M --arm sims-1024-vs-256                 --candidate gen@1024/256:$L --baseline gen:$L --seeds 8009000 960 --mode h2h --env TI4_MAX_NODES=8192
$M --arm sims-1024-vs-256                 --candidate gen@1024/256:$L --baseline gen:$L --seeds 8010400 24  --mode timing --env TI4_MAX_NODES=8192
