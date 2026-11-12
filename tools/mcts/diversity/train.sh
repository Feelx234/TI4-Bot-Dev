#!/bin/bash
# diversity retrain: reshard the new shards (every 20th game held out, whole games), then the te redo recipe on new + te redo + old data.
# usage: train.sh ARM INIT_WEIGHTS [THREADS] [SHARDS_DIR...]   (ARM under /root/deploytmp/diversity/nets)
D=/root/deploytmp/diversity; R=/root/deploytmp/te-redo; F=/root/deploytmp/features-v3
PY=/root/mcts-venv/bin/python; T=/root/TI4-Bot-Dev/.claude/worktrees/diversity-1/tools/mcts
ARM=$1; INIT=$2; TH=${3:-4}; shift 3; SRC=${@:-$D/gen/shards}
mkdir -p $D/data $D/nets
if [ ! -f $D/data/div.done ]; then
  rm -rf $D/data/div-train $D/data/div-held
  for s in $SRC; do $PY $T/features_v3/reshard.py --src $s --train $D/data/div-train-$(basename $(dirname $s)) --held $D/data/div-held-$(basename $(dirname $s)) --held-every 20 --games-per-shard 20 --workers 4 || exit 1; done
  touch $D/data/div.done
fi
DT=$(ls -d $D/data/div-train-*); DH=$(ls -d $D/data/div-held-*)
count() { $PY - "$@" <<'P'
import sys
sys.path.insert(0, "/root/TI4-Bot-Dev/.claude/worktrees/diversity-1/tools/mcts")
from ti4mcts.data import Shard
from ti4mcts.stream import find_shards
print(sum(len(Shard(p)) for p in find_shards(sys.argv[1:])))
P
}
NNEW=$(count $DT); NOLD=$(( $(count $R/data/te-train) + $(count $F/data/gen-a-train) + $(count $R/data/genb-train) ))
RATIO=$($PY -c "print(6*($NNEW+$NOLD)/$NNEW)")
echo "new records $NNEW, old (te redo + gen-a + gen-b) $NOLD, ratio $RATIO" | tee $D/nets/$ARM.mix
cd $T; export PYTHONUNBUFFERED=1 OMP_NUM_THREADS=$TH
nice -n 5 $PY -m ti4mcts.selfplay_train --init $INIT \
  --selfplay $F/data/gen-a-train $R/data/genb-train $R/data/te-train $DT \
  --held-selfplay $DH $R/data/te-held $F/data/gen-a-held $R/data/genb-held \
  --imitation $F/data/v7-train --held-imitation $F/data/v7-held \
  --out $D/nets/$ARM --samples 1000000000 --ratio $RATIO --lr 3e-4 --threads $TH --imit-search-frac 0.10 --imit-keep-frac 0.05 \
  --im-held-records 0 --im-held-shards 2 --seed 0 > $D/nets/$ARM.log 2>&1
