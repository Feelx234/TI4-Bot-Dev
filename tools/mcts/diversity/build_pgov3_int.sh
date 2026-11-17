#!/bin/bash
# PGO + x86-64-v3 build of mcts_tables (+ replay_extract) from this tree (core-mcts-speed-int-1, docs/MCTS_SPEED_INT.md): the recipe of tools/mcts/diversity/build_pgov3.sh,
# with a fresh profile of the merged search (same 6 training tables), nice 10, -j4. Result: /root/deploytmp/diversity/bin-int/
W=$(cd "$(dirname "$0")/../../.." && pwd); F=/root/deploytmp/speedint/pgo; T=/root/deploytmp/speedint-target
PT=/root/deploytmp/llvmtools/llvm-tools-1.94.1-x86_64-unknown-linux-gnu/llvm-tools-preview/lib/rustlib/x86_64-unknown-linux-gnu/bin
cd $W; mkdir -p $F; : > $F/build.log
b() { n=$1; shift; env CARGO_TARGET_DIR=$T/pgo-$n CARGO_INCREMENTAL=0 "$@" nice -n 10 cargo build --release -j4 -p ti4-mcts --bin mcts_tables --bin replay_extract >> $F/build.log 2>&1 && cp $T/pgo-$n/release/mcts_tables $F/bin-$n && cp $T/pgo-$n/release/replay_extract $F/rx-$n; }
rm -rf $F/pgo-raw; mkdir -p $F/pgo-raw
b pgogen RUSTFLAGS="-C target-cpu=x86-64-v3 -C profile-generate=$F/pgo-raw" || { echo GENFAIL >> $F/build.log; exit 1; }
TI4_REACH_CACHE=1 TI4_MCTS_CARD_SET=te nice -n 10 $F/bin-pgogen --tables /root/deploytmp/diversity/pgo/train.jsonl --out $F/train-out.jsonl --workers 2 --bot-version 9 --no-support-trade --rule-leadership-multi > $F/train.log 2>&1
$PT/llvm-profdata merge -o $F/merged.profdata $F/pgo-raw && echo merged >> $F/build.log
b pgov3 RUSTFLAGS="-C target-cpu=x86-64-v3 -C profile-use=$F/merged.profdata" || { echo USEFAIL >> $F/build.log; exit 1; }
mkdir -p /root/deploytmp/diversity/bin-int
cp $F/bin-pgov3 /root/deploytmp/diversity/bin-int/mcts_tables; cp $F/rx-pgov3 /root/deploytmp/diversity/bin-int/replay_extract
echo PGOV3DONE >> $F/build.log
