#!/bin/bash
# run_arm.sh ARM [WORKERS=8] [PART ...]   (docs/MCTS_GENERATION_TEACHER_BENCH.md)
# Plays the parts of ROOT/<ARM>/arm.json (made by mk_tables.py; default: every part) with the arm's binary, niced 10, W workers, into
# ROOT/<ARM>/<part>/ {results.jsonl, starts.log, shards/ (if the part records), answers.jsonl, time.log}. Resumable: mcts_tables skips ids
# already in results.jsonl. Waits (re-check every 10 min) while / has < 12 GB free; refuses when the teacher-bench dir is > 3 GB.
# Env per process: the generator's (TI4_MCTS_CARD_SET=te MCTS_RECORD_FEATURES=5 MCTS_RECORD_KINDS=22 TI4_REACH_CACHE=1), TI4_MCTS_SPEED=1
# (per-seat search time instrumentation; play unchanged) and the arm's `env` (e.g. TI4_MAX_NODES, which is global to the process).
set -u
ROOT=${TEACHER_BENCH_ROOT:-/root/deploytmp/generation-improvement/teacher-bench}
ARM=$1; W=${2:-8}; shift; [ $# -gt 0 ] && shift
A=$ROOT/$ARM; [ -f $A/arm.json ] || { echo "no $A/arm.json"; exit 2; }
PARTS="$*"; [ -z "$PARTS" ] && PARTS=$(python3 -c "import json;print(' '.join(json.load(open('$A/arm.json'))['parts']))")
BIN=$(python3 -c "import json;print(json.load(open('$A/arm.json'))['bin'])")
ARMENV=$(python3 -c "import json;print(' '.join(f'{k}={v}' for k,v in json.load(open('$A/arm.json'))['env'].items()))")
for P in $PARTS; do
  D=$A/$P; [ -f $D/tables.jsonl ] || { echo "no $D/tables.jsonl"; exit 2; }
  # Disk guard: wait and re-check every 10 min (TEACHER_BENCH_NOWAIT=1: give up instead), so a queue resumes by itself.
  while :; do
    free=$(df --output=avail -BG /root | tail -1 | tr -dc 0-9)
    [ "$free" -ge 12 ] && break
    [ -n "${TEACHER_BENCH_NOWAIT:-}" ] && { echo "$(date -Is) $ARM/$P: only ${free} GB free on /root (< 12), not starting"; exit 3; }
    echo "$(date -Is) $ARM/$P: only ${free} GB free on /root (< 12), waiting 10 min"; sleep 600
  done
  used=$(du -s -BM $ROOT | cut -f1 | tr -dc 0-9)
  [ "$used" -gt 3000 ] && { echo "$(date -Is) $ARM/$P: teacher-bench dir is ${used} MB (> 3 GB), not starting"; exit 3; }
  REC=$(python3 -c "import json;print(int(json.load(open('$A/arm.json'))['parts']['$P']['record']))")
  RULE=$(grep -c '"rule"' $D/tables.jsonl)
  ARGS=(--tables $D/tables.jsonl --out $D/results.jsonl --workers $W --bot-version 10 --no-support-trade --game-timeout 1200 --max-decisions 15000
        --starts-log $D/starts.log --answer-log $D/answers.jsonl)
  [ "$REC" = 1 ] && ARGS+=(--record $D/shards)
  [ "$RULE" -gt 0 ] && ARGS+=(--rule-leadership-multi)
  done0=$( [ -f $D/results.jsonl ] && wc -l < $D/results.jsonl || echo 0 )
  echo "$(date -Is) $ARM/$P: start, $done0/$(wc -l < $D/tables.jsonl) done, W=$W record=$REC env=[$ARMENV] bin=$BIN"
  # time.log: one line per invocation: wall user sys (s) and the number of games finished by this invocation.
  /usr/bin/time -f "%e %U %S" -o $D/time.tmp env TI4_MCTS_CARD_SET=te MCTS_RECORD_FEATURES=5 MCTS_RECORD_KINDS=22 TI4_REACH_CACHE=1 TI4_MCTS_SPEED=1 $ARMENV \
     nice -n 10 $BIN "${ARGS[@]}" 2>> $D/stderr.log
  rc=$?
  done1=$(wc -l < $D/results.jsonl)
  echo "$(cat $D/time.tmp | tail -1) $((done1 - done0)) workers=$W" >> $D/time.log; rm -f $D/time.tmp
  echo "$(date -Is) $ARM/$P: rc=$rc, $done1 results (+$((done1 - done0)))"
  [ $rc -ne 0 ] && exit $rc
done
exit 0
