#!/bin/bash
# PGO + x86-64-v3 build of mcts_tables (+ replay_extract) from this tree: the recipe of tools/mcts/diversity/build_pgov3.sh, with a fresh
# profile of this tree's search (same 6 training tables), nice 10, -j4.
# Defaults = the int-31 line (speed-int + rule bot v10, docs/MCTS_INT_V10.md): profile trained at rule bot v10, result
# /root/deploytmp/diversity/bin-int2/. The speed-int build of docs/MCTS_SPEED_INT.md was
#   OUT=/root/deploytmp/diversity/bin-int F=/root/deploytmp/speedint/pgo T=/root/deploytmp/speedint-target RB=9 build_pgov3_int.sh
# Never point OUT at the directory of the running generator (bin, bin-int, leaderfix2-bin).
W=$(cd "$(dirname "$0")/../../.." && pwd)
F=${F:-/root/deploytmp/int31/pgo}; T=${T:-/root/deploytmp/int31-target}; OUT=${OUT:-/root/deploytmp/diversity/bin-int2}; RB=${RB:-10}
PT=/root/deploytmp/llvmtools/llvm-tools-1.94.1-x86_64-unknown-linux-gnu/llvm-tools-preview/lib/rustlib/x86_64-unknown-linux-gnu/bin
cd $W; mkdir -p $F; : > $F/build.log
b() { n=$1; shift; env CARGO_TARGET_DIR=$T/pgo-$n CARGO_INCREMENTAL=0 "$@" nice -n 10 cargo build --release -j4 -p ti4-mcts --bin mcts_tables --bin replay_extract >> $F/build.log 2>&1 && cp $T/pgo-$n/release/mcts_tables $F/bin-$n && cp $T/pgo-$n/release/replay_extract $F/rx-$n; }
rm -rf $F/pgo-raw $F/train-out.jsonl; mkdir -p $F/pgo-raw  # (mcts_tables resumes by table id: an old train-out would skip the training games)
b pgogen RUSTFLAGS="-C target-cpu=x86-64-v3 -C profile-generate=$F/pgo-raw" || { echo GENFAIL >> $F/build.log; exit 1; }
TI4_REACH_CACHE=1 TI4_MCTS_CARD_SET=te nice -n 10 $F/bin-pgogen --tables /root/deploytmp/diversity/pgo/train.jsonl --out $F/train-out.jsonl --workers 2 --bot-version $RB --no-support-trade --rule-leadership-multi > $F/train.log 2>&1
$PT/llvm-profdata merge -o $F/merged.profdata $F/pgo-raw && echo merged >> $F/build.log
b pgov3 RUSTFLAGS="-C target-cpu=x86-64-v3 -C profile-use=$F/merged.profdata" || { echo USEFAIL >> $F/build.log; exit 1; }
mkdir -p $OUT
cp $F/bin-pgov3 $OUT/mcts_tables; cp $F/rx-pgov3 $OUT/replay_extract
echo PGOV3DONE >> $F/build.log
