#!/bin/bash
# bench.sh ARM CANDIDATE_KEY BASELINE_KEY FIRST_SEED GAMES WORKERS  : head-to-head (candidate two seats), unrecorded (disk), niced 10,
# appends one line to $ROOT/RESULTS.md. Keys as in generation_improvement/teacher_bench/mk_tables.py. BIN overrides the binary. Resumable.
set -u
ROOT=/root/deploytmp/generation-improvement/training-improvement-lead/bench
T=$(dirname "$(readlink -f "$0")")/../generation_improvement/teacher_bench
ARM=$1; CAND=$2; BASE=$3; FIRST=$4; N=$5; W=$6
BIN=${BIN:-/root/deploytmp/diversity/bin-speed/mcts_tables}
D=$ROOT/$ARM/h2h
[ -f $D/tables.jsonl ] || python3 $T/mk_tables.py --arm $ARM --candidate "$CAND" --baseline "$BASE" --seeds $FIRST $N --mode h2h --record off --bin $BIN --root $ROOT || exit 2
free=$(df --output=avail -BM /root | tail -1 | tr -dc 0-9)
while [ "$free" -lt 10752 ]; do echo "$ARM: only ${free} MB free (< 10.5 GB), waiting"; sleep 600; free=$(df --output=avail -BM /root | tail -1 | tr -dc 0-9); done
done0=$( [ -f $D/results.jsonl ] && wc -l < $D/results.jsonl || echo 0 )
/usr/bin/time -f "%e %U %S" -o $D/time.tmp env TI4_MCTS_CARD_SET=te MCTS_RECORD_FEATURES=5 MCTS_RECORD_KINDS=22 TI4_REACH_CACHE=1 TI4_MCTS_SPEED=1 \
  nice -n 10 $BIN --tables $D/tables.jsonl --out $D/results.jsonl --workers $W --bot-version 10 --no-support-trade --game-timeout 1200 --max-decisions 15000 --starts-log $D/starts.log 2>> $D/stderr.log
rc=$?
echo "$(tail -1 $D/time.tmp) $(($(wc -l < $D/results.jsonl) - done0)) workers=$W" >> $D/time.log; rm -f $D/time.tmp
[ $rc -ne 0 ] && { echo "$ARM rc=$rc"; exit $rc; }
python3 $T/stat.py $ARM --root $ROOT --append-results > $ROOT/$ARM/stat.txt
tail -1 $ROOT/RESULTS.md
