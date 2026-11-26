#!/bin/bash
# pipeline.sh: the whole budget-targets study (docs/MCTS_BUDGET_TARGETS.md), at most 4 threads at a time, stages are resumable (marker files in $B/done).
# Fresh seeds only: held games 7,600,000+ (30), training games 7,500,000+ (1,000; seed % 20 == 19 skipped), prior-only bench 7,700,000+ (960).
#   H   : 30 held games at 1x (256/64) -> position set of part (a), reference targets (4096/1024 x 4 repeats), held-out set of the nets
#   (a) : the same rows searched at 256/64, 512/128, 1024/256 (4 repeats each, salts 1-4) 2048/512 and 4096/1024 (4 repeats = reference)
#   arms: W5f x2 + 2 rule bots v10, N=250 games at 1x, 2x (512/128), 4x (1024/256); then 750 more games at 1x (equal compute to 4x: 1000 games)
#   nets: warm from W5f, 300k samples, same recipe (train_budget.sh); held CE vs the reference; prior-only 960-seed bench (net seat + 3 rule bots v10)
set -u
T=$(dirname "$(readlink -f "$0")"); B=/root/deploytmp/budget-targets; P=/root/mcts-venv/bin/python; PY=/root/deploytmp/reanalyse/py
RA=$B/mcts_reanalyse; W=/root/deploytmp/reach/nets/reach-w5f/weights.t4w
mkdir -p $B/done $B/tab $B/gen $B/data $B/nets $B/ra $B/bench $B/eval
export PYTHONDONTWRITEBYTECODE=1
log() { echo "$(TZ=Europe/Berlin date +%m-%d\ %H:%M) $*" >> $B/pipeline.log; }
stage() { local n=$1; shift; [ -f $B/done/$n ] && return 0; log "start $n"; "$@"; local rc=$?; [ $rc -eq 0 ] && touch $B/done/$n; log "end $n rc=$rc"; return $rc; }

tables() {
  $P $T/mk_tables.py $B/tab/H.jsonl 7600000 30 256/64 H1x
  $P $T/mk_tables.py $B/tab/all1x.jsonl 7500000 1000 256/64 1x
  head -n 250 $B/tab/all1x.jsonl > $B/tab/A1x.jsonl; tail -n 750 $B/tab/all1x.jsonl > $B/tab/X1x.jsonl
  $P $T/mk_tables.py $B/tab/A2x.jsonl 7500000 250 512/128 2x
  $P $T/mk_tables.py $B/tab/A4x.jsonl 7500000 250 1024/256 4x
  for t in H A1x X1x A2x A4x; do $P -c "import json,sys;print(' '.join(str(json.loads(l)['seed']) for l in open('$B/tab/$t.jsonl')))" > $B/tab/$t.seeds; done
  head -c 0 /dev/null
  $P -c "
s=open('$B/tab/A1x.seeds').read().split()+open('$B/tab/X1x.seeds').read().split()[:250]; open('$B/tab/A1x_X250.seeds','w').write(' '.join(s))
s=open('$B/tab/A1x.seeds').read().split()+open('$B/tab/X1x.seeds').read().split(); open('$B/tab/all1x.seeds','w').write(' '.join(s))"
}
genH() { bash $T/play.sh $B/tab/H.jsonl $B/gen/H 4 record; }
reshard() { # SRC SEEDS OUT PREFIX
  TI4_PY=$PY $P $T/../reanalyse/reshard_rl.py --src $1 --seeds $2 --out $3 --prefix ${4:-t}; }
heldorig() { reshard $B/gen/H/shards $B/tab/H.seeds $B/data/held-orig e; }
rowsample() { ROWMULT=2 $P $T/sample_rows.py $B/gen/H/shards $B/tab/rows.txt 30 1 2> $B/tab/rows.summary; }
reanalyse_one() { # BUDGET SALT
  local b=$1 s=$2 f=$((b / 4)); [ $f -lt 1 ] && f=1
  local spec="mcts:net=$W,sims=$b/$f,m=8,gumbel=1,full=1,lead=product,waste=both,wpen=0.02,wmove=1,hgate=1,reach=1"
  [ -f $B/done/ra-$b-$s ] && return 0
  TI4_REACH_CACHE=1 TI4_MCTS_CARD_SET=te nice -n 5 $RA --answers $B/gen/H/answers.jsonl --shards $B/gen/H/shards --kinds all --workers 4 --bot-version 10 \
    --no-support-trade --tables $B/tab/H.jsonl --spec "$spec" --rows $B/tab/rows.txt --repeats 1 --salt $s --out $B/ra/b$b-s$s --stats $B/ra/b$b-s$s.jsonl \
    > $B/ra/b$b-s$s.out 2> $B/ra/b$b-s$s.log && touch $B/done/ra-$b-$s
}
parta() { for b in 256 512 1024 2048 4096; do for s in 1 2 3 4; do reanalyse_one $b $s || return 1; done; done; }
analyse() {
  $P $T/analyze_targets.py $B/ra $B/ra/analysis.json 4096 256 512 1024 2048 4096 > $B/ra/analysis.txt 2> $B/ra/analysis.err
  $P $T/merge_ref.py $B/data/held-deep $B/ra/b4096-s1 $B/ra/b4096-s2 $B/ra/b4096-s3 $B/ra/b4096-s4
}
gen_arm() { # NAME TABLES OUTDIR
  bash $T/play.sh $2 $3 4 record; }
train_arm() { # NAME SEEDS SRC
  stage reshard-$1 reshard $3 $2 $B/data/train-$1 t && stage train-$1 bash $T/train_budget.sh $1 $B/data/train-$1 300000; }
bench_net() { # NAME NET
  local n=$1 net=$2
  $P $T/mk_bench.py $B/bench/$n.tables.jsonl $n $net 960
  TI4_MCTS_CARD_SET=te TI4_REACH_CACHE=1 nice -n 5 /root/deploytmp/diversity/bin-speed/mcts_tables --tables $B/bench/$n.tables.jsonl --out $B/bench/$n.jsonl --workers 4 \
    --bot-version 10 --no-support-trade --rule-leadership-multi --game-timeout 1200 --max-decisions 15000 2>> $B/bench/$n.log
}
heldeval() { # names...
  local specs=("$W:W5f"); for n in "$@"; do specs+=("$B/nets/$n/weights.t4w:$n"); done
  TI4_PY=$PY TI4_FEATURE_VERSION=5 THREADS=4 nice -n 5 $P $T/../reanalyse/held_eval.py $B/eval/held-$(echo "$@" | tr ' ' '+').json $B/data/held-deep $B/data/held-orig "${specs[@]}" \
    > $B/eval/held-$(echo "$@" | tr ' ' '+').out 2>&1
}

stage tables tables
stage genH genH
stage heldorig heldorig
stage rowsample rowsample
stage parta parta
stage analyse analyse
stage gen-1x-N gen_arm 1x $B/tab/A1x.jsonl $B/gen/1x
stage gen-4x-N gen_arm 4x $B/tab/A4x.jsonl $B/gen/4x
stage gen-2x-N gen_arm 2x $B/tab/A2x.jsonl $B/gen/2x
train_arm 1x-N $B/tab/A1x.seeds $B/gen/1x/shards
train_arm 4x-N $B/tab/A4x.seeds $B/gen/4x/shards
train_arm 2x-N $B/tab/A2x.seeds $B/gen/2x/shards
stage heldeval-equal-records heldeval 1x-N 2x-N 4x-N
stage bench-W5f bench_net W5f-baseline $W
for n in 1x-N 2x-N 4x-N; do stage bench-$n bench_net $n $B/nets/$n/weights.t4w; done
stage gen-1x-X gen_arm 1x-X $B/tab/X1x.jsonl $B/gen/1x
train_arm 1x-2N $B/tab/A1x_X250.seeds $B/gen/1x/shards
train_arm 1x-4N $B/tab/all1x.seeds $B/gen/1x/shards
stage heldeval-equal-compute heldeval 1x-N 1x-2N 1x-4N 2x-N 4x-N
for n in 1x-2N 1x-4N; do stage bench-$n bench_net $n $B/nets/$n/weights.t4w; done
log "pipeline finished"
