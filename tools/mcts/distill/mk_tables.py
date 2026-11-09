#!/usr/bin/env python3
"""mk_tables.py ROW NET SIMS: 960 tables (seeds 1,000,000+, places as the scaling rows), the net at 64/16-style SIMS, m 8, gumbel 0, three rule bots."""
import json, sys
row, net, sims = sys.argv[1:4]
spec = f"mcts:net={net},sims={sims},m=8,gumbel=0"
with open(f"/root/deploytmp/distill/tables-{row}.jsonl", "w") as f:
    for i in range(960):
        p = (i // 24) % 4
        seats = ["rule"] * 4
        seats[p] = spec
        f.write(json.dumps({"id": f"{row}-{i}", "seed": 1000000 + i, "place": p, "seats": seats, "players": ["x"] * 4}) + "\n")
