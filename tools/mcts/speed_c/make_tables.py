#!/usr/bin/env python3
"""make_tables.py OUT.jsonl SPEC N [START=0] [NAME=sc]: the b960 bench tables (seeds 1,000,000 + i, place (i/24)%4, the net seat SPEC vs 3 rule bots)
for i in START..START+N. SPEC may use {NET} for the ck9 weights."""
import json, sys
NET = "/root/deploytmp/diversity/nets/ck9/weights.t4w"
out, spec, n = sys.argv[1], sys.argv[2].replace("{NET}", NET), int(sys.argv[3])
start = int(sys.argv[4]) if len(sys.argv) > 4 else 0
name = sys.argv[5] if len(sys.argv) > 5 else "sc"
with open(out, "w") as f:
    for i in range(start, start + n):
        p = (i // 24) % 4; seats = ["rule"] * 4; seats[p] = spec
        f.write(json.dumps({"id": f"{name}-{i}", "seed": 1000000 + i, "place": p, "seats": seats, "players": ["x"] * 4, "group": "a", "mine": [p]}) + "\n")
