#!/usr/bin/env python3
"""Identity check of a rebuilt binary against stored bench lines, and the counted vs inferred re-hit share of the fake searches.
usage: ident_check.py NEW.jsonl REF.jsonl   (lines compared on every field but seconds, cpu_s, fakeopp and speed)"""
import json, sys

ref = {}
for l in open(sys.argv[2]):
    r = json.loads(l)
    ref[r["id"]] = r


def strip(x):
    return {k: v for k, v in x.items() if k not in ("seconds", "cpu_s", "fakeopp", "speed")}


n = same = 0
rh = sims = lv = 0.0
for l in open(sys.argv[1]):
    r = json.loads(l)
    n += 1
    same += strip(r) == strip(ref[r["id"]])
    for f in r.get("fakeopp") or []:
        if f:
            rh += f.get("rehits_per_search", 0) * f["searches"]
            sims += f["sims_per_search"] * f["searches"]
            lv += f["leaves"]
print(f"{n} lines, {same} identical")
if sims:
    print(f"re-hit share counted {rh / sims:.3f}, inferred 1 - leaves/sims {1 - lv / sims:.3f}")
