#!/bin/bash
# PGO + x86-64-v3 build of mcts_tables and mcts_reanalyse from this tree: the recipe of tools/mcts/diversity/build_pgov3_int.sh (the
# generator's binaries, e.g. /root/deploytmp/diversity/bin-speed), with mcts_reanalyse added. nice 10, -j4. Profile: the same 6 training
# tables, rule bot v10. Result: $OUT/{mcts_tables,mcts_reanalyse}. docs/MCTS_GENERATION_TEACHER_KNOBS.md.
W=$(cd "$(dirname "$0")/../../.." && pwd)
G=/root/deploytmp/generation-improvement
F=${F:-$G/pgo}; T=${T:-$G/target}; OUT=${OUT:-$G/bin}; RB=${RB:-10}
PT=/root/deploytmp/llvmtools/llvm-tools-1.94.1-x86_64-unknown-linux-gnu/llvm-tools-preview/lib/rustlib/x86_64-unknown-linux-gnu/bin
cd $W; mkdir -p $F; : > $F/build.log
b() { n=$1; shift; env CARGO_TARGET_DIR=$T/pgo-$n CARGO_INCREMENTAL=0 "$@" nice -n 10 cargo build --release -j4 -p ti4-mcts --bin mcts_tables --bin mcts_reanalyse >> $F/build.log 2>&1 && cp $T/pgo-$n/release/mcts_tables $F/bin-$n && cp $T/pgo-$n/release/mcts_reanalyse $F/ra-$n; }
rm -rf $F/pgo-raw $F/train-out.jsonl; mkdir -p $F/pgo-raw
b pgogen RUSTFLAGS="-C target-cpu=x86-64-v3 -C profile-generate=$F/pgo-raw" || { echo GENFAIL >> $F/build.log; exit 1; }
rm -rf $T/pgo-pgogen
TI4_REACH_CACHE=1 TI4_MCTS_CARD_SET=te nice -n 10 $F/bin-pgogen --tables /root/deploytmp/diversity/pgo/train.jsonl --out $F/train-out.jsonl --workers 2 --bot-version $RB --no-support-trade --rule-leadership-multi > $F/train.log 2>&1
$PT/llvm-profdata merge -o $F/merged.profdata $F/pgo-raw && echo merged >> $F/build.log
b pgov3 RUSTFLAGS="-C target-cpu=x86-64-v3 -C profile-use=$F/merged.profdata" || { echo USEFAIL >> $F/build.log; exit 1; }
mkdir -p $OUT
cp $F/bin-pgov3 $OUT/mcts_tables; cp $F/ra-pgov3 $OUT/mcts_reanalyse
echo PGOV3DONE >> $F/build.log
