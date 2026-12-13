#!/bin/bash
# train_arm.sh NAME TRAIN_DIR [SAMPLES=400000]: warm start from W5f on one arm's resharded games (docs/MCTS_REANALYSE.md): the recipe of
# tools/mcts/reach/train_reach.py W (lr 3e-4, imitation 0.10 / 0.05 of the v7 data, seed 0, feature version 5) with the arm's shards as the only
# self-play data, so that two arms differ in their policy targets only. Held-out: the original v5 held-out games of held100.seeds.
# The trainer is the recipe's copy of tools/mcts (core-mcts-reach-1) in /root/deploytmp/reanalyse/py. Output: /root/deploytmp/reanalyse/nets/NAME.
set -e
NAME=$1 TRAIN=$2 SAMPLES=${3:-400000}
R=/root/deploytmp/reanalyse; F=/root/deploytmp/features-v3; W=/root/deploytmp/reach/nets/reach-w5f/weights.t4w
NETS=${NETS:-$R/nets}; OUT=$NETS/$NAME; mkdir -p $OUT
[ -f $OUT/weights.t4w ] && [ -f $OUT/train.json ] && { echo "done already: $OUT"; exit 0; }
cd $R/py
PYTHONDONTWRITEBYTECODE=1 PYTHONUNBUFFERED=1 OMP_NUM_THREADS=3 TI4_FEATURE_VERSION=5 nice -n 10 /root/mcts-venv/bin/python -m ti4mcts.selfplay_train \
  --init $W --selfplay $TRAIN --held-selfplay $R/data/held-orig --imitation $F/data/v7-train --held-imitation $F/data/v7-held \
  --out $OUT --samples $SAMPLES --ratio 1000000000 --new-repeat 1 --lr 3e-4 --threads 3 --imit-search-frac 0.10 --imit-keep-frac 0.05 \
  --im-held-records 0 --im-held-shards 2 --seed 0 --ckpt-minutes 12 --resume > $NETS/$NAME.log 2>&1
