#!/bin/bash
# pipeline_phase3.sh: after phase 2: parity + forward-time fixtures, paired benches (64/16 and 256/64, 960 seeds, m 8, Gumbel 0, 3 rule bots v7) of warm-v3,
# scratch-v3 (both budgets) and warm-v2c (64/16), then the analysis against net-d1 and the start net. Each step skips when its output exists.
# Log: /root/deploytmp/features-v3/phase3.log
D=/root/deploytmp/features-v3
PY=/root/mcts-venv/bin/python
W=/root/TI4-Bot-Dev/.claude/worktrees/agent-aeda1c65ae5ed32b2
T=$W/tools/mcts
B=$D/bin
R=$D/results
log() { echo "[$(TZ=Europe/Berlin date +%m-%d\ %H:%M:%S)] phase3: $*" >> $D/phase3.log; }
while ! grep -q "phase2 done" $D/phase2.log 2>/dev/null; do sleep 60; done
mkdir -p $R $D/fixtures
HELD1=$(ls -d $D/data/gen-a-held/* | head -1)
OLDHELD1=$(readlink -f $(ls -d /root/deploytmp/mcts-data/distill/held/* | head -1))
for n in warm-v3 scratch-v3 warm-v2c; do
  [ -d $D/fixtures/$n ] || $PY $T/features_v3/make_fixtures.py $D/nets/$n/weights.t4w $HELD1 $D/fixtures/$n 200 >> $D/phase3.log 2>&1
done
[ -d $D/fixtures/d1-v2 ] || $PY $T/features_v3/make_fixtures.py /root/deploytmp/mcts-data/distill/net-d1/weights.t4w $OLDHELD1 $D/fixtures/d1-v2 200 >> $D/phase3.log 2>&1
for n in d1-v2 warm-v3 scratch-v3; do
  $B/mcts_net_bench --weights $D/fixtures/$n/weights.t4w --inputs $D/fixtures/$n/inputs --reps 50 > $D/netbench-$n.txt 2>&1
done
log "fixtures and net bench done"
bench() { # name sims tag
  local name=$1 sims=$2 tag=$3
  [ -f $R/$name-$tag.done ] && return
  $PY - "$name" "$tag" "$D/nets/$name/weights.t4w" "$sims" <<'E'
import json, sys
name, tag, net, sims = sys.argv[1:5]
spec = f"mcts:net={net},sims={sims},m=8,gumbel=0"
with open(f"/root/deploytmp/features-v3/tables-{name}-{tag}.jsonl", "w") as f:
    for i in range(960):
        p = (i // 24) % 4
        seats = ["rule"] * 4
        seats[p] = spec
        f.write(json.dumps({"id": f"{name}-{tag}-{i}", "seed": 1000000 + i, "place": p, "seats": seats, "players": ["x"] * 4}) + "\n")
E
  $B/mcts_tables --tables $D/tables-$name-$tag.jsonl --out $R/$name-$tag.jsonl --workers ${BENCH_WORKERS:-8} --bot-version 7 2> $D/bench-$name-$tag.log
  touch $R/$name-$tag.done; log "bench $name-$tag done"
}
bench warm-v3 64/16 d64
bench warm-v3 256/64 d256
bench scratch-v3 64/16 d64
bench scratch-v3 256/64 d256
bench warm-v2c 64/16 d64
$PY $T/features_v3/analyze_f.py warm-v3 scratch-v3 warm-v2c > $D/bench-summary.txt 2>&1
log "phase3 done"
