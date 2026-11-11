#!/bin/bash
# pipeline.sh: after the distillation generation ends -> train -> rescore -> paired benches (64/16 and 256/64, 960 seeds) -> analysis.
# Logs: /root/deploytmp/distill/pipeline.log. Resumable: each stage skips when its output exists.
D=/root/deploytmp/distill
R=/root/deploytmp/mcts-data/distill
W=/root/TI4-Bot-Dev/.claude/worktrees/agent-ab0adf5d94e573057
PY=/root/mcts-venv/bin/python
START=/root/deploytmp/mcts-selfplay/loop3-mean/gen2/net/weights.t4w
NEW=$R/net-d1/weights.t4w
log() { echo "[$(TZ=Europe/Berlin date +%H:%M:%S)] $*" >> $D/pipeline.log; }
while pgrep -x mcts_selfplay > /dev/null; do sleep 30; done
log "generation finished"
python3 $D/build_train.py >> $D/pipeline.log 2>&1
if [ ! -f $NEW ]; then
  log "train start"
  cd $W/tools/mcts
  export PYTHONUNBUFFERED=1 OMP_NUM_THREADS=6
  $PY -m ti4mcts.selfplay_train --init $START --selfplay $R/train-all --imitation /root/deploytmp/mcts-data/v7 --out $R/net-d1 \
    --samples 100000000 --ratio 6 --lr 3e-4 --threads 6 --imit-search-frac 0.10 --imit-keep-frac 0.05 --im-held-records 0 --im-held-shards 2 \
    --seed 0 > $D/train-d1.log 2>&1
  log "train done"
fi
if [ ! -f $D/rescore.json ]; then
  cd $W
  $PY tools/mcts/rescore_nets.py --nets start=$START distill1=$NEW --selfplay $R/held/* --imitation /root/deploytmp/mcts-data/v7 --out $D/rescore.json > $D/rescore.log 2>&1
  log "rescore done"
fi
mkdir -p $D/results
for b in 64/16:d64 256/64:d256; do
  sims=${b%%:*}; tag=${b##*:}
  if [ ! -f $D/tables-$tag.jsonl ]; then
    python3 - "$sims" "$tag" "$NEW" <<'E'
import json, sys
sims, tag, net = sys.argv[1:4]
spec = f"mcts:net={net},sims={sims},m=8,gumbel=0"
with open(f"/root/deploytmp/distill/tables-{tag}.jsonl", "w") as f:
    for i in range(960):
        p = (i // 24) % 4
        seats = ["rule"] * 4
        seats[p] = spec
        f.write(json.dumps({"id": f"distill1-{tag}-{i}", "seed": 1000000 + i, "place": p, "seats": seats, "players": ["x"] * 4}) + "\n")
E
  fi
  log "bench $tag start"
  $D/bin/mcts_tables --tables $D/tables-$tag.jsonl --out $D/results/distill1-$tag.jsonl --workers ${BENCH_WORKERS:-6} --bot-version 7 2> $D/bench-$tag.log
  log "bench $tag done"
done
python3 $D/analyze_d.py distill1 > $D/bench-summary.txt 2>&1
log "analysis done"

# stage 5 (user request 2026-11-09): larger nets, see stage5.sh
bash /root/deploytmp/distill/stage5.sh

# stage 6 (user request 2026-11-10): repeat the distillation on the scaling data, see stage6.sh
bash /root/deploytmp/distill/stage6.sh
