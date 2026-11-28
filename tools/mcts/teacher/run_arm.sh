#!/bin/bash
# Play one arm directory of make_smoke_tables.py (tables.jsonl inside) with BIN, recording, nice 10; CPU time in DIR/time.txt.
#   run_arm.sh DIR [BIN] [WORKERS]     default BIN /root/deploytmp/generation-improvement/bin/mcts_tables, WORKERS 4
# Env passed through (e.g. TI4_MCTS_SPEED=1). docs/MCTS_GENERATION_TEACHER_KNOBS.md.
D=$1; BIN=${2:-/root/deploytmp/generation-improvement/bin/mcts_tables}; W=${3:-4}
cd "$D" || exit 1
rm -rf shards answers.jsonl results.jsonl
TI4_MCTS_CARD_SET=te TI4_REACH_CACHE=1 MCTS_RECORD_FEATURES=5 MCTS_RECORD_KINDS=22 \
  /usr/bin/time -f "user %U sys %S wall %e maxrss_kb %M" -o time.txt \
  nice -n 10 "$BIN" --tables tables.jsonl --out results.jsonl --workers "$W" --bot-version 10 --no-support-trade \
  --game-timeout 1200 --max-decisions 15000 --record shards --answer-log answers.jsonl > run.out 2> run.err
echo "exit $?" >> time.txt
