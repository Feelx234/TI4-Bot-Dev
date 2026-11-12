#!/bin/bash
# pipeline_phase1.sh: after the v7 re-encode: group the per-game v3 shards (held-out games = the games of the old held shards), verify against the
# stored v2 shards, then the from-scratch imitation runs (v3, and the v2 control = every v3 column masked). Log /root/deploytmp/features-v3/phase1.log
D=/root/deploytmp/features-v3
O=$D/data
PY=/root/mcts-venv/bin/python
W=/root/TI4-Bot-Dev/.claude/worktrees/agent-aeda1c65ae5ed32b2
T=$W/tools/mcts
OLD7=/root/deploytmp/mcts-data/v7
THREADS=${THREADS:-3}
log() { echo "[$(TZ=Europe/Berlin date +%m-%d\ %H:%M:%S)] phase1: $*" >> $D/phase1.log; }
while [ ! -f $O/v7.done ]; do sleep 20; done
if [ ! -f $O/v7-grouped.done ]; then
  OLDHELD=$(cd $T && $PY -c "
from ti4mcts.stream import find_shards, split_shards
print(' '.join(str(p) for p in split_shards(find_shards(['$OLD7']))[1]))")
  $PY $T/features_v3/reshard.py --src $O/v7 --train $O/v7-train --held $O/v7-held --held-from $OLDHELD --games-per-shard 100 --workers 4 >> $D/phase1.log 2>&1
  touch $O/v7-grouped.done; log "v7 grouped"
fi
if [ ! -f $O/v7-verify.json ]; then
  # all games: the old shards are keyed by (seed, actor, decision)
  $PY $T/features_v3/verify_reencode.py $OLD7 --new $O/v7-train $O/v7-held --out $O/v7-verify.json >> $D/phase1.log 2>&1
  log "v7 verified"
fi
export PYTHONUNBUFFERED=1 OMP_NUM_THREADS=$THREADS
CFG="--d 48 --heads 3 --ff 96 --pool-mode mean"
for arm in v3:none v2c:all; do
  name=${arm%%:*}; drop=${arm##*:}
  [ -f $D/imit-$name/weights.t4w ] && continue
  log "imitation $name start"
  ( cd $T; if [ "$drop" = none ]; then unset TI4_DROP_GROUPS; else export TI4_DROP_GROUPS=$drop; fi
    nice -n 5 $PY -m ti4mcts.train --stream --shards $O/v7-train --held-shards $O/v7-held/* --out $D/imit-$name --epochs 5 --batch 256 --lr 1e-3 \
      --threads $THREADS $CFG --seed 0 --value-per-game 10 > $D/imit-$name.log 2>&1 )
  log "imitation $name done"
done
log "phase1 done"
