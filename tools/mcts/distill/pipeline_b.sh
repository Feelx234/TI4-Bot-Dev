#!/bin/bash
# pipeline_b.sh: gen-b. Teacher = net-d1 (the first distilled net), round-deep search 256/64 (mode=round, default k), m 8, Gumbel 1, full 0.25, rule3 0.5, rule bot v7,
# seeds 6,000,000+, 8 workers, about 3,000 games or 6 h. Then fine-tune from net-d1 on gen-b + gen-a, rescore, paired 960-seed benches (64/16, 256/64) vs net-d1 and the start net.
# Waits for stage6r to finish (the benches there use the cores). Each step skips when its output exists. Log: /root/deploytmp/distill/pipeline_b.log
D=/root/deploytmp/distill
R=/root/deploytmp/mcts-data/distill
W=/root/TI4-Bot-Dev/.claude/worktrees/agent-ab0adf5d94e573057
PY=/root/mcts-venv/bin/python
START=/root/deploytmp/mcts-selfplay/loop3-mean/gen2/net/weights.t4w
SMALL=$R/net-d1/weights.t4w
OUT=$R/gen-b
log() { echo "[$(TZ=Europe/Berlin date +%H:%M:%S)] gen-b: $*" >> $D/pipeline_b.log; }
log "waiting for stage6r"
while ! grep -q "stage6r: analysis done" $D/pipeline.log; do sleep 30; done
log "start"
if [ ! -f $OUT/summary.json ]; then
  mkdir -p $OUT
  cat > $OUT/manifest.json <<E
{"tag":"b","net":"$SMALL","teacher":"net-d1 (the first distilled net)","rule_bot_version":7,"search":"round-deep (mode=round, default k=4)","sims":"256/64","m":8,"gumbel":1.0,"full_fraction":0.25,
 "rule3":0.5,"mix":0.0,"table_mix":"50% one net seat vs 3 rule bots (recorded seat drawn by seed); 50% 4-net self-play (all 4 seats recorded)",
 "first_seed":6000000,"games_max":3000,"workers":8,"max_secs":21600,"lambda":0.95,"per_shard":20,"binary":"mcts_selfplay_r (branch core-mcts-distill-1, --mode round)","started":"$(TZ=Europe/Berlin date -Iseconds)"}
E
  nice -n 5 $D/bin/mcts_selfplay_r --net $SMALL --gen 1 --games 3000 --first 6000000 --out $OUT --workers 8 --sims 256/64 --m 8 --mode round --full 0.25 --gumbel 1 \
    --mix 0 --rule3 0.5 --bot-version 7 --per-shard 20 --max-secs 21600 --seed 6000000 2> $OUT/gen.log
  log "generation finished"
fi
if [ ! -f $D/trainb.done ]; then
  $PY $D/build_trainb.py >> $D/pipeline_b.log 2>&1
  touch $D/trainb.done
fi
if [ ! -f $R/net-gb/weights.t4w ]; then
  ( cd $W/tools/mcts; export PYTHONUNBUFFERED=1 OMP_NUM_THREADS=8
    $PY -m ti4mcts.selfplay_train --init $SMALL --selfplay $R/trainb --imitation /root/deploytmp/mcts-data/v7 --out $R/net-gb \
      --samples 100000000 --ratio 6 --lr 3e-4 --threads 8 --imit-search-frac 0.10 --imit-keep-frac 0.05 --im-held-records 0 --im-held-shards 2 \
      --seed 0 > $D/train-gb.log 2>&1 )
  log "train done"
fi
if [ ! -f $D/rescore-gb.json ]; then
  ( cd $W; $PY tools/mcts/rescore_nets.py --nets start=$START distill1=$SMALL gb=$R/net-gb/weights.t4w --selfplay $R/heldb/* --imitation /root/deploytmp/mcts-data/v7 --out $D/rescore-gb.json > $D/rescore-gb.log 2>&1 )
  log "rescore done"
fi
for b in 64/16:d64 256/64:d256; do
  sims=${b%%:*}; t=${b##*:}
  [ -f $D/results/gb-$t.done ] && continue
  python3 $D/mk_tables.py gb-$t $R/net-gb/weights.t4w $sims
  $D/bin/mcts_tables --tables $D/tables-gb-$t.jsonl --out $D/results/gb-$t.jsonl --workers 8 --bot-version 7 2> $D/bench-gb-$t.log
  touch $D/results/gb-$t.done
  log "bench gb-$t done"
done
python3 $D/analyze_gb.py > $D/gb-summary.txt 2>&1
log "pipeline_b: analysis done"
