#!/usr/bin/env python3
"""ratio.py BIGROW SMALLROW: mean seconds per game of the big row / of the small row (rounded to 2 places, at least 1)."""
import json, sys
def secs(row):
    L = [json.loads(l) for l in open(f"/root/deploytmp/distill/results/{row}.jsonl")]
    L = [r for r in L if "z" in r and not r.get("error")]
    return sum(r["seconds"] for r in L) / len(L)
print(round(max(1.0, secs(sys.argv[1]) / secs(sys.argv[2])), 2))
