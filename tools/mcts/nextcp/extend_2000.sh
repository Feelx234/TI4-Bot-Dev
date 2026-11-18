#!/bin/sh
# docs/MCTS_NEXT_CHECKPOINT.md: the S2 bench on the 1m seeds extended from 960 to 2,000 (tables 960-1999 added; the first 960 are skipped as
# finished) for W5f and the arms named in NAMES, in parallel, 3 workers each. pid in extend_2000.pid. One run per name only (two binaries on
# one output file play the unfinished ids twice; the games are deterministic, but lines can interleave).
cd "$(dirname "$0")"
O=/root/deploytmp/nextcp-target; echo $$ > $O/extend_2000.pid
for n in ${NAMES:-W5f strong-weighted-with-v3-pool strong-weighted-v5-only}; do
  if [ $n = W5f ]; then W=/root/deploytmp/reach/nets/reach-w5f/weights.t4w; else W=$O/nets/$n/weights.t4w; fi
  python3 bench.py $n $W s2 1m 2000 &
done
wait
echo done > $O/extend_2000.done
