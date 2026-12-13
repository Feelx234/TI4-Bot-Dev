#!/usr/bin/env python3
"""mk_h2h.py OUT.jsonl NAME NET.t4w [N=3840] [REF=W5f weights]: prior-only head to head (docs/MCTS_BUDGET_TARGETS.md): two seats of the net and two seats of
the reference net W5f at one table, all as 1-simulation seats (sims=1/1, gumbel 0, m 8, hgate/reach), te cards, fresh seeds 7,800,000+i. The net sits at places
(i%2, i%2+2). Win share of the two net seats together: 50 % = equal strength. Compare with h2h_stat.py."""
import json, sys

out, name, net = sys.argv[1:4]
n = int(sys.argv[4]) if len(sys.argv) > 4 else 3840
ref = sys.argv[5] if len(sys.argv) > 5 else "/root/deploytmp/reach/nets/reach-w5f/weights.t4w"
spec = lambda w: f"mcts:net={w},sims=1/1,m=8,gumbel=0,lead=product,hgate=1,reach=1"
rows = []
for i in range(n):
    p = i % 2
    seats = [spec(ref)] * 4
    for q in (p, p + 2):
        seats[q] = spec(net)
    rows.append({"id": f"h2h-{name}-{i}", "seed": 7800000 + i, "place": p, "seats": seats, "players": ["x"] * 4, "group": "a", "mine": [p, p + 2]})
open(out, "w").writelines(json.dumps(r) + "\n" for r in rows)
