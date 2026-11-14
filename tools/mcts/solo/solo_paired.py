#!/usr/bin/env python3
"""Paired comparison on the same seeds: solo_paired.py OLD.jsonl NEW.jsonl. t_win (censored at 12), difference NEW - OLD (negative = faster), SE,
P(improve) = normal-theory probability that the true difference is below 0, shares won by t<=6.0/6.5/7.0, win-phase mix, VP per round."""
import json, sys, math, statistics as st
from solo_report import load, stats, CAP

def tmap(path):
    out = {}
    for g in load(path).values():
        if g.get("error"): continue
        w = g.get("win"); a = g["place"]
        out[g["seed"]] = w["t"] if g.get("finished") and w and w["seat"] == a else CAP
    return out

a, b = tmap(sys.argv[1]), tmap(sys.argv[2])
seeds = sorted(set(a) & set(b))
d = [b[s] - a[s] for s in seeds]
m, sd = st.mean(d), st.stdev(d); se = sd / len(d) ** .5
p = 0.5 * (1 + math.erf((-m / se) / 2 ** .5))
print(f"n={len(d)} paired seeds: old {st.mean(a[s] for s in seeds):.3f}  new {st.mean(b[s] for s in seeds):.3f}  diff {m:+.3f} (SE {se:.3f}, SD {sd:.2f})  P(new faster) = {p:.3f}")
for name, path in (("old", sys.argv[1]), ("new", sys.argv[2])):
    s = stats(load(path))
    print(f"  {name}: mean {s['mean']:.2f} quartiles {s['q1']:.2f}/{s['med']:.2f}/{s['q3']:.2f}  by6 {s['by6']:.2f} by6.5 {s['by65']:.2f} by7 {s['by7']:.2f}  win phase {s['phase']}  acts {s['acts']:.1f}  VP/round {[round(v,1) for v in list(s['vp'].values())[:8]]}")
