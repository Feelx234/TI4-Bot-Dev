#!/bin/bash
# te redo retrain: group the te shards (every 20th game held out), group gen-b (old pok, every 20th held), then the arm(s).
# usage: train.sh ARM INIT_WEIGHTS [THREADS]   (ARM = name under /root/deploytmp/te-redo/nets)
# Mix: te shards (newest generation, drives the step count) + gen-a-train + gen-b-train (old pok); samples = 6 passes over EVERY record.
# Imitation: the v7 rule-bot shards of the features-v3 lane (pok cards; no te imitation data exists), shares 0.10 / 0.05 as in the lane.
D=/root/deploytmp/te-redo
F=/root/deploytmp/features-v3
PY=/root/mcts-venv/bin/python
T=/root/TI4-Bot-Dev/.claude/worktrees/te-redo-1/tools/mcts
ARM=$1; INIT=$2; TH=${3:-4}
mkdir -p $D/data $D/nets
if [ ! -f $D/data/te.done ]; then
  $PY $T/features_v3/reshard.py --src $D/gen/shards --train $D/data/te-train --held $D/data/te-held --held-every 20 --games-per-shard 20 --workers 4 && touch $D/data/te.done
fi
if [ ! -f $D/data/genb.done ]; then
  $PY $T/features_v3/reshard.py --src $F/data/gen-b --train $D/data/genb-train --held $D/data/genb-held --held-every 20 --games-per-shard 20 --workers 4 && touch $D/data/genb.done
fi
count() { $PY - "$@" <<'P'
import sys
sys.path.insert(0, "/root/TI4-Bot-Dev/.claude/worktrees/te-redo-1/tools/mcts")
from ti4mcts.data import Shard
from ti4mcts.stream import find_shards
print(sum(len(Shard(p)) for p in find_shards(sys.argv[1:])))
P
}
NTE=$(count $D/data/te-train); NOLD=$(( $(count $F/data/gen-a-train) + $(count $D/data/genb-train) ))
RATIO=$($PY -c "print(6*($NTE+$NOLD)/$NTE)")
echo "te records $NTE, old pok records $NOLD, ratio $RATIO" | tee $D/nets/$ARM.mix
cd $T; export PYTHONUNBUFFERED=1 OMP_NUM_THREADS=$TH
nice -n 5 $PY -m ti4mcts.selfplay_train --init $INIT \
  --selfplay $F/data/gen-a-train $D/data/genb-train $D/data/te-train \
  --held-selfplay $D/data/te-held $F/data/gen-a-held $D/data/genb-held \
  --imitation $F/data/v7-train --held-imitation $F/data/v7-held \
  --out $D/nets/$ARM --samples 1000000000 --ratio $RATIO --lr 3e-4 --threads $TH --imit-search-frac 0.10 --imit-keep-frac 0.05 \
  --im-held-records 0 --im-held-shards 2 --seed 0 > $D/nets/$ARM.log 2>&1
