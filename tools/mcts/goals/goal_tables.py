#!/usr/bin/env python3
"""Tables of the standard goal-bot bench: seeds 1000000.., the tested seat at place (i // 24) % 4 (24 seatings x 4 places over 960 seeds), the
other three seats `rule`.   goal_tables.py OUT.jsonl "SEAT SPEC" N [FIRST_SEED]
Run: mcts_tables --tables OUT.jsonl --out RES.jsonl --workers 1 --no-support-trade --rule-leadership-multi --goal-monitor land_grab"""
import json, sys

out, spec, n = sys.argv[1], sys.argv[2], int(sys.argv[3])
first = int(sys.argv[4]) if len(sys.argv) > 4 else 1000000
with open(out, "w") as f:
    for i in range(n):
        place = (i // 24) % 4
        seats = ["rule"] * 4
        seats[place] = spec
        f.write(json.dumps({"id": f"g-{i}", "seed": first + i, "place": place, "seats": seats, "players": ["x"] * 4}) + "\n")
