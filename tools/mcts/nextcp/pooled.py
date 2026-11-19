#!/usr/bin/env python3
"""docs/MCTS_NEXT_CHECKPOINT.md: S2 paired differences vs W5f pooled over both seed sets (1m 0..N1-1 and 2m 0..959).

    pooled.py N1 ARM...
"""
import sys
from summarize import KEYS, PCT, load, ms

n1 = int(sys.argv[1])
ref = {("1m", s): v for s, v in load("s2", "1m", n1, "W5f").items()} | {("2m", s): v for s, v in load("s2", "2m", 960, "W5f").items()}
print("| arm - W5f (pooled) | seeds | " + " | ".join(KEYS) + " |\n|" + "---|" * (len(KEYS) + 2))
for arm in sys.argv[2:]:
    d = {("1m", s): v for s, v in load("s2", "1m", n1, arm).items()} | {("2m", s): v for s, v in load("s2", "2m", 960, arm).items()}
    common = sorted(set(d) & set(ref)); cells = []
    for k in KEYS:
        f = 100 if k in PCT else 1; m, se = ms([(d[s][k] - ref[s][k]) * f for s in common]); cells.append(f"{m:+.2f} +- {se:.2f}")
    print(f"| {arm} | {len(common)} | " + " | ".join(cells) + " |")
