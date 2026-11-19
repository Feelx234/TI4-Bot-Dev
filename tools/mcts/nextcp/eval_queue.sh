#!/bin/sh
# docs/MCTS_NEXT_CHECKPOINT.md: the evaluation queue (one bench at a time, 3 workers). W5f's references first (prior-only 480 and S2 960 on
# the 1m seeds; its 2m S2 reference is the firming lane's stored normal-search-budget-64-16), then each arm as soon as its weights exist:
# held eval (1 thread), prior-only 480 (1m), S2 960 (1m), S2 960 (2m). An arm whose training failed (nets/<arm>.rc != 0) or that is not
# done within 14 h is skipped. pid in eval_queue.pid.
cd "$(dirname "$0")"
O=/root/deploytmp/nextcp-target; echo $$ > $O/eval_queue${QTAG}.pid
PY=/root/mcts-venv/bin/python; W5F=/root/deploytmp/reach/nets/reach-w5f/weights.t4w
log() { echo "$(date -u +%H:%M) $*" >> $O/eval_queue${QTAG}.out; }
if [ -z "$SKIP_W5F" ]; then
  log "W5f prior"; python3 bench.py W5f $W5F prior 1m 480
  log "W5f s2 1m"; python3 bench.py W5f $W5F s2 1m 960
fi
for arm in ${ARMS:-strong-weighted-with-v3-pool strong-weighted-v5-only continued-training-control}; do
  t=0
  until [ -f $O/nets/$arm/train.json ] || [ $t -ge 840 ]; do
    if [ -f $O/nets/$arm.rc ] && [ "$(cat $O/nets/$arm.rc)" != 0 ]; then break; fi
    sleep 60; t=$((t + 1))
  done
  [ -f $O/nets/$arm/train.json ] || { log "skip $arm (no weights)"; continue; }
  W=$O/nets/$arm/weights.t4w
  log "held $arm"; nice -n 10 $PY ../strongdata/held_eval.py $O/held.json $arm=$W --threads 1 >> $O/held.out 2>&1
  log "prior $arm"; python3 bench.py $arm $W prior 1m 480
  log "s2 1m $arm"; python3 bench.py $arm $W s2 1m 960
  log "s2 2m $arm"; python3 bench.py $arm $W s2 2m 960
done
log "queue done"
