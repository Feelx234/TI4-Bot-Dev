#!/bin/bash
# PGO + x86-64-v3 build of mcts_tables from this tree (speed lane C's recipe, tools/mcts/speed_c/build_pgov3.sh adapted to core-mcts-diversity-1; no core pinning).
# usage: build_pgov3.sh      result: /root/deploytmp/diversity/pgo/bin-pgov3 ; progress in /root/deploytmp/diversity/pgo/build.log
W=/root/TI4-Bot-Dev/.claude/worktrees/diversity-1; F=/root/deploytmp/diversity/pgo
PT=/root/deploytmp/llvmtools/llvm-tools-1.94.1-x86_64-unknown-linux-gnu/llvm-tools-preview/lib/rustlib/x86_64-unknown-linux-gnu/bin
cd $W; mkdir -p $F
b() { n=$1; shift; env CARGO_TARGET_DIR=$F/t-$n CARGO_INCREMENTAL=0 "$@" nice -n 5 cargo build --release -j2 -p ti4-mcts --bin mcts_tables --bin replay_extract >> $F/build.log 2>&1 && cp $F/t-$n/release/mcts_tables $F/bin-$n && cp $F/t-$n/release/replay_extract $F/rx-$n; }
rm -rf $F/pgo-raw; mkdir -p $F/pgo-raw
b pgogen RUSTFLAGS="-C target-cpu=x86-64-v3 -C profile-generate=$F/pgo-raw"
rm -f $F/train-out.jsonl
TI4_REACH_CACHE=1 TI4_MCTS_CARD_SET=te nice -n 5 $F/bin-pgogen --tables $F/train.jsonl --out $F/train-out.jsonl --workers 2 --bot-version 9 --no-support-trade --rule-leadership-multi > $F/train.log 2>&1
$PT/llvm-profdata merge -o $F/merged.profdata $F/pgo-raw && echo merged >> $F/build.log
b pgov3 RUSTFLAGS="-C target-cpu=x86-64-v3 -C profile-use=$F/merged.profdata"
rm -rf $F/t-pgogen
echo PGOV3DONE >> $F/build.log
