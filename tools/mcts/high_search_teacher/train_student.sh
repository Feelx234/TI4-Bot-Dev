#!/bin/bash
# train_student.sh NAME SHARDDIR SAMPLES SEED [OUTROOT]  -- fine-tune scratch-20261204 on ONE arm's shards (all records, 13-kind narrowing), warm-lane hyperparameters
# (lr 3e-4, imitation 0.03/0.02, batch 256), 1 thread, nice 10.
set -eu
H=/root/deploytmp/generation-improvement/high-search-teacher
NAME=$1; SH=$2; SAMPLES=$3; SEED=$4; OUT=${5:-$H/students}/$NAME
mkdir -p $OUT
cat > $OUT/select.spec.json <<E
{"seatmap": "/root/deploytmp/strongdata-target/seatmap.npz", "kinds": 13,
 "rules": [{"prefix": "$SH/", "keep": "all", "policy": "all"}]}
E
cd /root/TI4-Bot-Dev/.claude/worktrees/agent-aad1f1be8a53f6754/tools/mcts
PYTHONUNBUFFERED=1 OMP_NUM_THREADS=1 TI4_FEATURE_VERSION=5 TI4_SD_SELECT=$OUT/select.spec.json TI4_SKIP_NEW_COUNT=1 \
nice -n 10 /root/mcts-venv/bin/python -m ti4mcts.selfplay_train --init /root/deploytmp/diversity/nets/scratch-20261204/weights.t4w \
  --selfplay $SH --held-selfplay /root/deploytmp/reach/data/v5-held --imitation /root/deploytmp/features-v3/data/v7-train \
  --held-imitation /root/deploytmp/features-v3/data/v7-held --out $OUT/net --samples $SAMPLES --ratio 1000000000 --new-repeat 1 --lr 3e-4 \
  --threads 1 --imit-search-frac 0.03 --imit-keep-frac 0.02 --im-held-records 0 --im-held-shards 2 --seed $SEED --ckpt-minutes 0 > $OUT/train.log 2>&1
