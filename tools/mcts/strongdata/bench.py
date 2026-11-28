#!/usr/bin/env python3
"""docs/MCTS_STRONGDATA.md step 3b: benches of one net with the frozen binary (bin/mcts_tables, own-seat split ON = default).

    bench.py NAME WEIGHTS KIND [--n N] [--workers 4]
KIND  s2     : the S2 bench of loop5d (seeds 1,000,000+, place (i // 24) % 4, one net seat at sims=64/16 gumbel=0 lead=product hgate=1 reach=1
               against 3 rule bots v9, --rule-leadership-multi, Support trades off, te cards, reach cache); n 960 (screen) or 2,000
      prior  : the same tables with the net seat at sims=1/1 (prior only: the search cannot overrule the policy prior), n 480
      h2h    : 2 seats NAME + 2 seats W5f (both 64/16, own split on), seeds 1,100,000+, seat pattern rotating over the 6 pairings, n 960
Resumable by table id (the binary skips finished ids). Output /root/deploytmp/strongdata-target/bench/<KIND>-<NAME>.jsonl
"""
import argparse, json, os, subprocess

O = "/root/deploytmp/strongdata-target"; BIN = f"{O}/bin/mcts_tables"; W5F = "/root/deploytmp/reach/nets/reach-w5f/weights.t4w"
ap = argparse.ArgumentParser(); ap.add_argument("name"); ap.add_argument("net"); ap.add_argument("kind", choices=["s2", "prior", "h2h"])
ap.add_argument("--n", type=int, default=None); ap.add_argument("--workers", default="4")
a = ap.parse_args()
n = a.n or {"s2": 960, "prior": 480, "h2h": 960}[a.kind]
os.makedirs(f"{O}/bench", exist_ok=True)
tag = f"{a.kind}{n}-{a.name}"; tb = f"{O}/bench/{tag}.tables.jsonl"; res = f"{O}/bench/{tag}.jsonl"
seat = lambda net, sims: f"mcts:net={net},sims={sims},m=8,gumbel=0,lead=product,hgate=1,reach=1"
rows = []
PAIRS = [(0, 1), (2, 3), (0, 2), (1, 3), (0, 3), (1, 2)]
for i in range(n):
    if a.kind == "h2h":
        mine = PAIRS[i % 6]; seats = [seat(a.net if s in mine else W5F, "64/16") for s in range(4)]
        rows.append({"id": f"{tag}-{i}", "seed": 1100000 + i, "place": mine[0], "seats": seats, "players": ["x"] * 4, "group": "a", "mine": list(mine)})
    else:
        p = (i // 24) % 4; seats = ["rule"] * 4; seats[p] = seat(a.net, "64/16" if a.kind == "s2" else "1/1")
        rows.append({"id": f"{tag}-{i}", "seed": 1000000 + i, "place": p, "seats": seats, "players": ["x"] * 4, "group": "a", "mine": [p]})
open(tb, "w").writelines(json.dumps(r) + "\n" for r in rows)
rc = subprocess.run(["nice", "-n", "10", BIN, "--tables", tb, "--out", res, "--workers", a.workers, "--bot-version", "9", "--no-support-trade",
                     "--game-timeout", "1200", "--max-decisions", "15000", "--rule-leadership-multi"],
                    env=dict(os.environ, TI4_MCTS_CARD_SET="te", TI4_REACH_CACHE="1"), stderr=open(res + ".log", "a")).returncode
open(f"{O}/bench/{tag}.done", "w").write(str(rc))
