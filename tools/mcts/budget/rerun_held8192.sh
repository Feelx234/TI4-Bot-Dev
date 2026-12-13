#!/bin/bash
# rerun_held8192.sh: held-out numbers against the UNCAPPED reference (2 searches at 8192/2048 sims, TI4_MAX_NODES=20000) instead of the capped 4096/1024 one
# (the 2048-node cap makes the capped reference worse than a 1024 search on secondary: docs/MCTS_BUDGET_TARGETS.md). Writes eval/rows8192-s{0,1,2}.npz and rows8192-ctrl.npz.
T=$(dirname "$(readlink -f "$0")"); B=/root/deploytmp/budget-targets; P=/root/mcts-venv/bin/python; PY=/root/deploytmp/reanalyse/py; W=/root/deploytmp/reach/nets/reach-w5f/weights.t4w
[ -d $B/data/held-deep8192 ] || $P $T/merge_ref.py $B/data/held-deep8192 $B/ra/b8192-s1 $B/ra/b8192-s2
ARMS="1x-N 2x-N 4x-N 1x-2N 1x-4N"
run() { local tag=$1; shift; local specs=("$W:W5f"); for n in "$@"; do specs+=("$B/nets/$n/weights.t4w:$n"); done
  TI4_PY=$PY TI4_FEATURE_VERSION=5 THREADS=${THREADS:-4} nice -n 5 $P $T/held_rows.py $B/eval/rows8192-$tag.npz $B/data/held-deep8192 $B/gen/H/shards "${specs[@]}" > $B/eval/rows8192-$tag.out 2>&1; }
run s0 $ARMS
run s1 $(for a in $ARMS; do echo -n "$a-s1 "; done)
run s2 $(for a in $ARMS; do echo -n "$a-s2 "; done)
[ -f $B/nets/1x-N-c/weights.t4w ] && run ctrl 1x-N-b 1x-N-c
