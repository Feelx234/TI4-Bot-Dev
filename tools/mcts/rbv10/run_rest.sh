#!/usr/bin/env bash
# Second half of the bench sequence (docs/MCTS_RB_V10.md): after i4, item 1 and the item-3 variant i3b (480 seeds each), then the
# reference's second half (seeds 480-959); v10 at 960 seeds is started separately once its composition is fixed.
set -u
cd "$(dirname "$0")/../../.."
W=${W:-6}
run() { [ -f "/root/deploytmp/rbv10/$1-$2${3:+-$3}.done" ] || python3 tools/mcts/rbv10/bench.py "$1" "$W" "$2" ${3:-}; }
until [ -f /root/deploytmp/rbv10/i4-480.done ]; do sleep 10; done
run i1 480
run i3b 480
run ref 480 480
