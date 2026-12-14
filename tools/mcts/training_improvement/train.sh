#!/bin/bash
# train.sh NAME LR SEED SAMPLES [THREADS] : one warm step from the league leader scratch-20261204 on the frozen pool window of the scheduled
# warm lane (run warm-start-20261213-0600, read-only), same recipe otherwise. Extra env (e.g. TI4_W_VALUE) passes through. INIT / RUN override.
set -u
ROOT=/root/deploytmp/generation-improvement/training-improvement-lead
RUN=${RUN:-/root/deploytmp/scheduled-training/warm-start-20261213-0600}
INIT=${INIT:-/root/deploytmp/diversity/nets/scratch-20261204/weights.t4w}
NAME=$1; LR=$2; SEED=$3; SAMPLES=$4; TH=${5:-1}
OUT=$ROOT/train/$NAME
cd "$(dirname "$(readlink -f "$0")")/.." || exit 2
mkdir -p $OUT
while [ $(df --output=avail -BM /root | tail -1 | tr -dc 0-9) -lt 10752 ]; do sleep 600; done   # disk floor 10.5 GB: the generator needs the rest
env TI4_FEATURE_VERSION=5 TI4_SD_SELECT=$RUN/select.spec.json TI4_SD_EXCLUDE=$RUN/th_recorded_games.txt TI4_SKIP_NEW_COUNT=1 OMP_NUM_THREADS=$TH MKL_NUM_THREADS=$TH \
  nice -n 10 /root/mcts-venv/bin/python -m ti4mcts.selfplay_train --init $INIT \
  --selfplay $RUN/views/strong-extra-1/v5dsnap $RUN/views/strong-extra-0/v5dsnap $RUN/data/v5dsnap-train --held-selfplay /root/deploytmp/reach/data/v5-held \
  --imitation /root/deploytmp/features-v3/data/v7-train --held-imitation /root/deploytmp/features-v3/data/v7-held --out $OUT \
  --samples $SAMPLES --ratio 1000000000 --new-repeat 1 --lr $LR --threads $TH --imit-search-frac 0.03 --imit-keep-frac 0.02 --im-held-records 0 --im-held-shards 2 --seed $SEED --ckpt-minutes 12 --resume >> $OUT/train.log 2>&1
rc=$?
echo "$(date -Is) $NAME rc=$rc" >> $ROOT/logs/train-done.log
