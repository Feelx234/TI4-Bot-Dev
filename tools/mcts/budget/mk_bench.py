#!/usr/bin/env python3
"""mk_bench.py OUT.jsonl NAME NET.t4w [N=960]: the prior-only bench (docs/MCTS_BUDGET_TARGETS.md): the net at place (i//24)%4 as a 1-simulation seat
(sims=1/1, gumbel 0, m 8, hgate/reach: the net's prior and value pick, no search to speak of), three rule bots v10, fresh seeds 7,700,000+i, te cards."""
import json, sys

out, name, net = sys.argv[1:4]
n = int(sys.argv[4]) if len(sys.argv) > 4 else 960
rows = []
for i in range(n):
    p = (i // 24) % 4
    seats = ["rule"] * 4
    seats[p] = f"mcts:net={net},sims=1/1,m=8,gumbel=0,lead=product,hgate=1,reach=1"
    rows.append({"id": f"bench-{name}-{i}", "seed": 7700000 + i, "place": p, "seats": seats, "players": ["x"] * 4, "group": "a", "mine": [p]})
open(out, "w").writelines(json.dumps(r) + "\n" for r in rows)
