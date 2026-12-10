#!/bin/bash
# pipeline.sh -- detached continuation: wait for both generation arms (300 tables each), train 2 students per arm, run the benches.
# Logs to logs/pipeline.log; results are read from bench/<arm>/h2h/results.jsonl by stat.py and written into RESULTS.md by hand/stat script.
set -u
H=/root/deploytmp/generation-improvement/high-search-teacher
TB=/root/TI4-Bot-Dev/.claude/worktrees/agent-aad1f1be8a53f6754/tools/mcts/generation_improvement/teacher_bench
INIT=$H/nets/scratch-20261204.t4w
log() { echo "$(TZ=Europe/Berlin date '+%F %H:%M Berlin') $*" >> $H/logs/pipeline.log; }
guard() { free=$(df --output=avail -BG /root | tail -1 | tr -dc 0-9); [ "$free" -lt 11 ] && { log "STOP: free ${free} GB < 11"; exit 3; }; }
while :; do
  a=$(wc -l < $H/gen-256/results.jsonl); b=$(wc -l < $H/gen-1024/results.jsonl)
  [ "$a" -ge 300 ] && [ "$b" -ge 300 ] && break
  [ -f $H/DISK_STOP ] && { log "DISK_STOP present, pipeline ends"; exit 3; }
  sleep 300
done
log "generation done: control $a, high-search $b games"
# samples: 8 epochs over the smaller arm's records (same samples for both arms)
S=$(/root/mcts-venv/bin/python -I - <<E
import glob, gzip, io, numpy as np
def n(d):
    t = 0
    for f in glob.glob(d + "/*/meta.npy.gz"):
        t += np.load(io.BytesIO(gzip.open(f).read())).shape[0]
    return t
a, b = n("$H/gen-256/shards"), n("$H/gen-1024/shards")
print(8 * min(a, b), a, b)
E
)
SAMPLES=$(echo $S | cut -d' ' -f1); log "records control/high-search: $S -> samples $SAMPLES"
for SEED in 0 1; do
  guard
  $H/train_student.sh student-control-256-64-seed$SEED $H/gen-256/shards $SAMPLES $SEED &
  $H/train_student.sh student-high-search-1024-256-seed$SEED $H/gen-1024/shards $SAMPLES $SEED &
  wait; log "trained students seed $SEED"
done
W() { echo $H/students/$1/net/weights.t4w; }
mk() { # arm cand-key base-key first n mode-recipe record
  /usr/bin/python3 $TB/mk_tables.py --root $H/bench --arm $1 --candidate "$2" --baseline "$3" --seeds $4 $5 --mode h2h --record $6 > /dev/null 2>> $H/logs/pipeline.log
  sed -i "s#/root/deploytmp/generation-improvement/teacher-bench#$H/bench#" $H/bench/$1/arm.json
}
run() { guard; $H/run_arm_hst.sh $1 4 >> $H/logs/pipeline.log 2>&1; python3 $TB/stat.py $1 --root $H/bench --append-results >> $H/logs/stat.log 2>&1; log "bench $1 done"; }
for SEED in 0 1; do
  B=$(W student-high-search-1024-256-seed$SEED); A=$(W student-control-256-64-seed$SEED)
  mk prior-h2h-high-search-student-vs-control-student-seed$SEED "prior:$B" "prior:$A" 6600000 3840 off
  mk prior-h2h-high-search-student-vs-init-seed$SEED "prior:$B" "prior:$INIT" 6600000 3840 off
  mk prior-h2h-control-student-vs-init-seed$SEED "prior:$A" "prior:$INIT" 6600000 3840 off
  for X in prior-h2h-high-search-student-vs-control-student-seed$SEED prior-h2h-high-search-student-vs-init-seed$SEED prior-h2h-control-student-vs-init-seed$SEED; do run $X; done
done
B=$(W student-high-search-1024-256-seed0); A=$(W student-control-256-64-seed0)
mk search-h2h-high-search-student-vs-control-student-seed0 "gen:$B" "gen:$A" 6500000 960 auto
run search-h2h-high-search-student-vs-control-student-seed0
mk search-h2h-high-search-student-vs-init-seed0 "gen:$B" "gen:$INIT" 6501000 960 auto
run search-h2h-high-search-student-vs-init-seed0
mk search-h2h-control-student-vs-init-seed0 "gen:$A" "gen:$INIT" 6501000 960 auto
run search-h2h-control-student-vs-init-seed0
log "pipeline complete"
