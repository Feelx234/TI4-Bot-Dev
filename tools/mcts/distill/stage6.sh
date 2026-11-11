#!/bin/bash
# stage6.sh (user request 2026-11-10): repeat the distillation on the scaling queue's data. Waits for queue2.py to exit.
#  6.0 replay the start-net scaling rows (256/64 and up) whose games were played before recording existed (same seeds -> same games), now that cores are idle
#  6.1 snapshot: train6 (gen-a minus held, all scaling shards, 1024/256 rows x2, 4096/1024 rows x4) and held6; s6-data.json counts games/records per row
#  6.2 two arms, same recipe as the first distilled net: s6a = fine-tune from net-d1 (iteration), s6b = from the start net (data effect)
#  6.3 rescore, 6.4 paired benches (64/16, 256/64, 960 seeds, 8 workers), analysis (analyze_s6.py)
# Each step skips when its output exists. Log: /root/deploytmp/distill/pipeline.log
D=/root/deploytmp/distill
R=/root/deploytmp/mcts-data/distill
W=/root/TI4-Bot-Dev/.claude/worktrees/agent-ab0adf5d94e573057
PY=/root/mcts-venv/bin/python
START=/root/deploytmp/mcts-selfplay/loop3-mean/gen2/net/weights.t4w
SMALL=$R/net-d1/weights.t4w
log() { echo "[$(TZ=Europe/Berlin date +%H:%M:%S)] stage6: $*" >> $D/pipeline.log; }
log "waiting for the scaling queue"
while pgrep -f "python3 queue2.py" > /dev/null; do sleep 60; done
log "queue exited"
python3 - >> $D/pipeline.log 2>&1 <<'E'
import json
q = json.load(open("/root/deploytmp/mcts-scaling/q_phase2.json"))
import os
for r in q:
    f = f"/root/deploytmp/mcts-scaling/results/{r['row']}.jsonl"
    n = sum(1 for _ in open(f)) if os.path.exists(f) else 0
    if n < r["n"]:
        print("stage6: row", r["row"], "incomplete:", n, "of", r["n"])
E
# 6.0 replay
if [ ! -f $D/replay.done ]; then
  python3 $D/replay.py >> $D/pipeline.log 2>&1
  for f in $D/replay/*.jsonl; do
    case $f in *.results.jsonl) continue;; esac
    row=$(basename $f .jsonl)
    [ -f $D/replay/$row.finished ] && continue
    log "replay $row"
    $D/bin/mcts_tables --tables $f --out $D/replay/$row.results.jsonl --workers 8 --bot-version 7 --record $R/scaling/$row-replay 2> $D/replay/$row.log
    touch $D/replay/$row.finished
  done
  python3 $D/replay_check.py > $D/replay-check.txt 2>&1
  touch $D/replay.done
  log "replay done"
fi
# 6.1 snapshot
if [ ! -f $D/s6-data.json ]; then
  $PY $D/build_train6.py >> $D/pipeline.log 2>&1
  log "snapshot built"
fi
# 6.2 two arms in parallel (4 threads each)
if [ ! -f $R/net-s6a/weights.t4w ]; then
  ( cd $W/tools/mcts; export PYTHONUNBUFFERED=1 OMP_NUM_THREADS=4
    $PY -m ti4mcts.selfplay_train --init $SMALL --selfplay $R/train6 --imitation /root/deploytmp/mcts-data/v7 --out $R/net-s6a \
      --samples 100000000 --ratio 6 --lr 3e-4 --threads 4 --imit-search-frac 0.10 --imit-keep-frac 0.05 --im-held-records 0 --im-held-shards 2 \
      --seed 0 > $D/train-s6a.log 2>&1 ) &
fi
if [ ! -f $R/net-s6b/weights.t4w ]; then
  ( cd $W/tools/mcts; export PYTHONUNBUFFERED=1 OMP_NUM_THREADS=4
    $PY -m ti4mcts.selfplay_train --init $START --selfplay $R/train6 --imitation /root/deploytmp/mcts-data/v7 --out $R/net-s6b \
      --samples 100000000 --ratio 6 --lr 3e-4 --threads 4 --imit-search-frac 0.10 --imit-keep-frac 0.05 --im-held-records 0 --im-held-shards 2 \
      --seed 0 > $D/train-s6b.log 2>&1 ) &
fi
wait
log "fine-tunes done"
# 6.3 rescore on held6 (start, first distilled, both arms)
if [ ! -f $D/rescore-s6.json ]; then
  ( cd $W; $PY tools/mcts/rescore_nets.py --nets start=$START distill1=$SMALL s6a=$R/net-s6a/weights.t4w s6b=$R/net-s6b/weights.t4w \
      --selfplay $R/held6/* --imitation /root/deploytmp/mcts-data/v7 --out $D/rescore-s6.json > $D/rescore-s6.log 2>&1 )
  log "rescore done"
fi
# 6.4 benches
runrow() {  # row net sims
  [ -f $D/results/$1.done ] && return
  python3 $D/mk_tables.py "$1" "$2" "$3"
  $D/bin/mcts_tables --tables $D/tables-$1.jsonl --out $D/results/$1.jsonl --workers 8 --bot-version 7 2> $D/bench-$1.log
  touch $D/results/$1.done
  log "bench $1 done"
}
for X in s6a s6b; do
  runrow $X-d64 $R/net-$X/weights.t4w 64/16
  runrow $X-d256 $R/net-$X/weights.t4w 256/64
done
python3 $D/analyze_s6.py > $D/s6-summary.txt 2>&1
log "stage6: analysis done"
