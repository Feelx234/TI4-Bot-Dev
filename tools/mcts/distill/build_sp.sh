#!/bin/bash
cd /root/TI4-Bot-Dev/.claude/worktrees/agent-ab0adf5d94e573057
export CARGO_INCREMENTAL=0 RUSTFLAGS="-C target-cpu=x86-64-v3"
nice -n 19 cargo build --release -p ti4-mcts --bin mcts_selfplay 2>&1 | grep -E "^error|Finished" -A8
cp target/release/mcts_selfplay /root/deploytmp/distill/bin/mcts_selfplay_r
