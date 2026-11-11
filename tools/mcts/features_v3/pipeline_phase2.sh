#!/bin/bash
# pipeline_phase2.sh: after gen-a is re-encoded: group + verify gen-a, then the fine-tune arms (same recipe as net-d1: lr 3e-4, 6 passes over the new
# records, imitation shares 0.10 / 0.05, mean pool, d48), all on the same held games. Each arm skips when its weights exist.
# Arms: warm-v3 (init net-d1, zero-initialised new columns), warm-v2c (control: every v3 column masked = the v2 net on the same data),
#       scratch-v3 / scratch-v2c (init = the from-scratch imitation runs of phase 1), warm-no-<group> (ablations of warm-v3).
# Log: /root/deploytmp/features-v3/phase2.log
D=/root/deploytmp/features-v3
O=$D/data
PY=/root/mcts-venv/bin/python
W=/root/TI4-Bot-Dev/.claude/worktrees/agent-aeda1c65ae5ed32b2
T=$W/tools/mcts
OLDA=/root/deploytmp/mcts-data/distill/gen-a
D1=/root/deploytmp/mcts-data/distill/net-d1/weights.t4w
THREADS=${THREADS:-4}
log() { echo "[$(TZ=Europe/Berlin date +%m-%d\ %H:%M:%S)] phase2: $*" >> $D/phase2.log; }
while [ ! -f $O/gen-a.done ]; do sleep 30; done
if [ ! -f $O/gen-a-grouped.done ]; then
  OLDHELD=$(ls -d /root/deploytmp/mcts-data/distill/held/*/ | sed 's#/$##' | xargs -n1 readlink -f | tr '\n' ' ')
  $PY $T/features_v3/reshard.py --src $O/gen-a --train $O/gen-a-train --held $O/gen-a-held --held-from $OLDHELD --games-per-shard 20 --workers 3 >> $D/phase2.log 2>&1
  touch $O/gen-a-grouped.done; log "gen-a grouped"
fi
if [ ! -f $O/gen-a-verify.json ]; then
  $PY $T/features_v3/verify_reencode.py $OLDA --new $O/gen-a-train $O/gen-a-held --out $O/gen-a-verify.json >> $D/phase2.log 2>&1
  log "gen-a verified"
fi
arm() { # name init drop
  local name=$1 init=$2 drop=$3
  [ -f $D/nets/$name/weights.t4w ] && return
  log "arm $name start (init $init, drop '$drop')"
  ( cd $T; export PYTHONUNBUFFERED=1 OMP_NUM_THREADS=$THREADS
    if [ "$drop" = none ]; then unset TI4_DROP_GROUPS; else export TI4_DROP_GROUPS=$drop; fi
    $PY -m ti4mcts.selfplay_train --init $init --selfplay $O/gen-a-train --held-selfplay $O/gen-a-held --imitation $O/v7-train --held-imitation $O/v7-held \
      --out $D/nets/$name --samples 100000000 --ratio 6 --lr 3e-4 --threads $THREADS --imit-search-frac 0.10 --imit-keep-frac 0.05 \
      --im-held-records 0 --im-held-shards 2 --seed 0 > $D/nets/$name.log 2>&1 )
  log "arm $name done"
}
mkdir -p $D/nets
arm warm-v3 $D1 none &
arm warm-v2c $D1 all &
wait
arm scratch-v3 $D/imit-v3/weights.t4w none &
arm scratch-v2c $D/imit-v2c/weights.t4w all &
wait
for g in production_potential strength_reach objective_deficit distances_tempo resource; do
  arm warm-no-$g $D1 $g &
  if [ "$g" = strength_reach ] || [ "$g" = distances_tempo ]; then wait; fi
done
wait
log "phase2 done"
