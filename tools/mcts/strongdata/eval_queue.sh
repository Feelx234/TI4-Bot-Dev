#!/bin/sh
# docs/MCTS_STRONGDATA.md: evaluate each arm as soon as its weights exist (one bench at a time, 4 workers): held eval (1 thread), the
# prior-only bench (480) and the S2 screen (960). Order = ARMS; an arm whose weights are missing is waited for.
cd "$(dirname "$0")"
O=/root/deploytmp/strongdata-target
for arm in ${ARMS:-A D B C F G}; do
  until [ -f $O/nets/$arm/train.json ]; do sleep 120; done
  W=$O/nets/$arm/weights.t4w
  echo "$(date -u +%H:%M) eval $arm"
  nice -n 10 /root/mcts-venv/bin/python held_eval.py $O/held.json $arm=$W --threads 1 >> $O/held.out 2>&1
  python3 bench.py $arm $W prior
  python3 bench.py $arm $W s2
  echo "$(date -u +%H:%M) eval $arm done"
done
