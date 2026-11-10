#!/usr/bin/env python3
"""replay_check.py: do the replayed games equal the originals (same vp / z / round)? Per row: matches / total."""
import glob, json, os
for f in sorted(glob.glob("/root/deploytmp/distill/replay/*.results.jsonl")):
    row = os.path.basename(f)[:-len(".results.jsonl")]
    orig = {}
    for l in open(f"/root/deploytmp/mcts-scaling/results/{row}.jsonl"):
        r = json.loads(l)
        orig[r["id"]] = r
    n = m = 0
    for l in open(f):
        r = json.loads(l)
        o = orig.get(r["id"])
        if not o or "vp" not in r:
            continue
        n += 1
        m += (o["vp"] == r["vp"] and o["z"] == r["z"])
    print(row, f"{m}/{n} identical", "records", sum(json.loads(l).get("records", 0) for l in open(f)))
