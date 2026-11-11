#!/bin/bash
# stage6r.sh: rerun of stage 6 with the replayed games in the snapshot (s6c = from net-d1, s6d = from the start net). Same recipe, 4 threads each, 8-worker benches.
D=/root/deploytmp/distill
R=/root/deploytmp/mcts-data/distill
W=/root/TI4-Bot-Dev/.claude/worktrees/agent-ab0adf5d94e573057
PY=/root/mcts-venv/bin/python
START=/root/deploytmp/mcts-selfplay/loop3-mean/gen2/net/weights.t4w
SMALL=$R/net-d1/weights.t4w
log() { echo "[$(TZ=Europe/Berlin date +%H:%M:%S)] stage6r: $*" >> $D/pipeline.log; }
[ -f $D/s6r-data.json ] || $PY $D/build_train6r.py >> $D/pipeline.log 2>&1
log "snapshot built"
for pair in s6c:$SMALL s6d:$START; do
  X=${pair%%:*}; INIT=${pair#*:}
  if [ ! -f $R/net-$X/weights.t4w ]; then
    ( cd $W/tools/mcts; export PYTHONUNBUFFERED=1 OMP_NUM_THREADS=4
      $PY -m ti4mcts.selfplay_train --init $INIT --selfplay $R/train6r --imitation /root/deploytmp/mcts-data/v7 --out $R/net-$X \
        --samples 100000000 --ratio 6 --lr 3e-4 --threads 4 --imit-search-frac 0.10 --imit-keep-frac 0.05 --im-held-records 0 --im-held-shards 2 \
        --seed 0 > $D/train-$X.log 2>&1 ) &
  fi
done
wait
log "fine-tunes done"
if [ ! -f $D/rescore-s6r.json ]; then
  ( cd $W; $PY tools/mcts/rescore_nets.py --nets start=$START distill1=$SMALL s6a=$R/net-s6a/weights.t4w s6b=$R/net-s6b/weights.t4w s6c=$R/net-s6c/weights.t4w s6d=$R/net-s6d/weights.t4w \
      --selfplay $R/held6r/* --imitation /root/deploytmp/mcts-data/v7 --out $D/rescore-s6r.json > $D/rescore-s6r.log 2>&1 )
  log "rescore done"
fi
for X in s6c s6d; do
  for b in 64/16:d64 256/64:d256; do
    sims=${b%%:*}; t=${b##*:}
    [ -f $D/results/$X-$t.done ] && continue
    python3 $D/mk_tables.py $X-$t $R/net-$X/weights.t4w $sims
    $D/bin/mcts_tables --tables $D/tables-$X-$t.jsonl --out $D/results/$X-$t.jsonl --workers 8 --bot-version 7 2> $D/bench-$X-$t.log
    touch $D/results/$X-$t.done
    log "bench $X-$t done"
  done
done
sed 's/"s6a", "s6b"/"s6c", "s6d"/; s/s6a-/s6c-/g; s/s6b-/s6d-/g; s/s6-bench/s6r-bench/' $D/analyze_s6.py > $D/analyze_s6r.py
python3 $D/analyze_s6r.py > $D/s6r-summary.txt 2>&1
log "stage6r: analysis done"
