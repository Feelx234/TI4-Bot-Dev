#!/usr/bin/env python3
"""mk_tables.py OUT.jsonl SEED0 N BUDGET [TAG]

Tables of the budget study (docs/MCTS_BUDGET_TARGETS.md): two W5f seats (places p and p+2, p alternates) + two rule bots (v10), fresh seeds SEED0..
(seed % 20 == 19 skipped, so every game lands in the training split of reshard_v5.py). BUDGET is FULL/FAST sims (the generator's plain seat key:
gumbel=1, full=0.25, waste=both, hgate/reach) or the word 'prior' for the 1-simulation bench seat (gumbel=0, no recording). Same seeds, places and
seat keys across budgets, so the arms differ in the search budget only.
"""
import json, sys

W = "/root/deploytmp/reach/nets/reach-w5f/weights.t4w"
out, s0, n, bud = sys.argv[1], int(sys.argv[2]), int(sys.argv[3]), sys.argv[4]
tag = sys.argv[5] if len(sys.argv) > 5 else bud.replace("/", "_")
base = f"mcts:net={W},m=8,lead=product,waste=both,wpen=0.02,wmove=1,hgate=1,reach=1"
spec = f"{base},sims=1/1,gumbel=0" if bud == "prior" else f"{base},sims={bud},gumbel=1,full=0.25"
rows = []
s = s0
while len(rows) < n:
    if s % 20 != 19:
        p = len(rows) % 2
        seats = ["rule"] * 4
        for q in (p, p + 2):
            seats[q] = spec
        rows.append({"id": f"bt-{tag}-{s}", "seed": s, "place": p, "seats": seats, "players": ["x"] * 4, "group": "a", "mine": [p, p + 2]})
    s += 1
open(out, "w").writelines(json.dumps(r) + "\n" for r in rows)
