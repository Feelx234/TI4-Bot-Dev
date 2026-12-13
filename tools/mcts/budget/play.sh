#!/bin/bash
# play.sh TABLES.jsonl OUTDIR WORKERS [record]: the budget study's table runner (generator binary bin-speed, rule bot v10, te cards, no Support trades,
# 13-kind v5 records + answer log when 'record' is given). Resumable by results.jsonl (finished ids are skipped by the harness).
set -e
TB=$1 OUT=$2 W=${3:-4} REC=$4
mkdir -p $OUT
EXTRA=""
[ -n "$REC" ] && EXTRA="--record $OUT/shards --answer-log $OUT/answers.jsonl"
TI4_MCTS_CARD_SET=te TI4_REACH_CACHE=1 MCTS_RECORD_FEATURES=5 MCTS_RECORD_KINDS=13 nice -n 5 /root/deploytmp/diversity/bin-speed/mcts_tables \
  --tables $TB --out $OUT/results.jsonl --workers $W --bot-version 10 --no-support-trade --rule-leadership-multi \
  --game-timeout 1200 --max-decisions 15000 --starts-log $OUT/starts.log $EXTRA 2>> $OUT/log.txt
