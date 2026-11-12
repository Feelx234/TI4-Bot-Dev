#!/bin/bash
# diversity generation: one resumable mcts_tables queue (done ids skipped), te cards, Support trades off, every game persisted (--record).
# usage: gen.sh DIR TABLES [WORKERS] [HOURS]      (DIR = /root/deploytmp/diversity/<run>)
D=${1:?dir}; T=${2:?tables}; mkdir -p $D/shards
export TI4_MCTS_CARD_SET=te MCTS_RECORD_FEATURES=3 CARGO_INCREMENTAL=0
exec nice -n ${NICE:-0} timeout $(( ${4:-8} * 3600 )) /root/deploytmp/diversity/bin/mcts_tables --tables $T --out $D/results.jsonl \
  --workers ${3:-5} --bot-version 7 --no-support-trade --record $D/shards 2>> $D/gen.log
