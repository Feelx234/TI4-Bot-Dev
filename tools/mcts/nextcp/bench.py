#!/usr/bin/env python3
"""docs/MCTS_NEXT_CHECKPOINT.md: benches of one net, one net seat vs three rule bots v10 (S2 flags), one frozen binary.

    bench.py NAME WEIGHTS KIND SEEDSET N [--workers 3]
KIND     s2 (net seat sims=64/16) | prior (sims=1/1: the prior alone)
SEEDSET  1m: seeds 1,000,000 + i (the S2 / prior-only seeds) | 2m: seeds 2,000,000 + i (the firming lane's fresh set)
Place (i // 24) % 4; seat `mcts:net=W,sims=..,m=8,gumbel=0,lead=product,hgate=1,reach=1` (own-seat split = the binary's default, on).
Binary = the firming lane's bin_tables (sha1 ce79344c), copied to nextcp-target/bin/mcts_tables; flags of its run_arm.sh: --bot-version 10
--no-support-trade --rule-leadership-multi --game-timeout 7200 --max-decisions 15000, TI4_MCTS_CARD_SET=te TI4_REACH_CACHE=1 TI4_MCTS_SPEED=1.
So W5f 64/16 on 2m 0-959 is the lane's stored normal-search-budget-64-16 (same tables, binary, flags).
Output bench/<KIND>-<SEEDSET>-<NAME>.jsonl; resumable / extendable (the binary skips finished table ids).
"""
import argparse, json, os, subprocess

O = os.environ.get("BENCH_ROOT", "/root/deploytmp/nextcp-target"); BIN = os.environ.get("BENCH_BIN", f"{O}/bin/mcts_tables")   # overrides: docs/MCTS_SCRATCH_LEARNING_CURVE.md
ap = argparse.ArgumentParser(); ap.add_argument("name"); ap.add_argument("net"); ap.add_argument("kind", choices=["s2", "prior"])
ap.add_argument("seedset", choices=["1m", "2m"]); ap.add_argument("n", type=int); ap.add_argument("--workers", default="3")
a = ap.parse_args()
assert os.path.exists(a.net), a.net
os.makedirs(f"{O}/bench", exist_ok=True)
tag = f"{a.kind}-{a.seedset}-{a.name}"; tb = f"{O}/bench/{tag}.tables.jsonl"; res = f"{O}/bench/{tag}.jsonl"
base = 1_000_000 if a.seedset == "1m" else 2_000_000; sims = "64/16" if a.kind == "s2" else "1/1"
rows = []
for i in range(a.n):
    p = (i // 24) % 4; seats = ["rule"] * 4
    seats[p] = f"mcts:net={a.net},sims={sims},m=8,gumbel=0,lead=product,hgate=1,reach=1"
    rows.append({"id": f"{tag}-{i}", "seed": base + i, "place": p, "seats": seats, "players": ["x"] * 4, "group": "a", "mine": [p]})
open(tb, "w").writelines(json.dumps(r) + "\n" for r in rows)
open(f"{O}/bench/done.log", "a").write(f"START {tag} n={a.n} {open('/proc/loadavg').read().split()[:3]}\n")
rc = subprocess.run(["nice", "-n", "10", BIN, "--tables", tb, "--out", res, "--workers", a.workers, "--bot-version", "10", "--no-support-trade",
                     "--rule-leadership-multi", "--game-timeout", "7200", "--max-decisions", "15000"],
                    env=dict(os.environ, TI4_MCTS_CARD_SET="te", TI4_REACH_CACHE="1", TI4_MCTS_SPEED="1"), stderr=open(res + ".log", "a")).returncode
open(f"{O}/bench/done.log", "a").write(f"DONE {tag} n={a.n} rc={rc} {open('/proc/loadavg').read().split()[:3]}\n")
