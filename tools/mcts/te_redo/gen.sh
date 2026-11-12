#!/bin/bash
# te redo generation: one resumable mcts_tables queue (done ids are skipped), te cards, Support trades off, every game persisted
# (--record: one shard per game, replayable from seed + seats). usage: gen.sh [WORKERS] [HOURS]
D=/root/deploytmp/te-redo
export TI4_MCTS_CARD_SET=te MCTS_RECORD_FEATURES=3
exec nice -n ${NICE:-0} timeout $(( ${2:-8} * 3600 )) $D/bin/mcts_tables --tables $D/gen/tables.jsonl --out $D/gen/results.jsonl \
  --workers ${1:-6} --bot-version 7 --no-support-trade --record $D/gen/shards 2>> $D/gen/gen.log
