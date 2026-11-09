#!/bin/bash
cd /root/TI4-Bot-Dev/.claude/worktrees/agent-ab0adf5d94e573057
export CARGO_INCREMENTAL=0 RUSTFLAGS="-C target-cpu=x86-64-v3"
TI4_MCTS_FIXTURES=${1} nice -n 19 cargo test --release -p ti4-mcts-net --test parity -- --nocapture 2>&1 | grep -E "max abs|test result|error"
