#!/bin/bash
# Cut-over of docs/MCTS_TURNHORIZON_RECORD.md: stop the live v5d generator by the EXACT PIDs given (verify them first with
#   ps -eo pid,ppid,etimes,args | grep -E 'gen_v5d|bin-th/mcts_tables'
# : the gen_v5d.py wrapper and every mcts_tables child writing to v5d/, orphans with ppid 1 included), check that none is left, switch the
# unplayed turn-horizon tables to a recorded seat in place (backup tables.bak13), restart gen_v5d.py on the same binary (bin-th).
# usage: bash cutover_record.sh PID [PID...]
set -u
[ $# -ge 1 ] || { echo "usage: $0 PID..."; exit 2; }
D=/root/deploytmp/diversity; V=$D/v5d; W=$(cd "$(dirname "$0")/../../.." && pwd)
procs() { ps -eo pid,ppid,etimes,args | grep -E 'gen_v5d|mcts_tables --tables /root/deploytmp/diversity/v5d/' | grep -v -E 'grep|cutover_record'; }
echo "== before"; procs
kill "$@"
for i in $(seq 1 60); do [ -z "$(procs)" ] && break; sleep 2; done
LEFT=$(procs)
if [ -n "$LEFT" ]; then echo "STILL RUNNING (nothing changed):"; echo "$LEFT"; exit 1; fi
echo "== none left"
[ -e $V/tables.bak13 ] && { echo "tables.bak13 exists: refusing to overwrite"; exit 1; }
cp $V/tables.jsonl $V/tables.bak13
python3 $W/tools/mcts/diversity/th_record_switch.py $V/tables.bak13 $V/tables.new13 --done $V/results.jsonl --ids-out $V/th_switched13.txt || exit 1
[ "$(wc -l < $V/tables.new13)" = "$(wc -l < $V/tables.bak13)" ] || { echo "line count differs"; exit 1; }
mv $V/tables.new13 $V/tables.jsonl
cd /root/TI4-Bot-Dev/.claude/worktrees/diversity-1 && GEN_BIN=$D/bin-th/mcts_tables GEN_BOT_VERSION=10 nohup nice -n 10 python3 tools/mcts/diversity/gen_v5d.py >> $V/resume14.log 2>&1 &
echo $! > $V/gen.pid
sleep 10; echo "== after"; procs
