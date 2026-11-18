#!/bin/bash
# Play a table list exactly as tools/mcts/diversity/gen_v5d.py starts the generator (same flags and env), into DIR (res.jsonl, shards/,
# ans.jsonl, starts.log, run.log), plus TI4_MCTS_SPEED=1 (instrumentation only, play unchanged: gives cpu_s per game).
# usage: run_like_generator.sh BIN TABLES.jsonl DIR [WORKERS=3]      (docs/MCTS_TURNHORIZON_GENERATION.md)
BIN=$1; TABLES=$2; DIR=$3; W=${4:-3}
mkdir -p $DIR/shards
env TI4_MCTS_CARD_SET=te MCTS_RECORD_FEATURES=5 MCTS_RECORD_KINDS=22 TI4_REACH_CACHE=1 TI4_MCTS_SPEED=1 \
  nice -n 5 timeout 14400 $BIN --tables $TABLES --out $DIR/res.jsonl --workers $W --bot-version 10 --no-support-trade --game-timeout 1200 \
  --max-decisions 15000 --starts-log $DIR/starts.log --record $DIR/shards --answer-log $DIR/ans.jsonl > $DIR/run.log 2>&1
echo "rc $?" >> $DIR/run.log
