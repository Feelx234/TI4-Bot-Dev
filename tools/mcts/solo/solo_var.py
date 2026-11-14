#!/usr/bin/env python3
"""Variance decomposition of the time to victory: solo_var.py VA.jsonl VB.jsonl PA.jsonl.
VA: fixed game seeds (groups), the dummy key varies; VB: fixed dummy key, the game (engine) seed varies; PA: both vary (default keying)."""
import json, sys, statistics as st
from collections import defaultdict
CAP = 12.0
def ts(path, key=None):
    out = defaultdict(list)
    for l in open(path):
        g = json.loads(l)
        if g.get("error"): continue
        w = g.get("win"); a = g["place"]
        t = w["t"] if g.get("finished") and w and w["seat"] == a else CAP
        out[g["seed"] if key else 0].append(t)
    return out
va = ts(sys.argv[1], True); vb = ts(sys.argv[2]); pa = ts(sys.argv[3])
within = [st.pvariance(v) * len(v) / (len(v) - 1) for v in va.values() if len(v) > 1]
sd_a = st.mean(within) ** .5
sd_b = st.stdev(vb[0]); sd_c = st.stdev(pa[0])
print(f"(a) dummy randomness only (engine seed fixed, {len(va)} seeds x {len(next(iter(va.values())))} dummy keys): SD {sd_a:.3f}; group means {[round(st.mean(v),2) for v in va.values()]}")
print(f"(b) engine randomness only (dummy key fixed, {len(vb[0])} game seeds): SD {sd_b:.3f}")
print(f"(c) both ({len(pa[0])} games): SD {sd_c:.3f}")
print(f"variance shares: dummy {sd_a**2:.3f}, engine {sd_b**2:.3f}, both {sd_c**2:.3f}; (a)+(b) = {sd_a**2 + sd_b**2:.3f}")
for n, sd in (("a", sd_a), ("b", sd_b), ("c", sd_c)):
    print(f"games for SE 0.1 in ({n}): {sd**2/0.01:.0f}")
