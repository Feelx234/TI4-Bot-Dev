#!/bin/bash
# gen_driver.sh : plays gen-1024/tables.jsonl in 3-hour slices (mcts_tables resumes by id). Before every slice the worker count is sized to the free cores:
# W = clamp(floor(15 - other busy cores), MINW, MAXW), other busy = whole-box CPU over 10 s while this driver's job is not running.
# Stops (DISK_STOP) when / has < 25 GB free or the dir exceeds 4 GB. Never touches other processes.
set -u
H=/root/deploytmp/generation-improvement/training-improvement-lead/teacher1024; D=$H/gen-1024
BIN=/root/deploytmp/diversity/bin-speed/mcts_tables; MINW=${MINW:-2}; MAXW=${MAXW:-14}
busy() { python3 - <<'P'
import time
def snap():
    f=open('/proc/stat').readline().split()[1:]; v=list(map(int,f)); idle=v[3]+v[4]; return sum(v),idle
a=snap(); time.sleep(10); b=snap()
print(16*(1-(b[1]-a[1])/(b[0]-a[0])))
P
}
while :; do
  free=$(df --output=avail -BG /root | tail -1 | tr -dc 0-9); used=$(du -s -BM $H | cut -f1 | tr -dc 0-9)
  if [ "$free" -lt 25 ] || [ "$used" -gt 4000 ]; then echo "$(date -Is) free ${free} GB, dir ${used} MB: stopping"; touch $H/DISK_STOP; exit 3; fi
  n=$(wc -l < $D/results.jsonl 2>/dev/null || echo 0); t=$(wc -l < $D/tables.jsonl)
  [ "$n" -ge "$t" ] && { echo "$(date -Is) done $n/$t"; exit 0; }
  [ -f $H/STOP ] && { echo "$(date -Is) STOP file"; exit 0; }
  b=$(busy); W=$(python3 -c "import math;print(max($MINW,min($MAXW,int(math.floor(15-$b)))))")
  echo "$(date -Is) slice: other busy ${b} cores -> $W workers, done $n/$t"
  timeout -s TERM 10800 /usr/bin/time -f "%e %U %S workers=$W" -a -o $D/time.log env TI4_MCTS_CARD_SET=te MCTS_RECORD_FEATURES=5 MCTS_RECORD_KINDS=22 TI4_REACH_CACHE=1 TI4_MCTS_SPEED=1 TI4_MAX_NODES=8192 \
    nice -n 10 $BIN --tables $D/tables.jsonl --out $D/results.jsonl --workers $W --bot-version 10 --no-support-trade --game-timeout 3000 --max-decisions 15000 \
    --starts-log $D/starts.log --record $D/shards 2>> $D/stderr.log
done
