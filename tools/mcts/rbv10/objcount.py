#!/usr/bin/env python3
"""Public objectives the rule bots scored per game (from the last status entry of the vp_pace lines; scored before that status phase),
and the Mecatol / Imperial facts per arm. usage: objcount.py TAG [TAG ...] (docs/MCTS_RB_V10.md)."""
import gzip, json, os, sys
from collections import Counter

KEYS = ["EngineerAMarvel", "RaiseAFleet", "ErectAMonument", "SwayTheCouncil", "LeadFromTheFront", "DevelopWeaponry", "DiversifyResearch",
        "IntimidateCouncil", "MakeHistory", "PopulateTheOuterRim"]
for tag in sys.argv[1:]:
    c = Counter()
    n = 0
    imp = Counter()
    path = f"/root/deploytmp/rbv10/{tag}.pace.jsonl"
    for line in (open(path) if os.path.exists(path) else gzip.open(path + ".gz", "rt")):
        g = json.loads(line)
        n += 1
        net = g["net"]
        last = g["status"][-1][1] if g["status"] else []
        for s, per in enumerate(last):
            if s != net:
                for o in per[6]:
                    c[o] += 1
        for r, holder, on_mr, played, mr in g["imperial"]:
            if r < 3 or holder is None:
                continue
            side = "net" if holder == net else "rule"
            imp[f"{side} holds Imperial"] += 1
            imp[f"{side} holds Imperial on MR"] += bool(on_mr)
            if mr is not None:
                imp["MR " + ("net" if mr == net else "rule")] += 1
    print(tag, n, " ".join(f"{k}={c[k] / n:.3f}" for k in KEYS))
    print("   rounds 3+ per game:", " ".join(f"{k}={v / n:.2f}" for k, v in sorted(imp.items())))
