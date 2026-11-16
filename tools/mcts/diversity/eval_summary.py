#!/usr/bin/env python3
"""eval_summary.py RESULTS.jsonl -> per group win share (net seat(s)) and mean VP (json line)"""
import json, sys, collections
def split(r):
    """the own-seat split rule (docs/MCTS_OWNSEAT.md) at the net seat(s) `mine`: field `own_split` per seat; lines without it are split off"""
    o = r.get("own_split") or []
    return "split" if any(m < len(o) and o[m] for m in r.get("mine", [])) else "nosplit"
a = collections.defaultdict(lambda: [0, 0.0, 0.0]); lead = set()
for l in open(sys.argv[1]):
    r = json.loads(l)
    if r.get("error") or "z" not in r: continue
    lead.add((bool(r.get("leaders", False)), bool(r.get("heuristics", False)), bool(r.get("sabotage_targets", False)), bool(r.get("takenfix", False)), r.get("rules_version"), split(r)))
    for m in r["mine"]:
        g = a[r["group"]]; g[0] += 1; g[1] += r["z"][m]; g[2] += r["vp"][m]
print(json.dumps({"leaders_heuristics": sorted(lead), **{g: {"n": n, "win": round(100 * z / n, 1), "vp": round(vp / n, 2), "games": n // (2 if g == "d" else 1)} for g, (n, z, vp) in sorted(a.items())}}))
