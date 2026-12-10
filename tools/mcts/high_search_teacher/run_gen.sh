#!/bin/bash
# run_gen.sh DIR WORKERS [ENV=V ...]  -- plays DIR/tables.jsonl (resumable by id), records v5 shards into DIR/shards, nice 10.
# Stops (exit 3) when / has < 11 GB free; the experiment dir must stay < 3 GB.
set -u
H=/root/deploytmp/generation-improvement/high-search-teacher
D=$H/$1; W=$2; shift; shift
BIN=/root/deploytmp/diversity/bin-speed/mcts_tables
while :; do
  free=$(df --output=avail -BG /root | tail -1 | tr -dc 0-9)
  if [ "$free" -lt 11 ]; then echo "$(date -Is) free ${free} GB < 11: stopping"; touch $H/DISK_STOP; exit 3; fi
  used=$(du -s -BM $H | cut -f1 | tr -dc 0-9)
  if [ "$used" -gt 2800 ]; then echo "$(date -Is) experiment dir ${used} MB > 2.8 GB: stopping"; touch $H/DISK_STOP; exit 3; fi
  # run in 30-minute slices so the disk guard is re-checked; mcts_tables resumes by id
  timeout -s TERM 1800 /usr/bin/time -f "%e %U %S" -a -o $D/time.log env TI4_MCTS_CARD_SET=te MCTS_RECORD_FEATURES=5 MCTS_RECORD_KINDS=22 TI4_REACH_CACHE=1 TI4_MCTS_SPEED=1 "$@" \
    nice -n 10 $BIN --tables $D/tables.jsonl --out $D/results.jsonl --workers $W --bot-version 10 --no-support-trade --game-timeout 3000 --max-decisions 15000 \
    --starts-log $D/starts.log --record $D/shards --answer-log $D/answers.jsonl 2>> $D/stderr.log
  rc=$?
  n=$(wc -l < $D/results.jsonl 2>/dev/null || echo 0); t=$(wc -l < $D/tables.jsonl)
  echo "$(date -Is) $1 slice rc=$rc done $n/$t"
  [ "$n" -ge "$t" ] && exit 0
done
