#!/usr/bin/env python3
"""Paired (by seed) difference of the rule bots' VP per round, final VP and game length against REF. usage: rbpaired.py REF ARM [ARM ...]"""
import json, math, sys

O = "/root/deploytmp/rbv10"


def load(tag):
    parts = ["ref-480", "ref-480-480"] if tag == "ref-960" else [tag]
    out = {}
    for p in parts:
        for line in open(f"{O}/{p}.jsonl"):
            g = json.loads(line)
            if g.get("finished") and not g.get("error"):
                rb = [v for i, v in enumerate(g["vp"]) if i != g["place"]]
                out[g["seed"]] = (sum(rb) / 3 / g["round"], sum(rb) / 3, g["round"])
    return out


def stat(d):
    m = sum(d) / len(d)
    return m, math.sqrt(sum((x - m) ** 2 for x in d) / (len(d) - 1) / len(d))


ref = load(sys.argv[1])
for tag in sys.argv[2:]:
    arm = load(tag)
    seeds = sorted(set(ref) & set(arm))
    cols = []
    for k, name in enumerate(("RB VP/round", "RB VP", "rounds")):
        m, se = stat([arm[s][k] - ref[s][k] for s in seeds])
        cols.append(f"{name} {m:+.3f} +- {se:.3f}")
    print(f"{tag} (pairs {len(seeds)}): " + ", ".join(cols))
