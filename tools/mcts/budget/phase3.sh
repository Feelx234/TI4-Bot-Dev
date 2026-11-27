#!/bin/bash
# phase3.sh: what phase2.sh did not get to after the head-to-head surprise (2x-N far below W5f): h2h of the remaining arm, h2h of training-seed replicates, then the deep reference.
# cap of 2048 nodes makes every budget above ~2048 sims the same search, see the doc), and the large prior-only benches (rule bots, head to head vs W5f).
set -u
T=$(dirname "$(readlink -f "$0")"); B=/root/deploytmp/budget-targets; P=/root/mcts-venv/bin/python; PY=/root/deploytmp/reanalyse/py; W=/root/deploytmp/reach/nets/reach-w5f/weights.t4w
WT=$(readlink -f $T/../../..)
log() { echo "$(TZ=Europe/Berlin date +%m-%d\ %H:%M) $*" >> $B/pipeline.log; }
stage() { local n=$1; shift; [ -f $B/done/$n ] && return 0; log "start $n"; "$@"; local rc=$?; [ $rc -eq 0 ] && touch $B/done/$n; log "end $n rc=$rc"; return $rc; }
ARMS="1x-N 2x-N 4x-N 1x-2N 1x-4N"
heldrows() { # TAG names...
  local tag=$1; shift; local specs=("$W:W5f"); for n in "$@"; do specs+=("$B/nets/$n/weights.t4w:$n"); done
  TI4_PY=$PY TI4_FEATURE_VERSION=5 THREADS=4 nice -n 5 $P $T/held_rows.py $B/eval/rows-$tag.npz $B/data/held-deep $B/gen/H/shards "${specs[@]}" > $B/eval/rows-$tag.out 2>&1; }
replicate() { # SEED
  local s=$1
  for a in $ARMS; do
    local src=$B/gen/1x/shards; [ $a = 2x-N ] && src=$B/gen/2x/shards; [ $a = 4x-N ] && src=$B/gen/4x/shards
    SEED=$s bash $T/train_budget.sh $a-s$s $B/data/train-$a 300000
  done; }
build_nodes() { cd $WT && CARGO_TARGET_DIR=$B/target nice -n 5 cargo build --release -j 4 -p ti4-mcts --features tools --bin mcts_reanalyse > $B/build2.log 2>&1 && cp $B/target/release/mcts_reanalyse $B/mcts_reanalyse_nodes; }
deepref() {
  local b=8192 f=2048
  local spec="mcts:net=$W,sims=$b/$f,m=8,gumbel=1,full=1,lead=product,waste=both,wpen=0.02,wmove=1,hgate=1,reach=1"
  for s in $SALTS; do
    [ -f $B/done/ra-$b-$s ] && continue
    TI4_MAX_NODES=20000 TI4_REACH_CACHE=1 TI4_MCTS_CARD_SET=te nice -n 5 $B/mcts_reanalyse_nodes --answers $B/gen/H/answers.jsonl --shards $B/gen/H/shards --kinds all --workers 4 --bot-version 10 \
      --no-support-trade --tables $B/tab/H.jsonl --spec "$spec" --rows $B/tab/rows.txt --repeats 1 --salt $s --out $B/ra/b$b-s$s --stats $B/ra/b$b-s$s.jsonl > $B/ra/b$b-s$s.out 2> $B/ra/b$b-s$s.log && touch $B/done/ra-$b-$s
  done
  $P $T/analyze_targets.py $B/ra $B/ra/analysis-deep.json 8192 256 512 1024 2048 4096 8192 > $B/ra/analysis-deep.txt 2> $B/ra/analysis-deep.err; }
bench_rule() { # NAME NET
  $P $T/mk_bench.py $B/bench/big-$1.tables.jsonl $1 $2 3840
  TI4_MCTS_CARD_SET=te TI4_REACH_CACHE=1 nice -n 5 /root/deploytmp/diversity/bin-speed/mcts_tables --tables $B/bench/big-$1.tables.jsonl --out $B/bench/big-$1.jsonl --workers 4 \
    --bot-version 10 --no-support-trade --rule-leadership-multi --game-timeout 1200 --max-decisions 15000 2>> $B/bench/big-$1.log; }
bench_h2h() { # NAME NET [N=3840]
  $P $T/mk_h2h.py $B/bench/h2h-$1.tables.jsonl $1 $2 ${3:-3840}
  TI4_MCTS_CARD_SET=te TI4_REACH_CACHE=1 nice -n 5 /root/deploytmp/diversity/bin-speed/mcts_tables --tables $B/bench/h2h-$1.tables.jsonl --out $B/bench/h2h-$1.jsonl --workers 4 \
    --bot-version 10 --no-support-trade --rule-leadership-multi --game-timeout 1200 --max-decisions 15000 2>> $B/bench/h2h-$1.log; }

SALTS="1 2"
ARMS="1x-N 2x-N 4x-N 1x-2N 1x-4N"
while pgrep -f "h2h-1x-2N.tables" > /dev/null; do sleep 10; done
stage bench-h2h-1x-4N bench_h2h 1x-4N $B/nets/1x-4N/weights.t4w
for a in $ARMS; do stage bench-h2h-$a-s1 bench_h2h $a-s1 $B/nets/$a-s1/weights.t4w 1920; done
stage build-nodes build_nodes
stage deepref deepref
for a in 1x-N 2x-N 4x-N; do stage bench-h2h-$a-s2 bench_h2h $a-s2 $B/nets/$a-s2/weights.t4w 1920; done
log "phase3 finished"
