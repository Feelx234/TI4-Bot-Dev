#!/usr/bin/env python3
"""Solo tables: make_solo.py OUT.jsonl NAME N ACTUAL_SPEC DUMMY_SPEC [SEED0=8000000] [ACTUAL2_SPEC PLACE2OFFSET]

N paired seeds SEED0+i; seed % 24 rotates the four factions over the places (24 seatings), the actual seat's place is (i // 24) % 4, so 96
games cover every (seating, place) once. With ACTUAL2_SPEC (phase 3): a second actual seat sits OPPOSITE the first (place + 2) and the two
dummies on the other two places (`opp` in the line says where)."""
import json, os, sys

# One cell (the first stage): SOLO_STEP=24 SOLO_PLACE=0 -> seeds SEED0 + 24 i (the same seating every game: seed % 24 fixes who sits where) and the actual
# seat at place 0 (with SEED0 % 24 == 0: Sol at place 0, Letnev, Xxcha, Jol-Nar after it). SOLO_DSEED=N fixes the dummies' key (variance experiments).
STEP = int(os.environ.get("SOLO_STEP", "1")); FIX = os.environ.get("SOLO_PLACE")

out, name, n, actual, dummy = sys.argv[1], sys.argv[2], int(sys.argv[3]), sys.argv[4], sys.argv[5]
seed0 = int(sys.argv[6]) if len(sys.argv) > 6 else 8000000
actual2 = sys.argv[7] if len(sys.argv) > 7 else None
with open(out, "w") as f:
    for i in range(n):
        p = int(FIX) if FIX is not None else (i // 24) % 4
        seats = [dummy] * 4
        seats[p] = actual
        if actual2:
            seats[(p + 2) % 4] = actual2
        f.write(json.dumps({"id": f"{name}-{i}", "seed": seed0 + STEP * i, "place": p, "seats": seats, "players": ["x"] * 4}) + "\n")
