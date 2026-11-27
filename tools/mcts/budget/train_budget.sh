#!/bin/bash
# train_budget.sh NAME TRAIN_DIR [SAMPLES=300000]: the recipe of tools/mcts/reanalyse/train_arm.sh (warm start from W5f, lr 3e-4, imitation 0.10/0.05 of the v7
# data, seed 0, feature version 5, 3 threads) on one arm's games only, so arms differ in their data only. Held-out for the trainer's own log: the held games H.
# Output /root/deploytmp/budget-targets/nets/NAME.
set -e
NAME=$1 TRAIN=$2 SAMPLES=${3:-300000}
R=/root/deploytmp/reanalyse; B=/root/deploytmp/budget-targets; F=/root/deploytmp/features-v3; W=/root/deploytmp/reach/nets/reach-w5f/weights.t4w
OUT=$B/nets/$NAME; mkdir -p $OUT
[ -f $OUT/weights.t4w ] && [ -f $OUT/train.json ] && { echo "done already: $OUT"; exit 0; }
cd $R/py
PYTHONDONTWRITEBYTECODE=1 PYTHONUNBUFFERED=1 OMP_NUM_THREADS=3 TI4_FEATURE_VERSION=5 nice -n 5 /root/mcts-venv/bin/python -m ti4mcts.selfplay_train \
  --init $W --selfplay $TRAIN --held-selfplay $B/data/held-orig --imitation $F/data/v7-train --held-imitation $F/data/v7-held \
  --out $OUT --samples $SAMPLES --ratio 1000000000 --new-repeat 1 --lr 3e-4 --threads 3 --imit-search-frac 0.10 --imit-keep-frac 0.05 \
  --im-held-records 0 --im-held-shards 2 --seed ${SEED:-0} --ckpt-minutes 12 --resume > $B/nets/$NAME.log 2>&1
