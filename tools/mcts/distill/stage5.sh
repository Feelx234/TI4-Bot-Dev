#!/bin/bash
# stage5.sh: larger nets (about 2x and 4x the parameters of d48 = 118 k): big2 = d80 / 4 heads / ff 160 (241 k), big4 = d96 / 4 heads / ff 192 / 3 sys + 2 joint blocks (471 k).
# Mean pool. Recipe as the small net: imitation on the v7 data (train.py --stream, from scratch), then selfplay_train on the SAME snapshot of the distillation data
# as the small distilled net (train-all / held are not rebuilt). Then parity, rescore, speed, paired benches (same sims and equal wall time).
# Each step skips when its output exists. Log: /root/deploytmp/distill/pipeline.log
D=/root/deploytmp/distill
R=/root/deploytmp/mcts-data/distill
W=/root/TI4-Bot-Dev/.claude/worktrees/agent-ab0adf5d94e573057
PY=/root/mcts-venv/bin/python
START=/root/deploytmp/mcts-selfplay/loop3-mean/gen2/net/weights.t4w
SMALL=$R/net-d1/weights.t4w
log() { echo "[$(TZ=Europe/Berlin date +%H:%M:%S)] stage5: $*" >> $D/pipeline.log; }
declare -A ARGS=( [big2]="--d 80 --heads 4 --ff 160" [big4]="--d 96 --heads 4 --ff 192 --sys-blocks 3 --joint-blocks 2" )
log "start"
# 5a: imitation, both nets in parallel (3 threads each)
for X in big2 big4; do
  if [ ! -f $R/$X/imit/weights.t4w ]; then
    ( cd $W/tools/mcts; export PYTHONUNBUFFERED=1 OMP_NUM_THREADS=3
      $PY -m ti4mcts.train --stream --shards /root/deploytmp/mcts-data/v7 --out $R/$X/imit --epochs 4 --batch 256 --lr 1e-3 --threads 3 \
        --max-minutes 330 --pool-mode mean ${ARGS[$X]} > $D/train-$X-imit.log 2>&1 ) &
  fi
done
wait
log "imitation done"
# 5b: parity of the Rust forward pass against PyTorch (fixtures written by train.py)
if [ ! -f $D/parity-big.log ]; then
  ( cd $W; export CARGO_INCREMENTAL=0 RUSTFLAGS="-C target-cpu=x86-64-v3"
    TI4_MCTS_FIXTURES=$R/big2/imit/fixtures:$R/big4/imit/fixtures nice cargo test --release -p ti4-mcts-net --test parity -- --nocapture > $D/parity-big.log 2>&1 )
  log "parity done"
fi
# 5c: fine-tune on the distillation data (same flags as the small net), both in parallel
for X in big2 big4; do
  if [ ! -f $R/net-$X/weights.t4w ]; then
    ( cd $W/tools/mcts; export PYTHONUNBUFFERED=1 OMP_NUM_THREADS=3
      $PY -m ti4mcts.selfplay_train --init $R/$X/imit/weights.t4w --selfplay $R/train-all --imitation /root/deploytmp/mcts-data/v7 --out $R/net-$X \
        --samples 100000000 --ratio 6 --lr 3e-4 --threads 3 --imit-search-frac 0.10 --imit-keep-frac 0.05 --im-held-records 0 --im-held-shards 2 \
        --seed 0 > $D/train-$X.log 2>&1 ) &
  fi
done
wait
log "fine-tune done"
# 5d: rescore (held shards) and forward-pass speed
if [ ! -f $D/rescore-big.json ]; then
  ( cd $W; $PY tools/mcts/rescore_nets.py --nets start=$START distill1=$SMALL big2=$R/net-big2/weights.t4w big4=$R/net-big4/weights.t4w \
      --selfplay $R/held/* --imitation /root/deploytmp/mcts-data/v7 --out $D/rescore-big.json > $D/rescore-big.log 2>&1 )
fi
for n in start:$START distill1:$SMALL big2:$R/net-big2/weights.t4w big4:$R/net-big4/weights.t4w; do
  if [ ! -f $D/netbench-${n%%:*}.txt ]; then
    $D/bin/mcts_net_bench --weights ${n#*:} --inputs /root/deploytmp/mcts-data/run-v3/mean/fixtures/inputs --reps 50 > $D/netbench-${n%%:*}.txt 2>&1
    $D/bin/mcts_net_bench --weights ${n#*:} --inputs /root/deploytmp/mcts-data/run-v3/mean/fixtures/inputs --reps 50 --value >> $D/netbench-${n%%:*}.txt 2>&1
  fi
done
log "rescore + net bench done"
# 5e: paired benches
mktables() {  # row net sims
  python3 $D/mk_tables.py "$1" "$2" "$3"
}
runrow() {  # row net sims
  [ -f $D/results/$1.done ] && return
  mktables "$1" "$2" "$3"
  $D/bin/mcts_tables --tables $D/tables-$1.jsonl --out $D/results/$1.jsonl --workers ${BENCH_WORKERS:-6} --bot-version 7 2> $D/bench-$1.log
  touch $D/results/$1.done
  log "bench $1 done"
}
for X in big2 big4; do
  runrow $X-d64 $R/net-$X/weights.t4w 64/16
  runrow $X-d256 $R/net-$X/weights.t4w 256/64
done
# 5f: equal wall time: the small distilled net with sims scaled by the game-time ratio of the large net (measured at the same sims)
for X in big2 big4; do
  for b in d64 d256; do
    f=$(python3 $D/ratio.py $X-$b distill1-$b)
    base=${b#d}; [ "$b" = d64 ] && s=64 || s=256
    full=$(python3 -c "print(round($s*$f))"); fast=$(python3 -c "print(max(1,round($s/4*$f)))")
    log "equal wall $X-$b: factor $f -> small net at $full/$fast"
    runrow eqw-$X-$b $SMALL $full/$fast
  done
done
python3 $D/analyze_big.py big2 big4 > $D/big-summary.txt 2>&1
log "analysis done"
