#!/usr/bin/env bash
# Build the MCTS research binaries (search, evaluation, dataset, net bench) for this server's CPU:
# `-C target-cpu=x86-64-v3` (AVX2 + FMA; the forward pass of ti4-mcts-net then uses 16-wide tiles and fused
# multiply-adds, docs/MCTS_DATA2_RESUME.md). The flag is given ONLY here, through RUSTFLAGS, into a separate
# target directory: it is not in Cargo.toml, not in .cargo/config.toml, so the production server, the wasm
# and every other build stay baseline x86-64 (`ti4_mcts_net::simd()` reports "baseline" there).
#
#   tools/mcts/build_bins.sh [OUT_DIR]      default OUT_DIR: /root/deploytmp/mcts-data/bin-v3
#
# Env: CARGO_TARGET_DIR (default /root/deploytmp/mcts-v3-target), JOBS (default 3).
# The binaries refuse nothing at run time: run them only on a CPU with AVX2 + FMA (any x86-64-v3 machine).
# The net fuses multiply-adds by default here (TI4_NET_FMA=0: the separate numerics of a baseline build; docs/MCTS_SPEED_FMA.md).
set -euo pipefail
cd "$(dirname "$0")/../.."
out=${1:-/root/deploytmp/mcts-data/bin-v3}
export CARGO_TARGET_DIR=${CARGO_TARGET_DIR:-/root/deploytmp/mcts-v3-target}
export CARGO_INCREMENTAL=0
export RUSTFLAGS="-C target-cpu=x86-64-v3"
if ! grep -q -w avx2 /proc/cpuinfo || ! grep -q -w fma /proc/cpuinfo; then
    echo "this CPU lacks AVX2/FMA: x86-64-v3 binaries would not run here" >&2
    exit 1
fi
# Only the research crates' binaries (never a -p of a production crate here).
bins=(mcts_dataset mcts_eval mcts_encode_bench mcts_net_bench mcts_bench mcts_ab mcts_selfplay mcts_tables)
nice -n 10 cargo build -q --profile gate -j "${JOBS:-3}" \
    -p ti4-mcts-lab --bin mcts_dataset --bin mcts_eval --bin mcts_encode_bench \
    -p ti4-mcts-net --bin mcts_net_bench \
    -p ti4-mcts --bin mcts_bench --bin mcts_ab --bin mcts_selfplay --bin mcts_tables
mkdir -p "$out"
for b in "${bins[@]}"; do
    cp "$CARGO_TARGET_DIR/gate/$b" "$out/$b"
done
echo "built with $RUSTFLAGS into $out: ${bins[*]}"
