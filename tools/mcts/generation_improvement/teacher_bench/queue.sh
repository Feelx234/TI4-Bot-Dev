#!/bin/bash
# queue.sh W ITEM ... : play arms one after another (run_arm.sh), analyse each (stat.py --append-results) as it finishes.
#   ITEM = ARM            every part of the arm
#        | ARM:PART,PART  only these parts
#        | EXTEND[ALL][@N]=A,B,..  extend.py: each listed arm whose screen is beyond +2 s.e. (ALL: every listed arm) is extended to N h2h games (default 3,840)
#        | WAITPID=PID    wait until process PID has exited (hand-over from an older queue)
# Log: ROOT/queue.log. Stops at the first arm that fails (binary error, > 3 GB dir); rerun to resume (finished ids are skipped).
T=$(dirname $(readlink -f $0)); ROOT=${TEACHER_BENCH_ROOT:-/root/deploytmp/generation-improvement/teacher-bench}
W=$1; shift
play() { # arm [parts]
  local arm=$1; shift
  echo "$(date -Is) queue: $arm ${*:-all parts}" >> $ROOT/queue.log
  # interim: once the h2h part reaches 480 results (and the screen is not finished), one RESULTS.md line marked "interim, n=480"
  local hp=$ROOT/$arm/h2h/results.jsonl n0=0; [ -f $hp ] && n0=$(wc -l < $hp)
  local watcher=
  if [ -f $ROOT/$arm/h2h/tables.jsonl ] && [ $n0 -lt 480 ] && [ $(wc -l < $ROOT/$arm/h2h/tables.jsonl) -gt 480 ]; then
    ( while [ ! -f $hp ] || [ $(wc -l < $hp) -lt 480 ]; do sleep 60; done
      python3 $T/stat.py $arm --root $ROOT --append-results --interim --note "interim, n=480" > $ROOT/$arm/stat-interim.txt 2>&1
      echo "$(date -Is) queue: $arm interim line written" >> $ROOT/queue.log ) &
    watcher=$!
  fi
  $T/run_arm.sh $arm $W "$@" >> $ROOT/queue.log 2>&1; local rc=$?
  [ -n "$watcher" ] && kill $watcher 2>/dev/null
  [ $rc -ne 0 ] && { echo "$(date -Is) queue: $arm FAILED rc=$rc, stopping" >> $ROOT/queue.log; exit 1; }
  python3 $T/stat.py $arm --root $ROOT --append-results > $ROOT/$arm/stat.txt 2>&1
  echo "$(date -Is) queue: $arm analysed -> $ROOT/$arm/stat.txt" >> $ROOT/queue.log
}
for spec in "$@"; do
  case "$spec" in
    WAITPID=*) pid=${spec#WAITPID=}; echo "$(date -Is) queue: waiting for pid $pid" >> $ROOT/queue.log
               while kill -0 $pid 2>/dev/null; do sleep 30; done ;;
    EXTEND*=*) to=${spec%%=*}; to=${to#EXTEND}; all=; case "$to" in ALL*) all=--all; to=${to#ALL};; esac; to=${to#@}
              ext=$(python3 $T/extend.py $(echo ${spec#*=} | tr , ' ') --root $ROOT ${to:+--to $to} $all 2>> $ROOT/queue.log)
              echo "$(date -Is) queue: extensions to 3,840: ${ext:-none}" >> $ROOT/queue.log
              for arm in $ext; do play $arm h2h; done ;;
    *:*) play ${spec%%:*} $(echo ${spec#*:} | tr , ' ') ;;
    *) play $spec ;;
  esac
done
echo "$(date -Is) queue: done" >> $ROOT/queue.log
