#!/usr/bin/env bash
# The v10 bench sequence (docs/MCTS_RB_V10.md), cheap first: reference v9, items 2, 5, 3+4, 3, 4, 1 (480 seeds each), then v10 and the
# reference's second half (960 seeds). Each arm is skipped when its .done marker exists. 6 workers at nice 10 (bench.py).
set -u
cd "$(dirname "$0")/../../.."
W=${W:-6}
run() { [ -f "/root/deploytmp/rbv10/$1-$2${3:+-$3}.done" ] || python3 tools/mcts/rbv10/bench.py "$1" "$W" "$2" ${3:-}; }
run ref 480
run i2 480
run i5 480
run i34 480
run i3 480
run i4 480
run i1 480
run v10 960
run ref 480 480
