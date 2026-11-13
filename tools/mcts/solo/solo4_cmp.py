#!/usr/bin/env python3
"""Paired 4-player comparison over several result files: solo4_cmp.py "base1.jsonl,base2.jsonl" "new1.jsonl,new2.jsonl" [LABEL]
Win share of the net seat in each arm (seeds present in both), paired difference with SE and P(improve) (normal theory), mean VP, game-end clock."""
import json, math, sys, statistics as st

def load(files):
    d = {}
    for f in files.split(","):
        for l in open(f):
            if l.strip():
                g = json.loads(l)
                if not g.get("error"): d[g["seed"]] = g
    return d

a, b = load(sys.argv[1]), load(sys.argv[2])
seeds = sorted(set(a) & set(b))
za = [a[s]["z"][a[s]["place"]] for s in seeds]; zb = [b[s]["z"][b[s]["place"]] for s in seeds]
d = [y - x for x, y in zip(za, zb)]
m, se = st.mean(d), st.stdev(d) / len(d) ** .5
p = 0.5 * (1 + math.erf((m / se) / 2 ** .5))
vp = lambda r, s: r[s]["vp"][r[s]["place"]]
ta = lambda r, s: r[s]["win"]["t"] if r[s].get("win") and r[s]["finished"] else 12
print(f"{sys.argv[3] if len(sys.argv) > 3 else ''} n={len(seeds)}: win share base {st.mean(za):.3f} new {st.mean(zb):.3f}  paired diff {m:+.3f} (SE {se:.3f}) P(improve) {p:.3f}  VP {st.mean(vp(a,s) for s in seeds):.2f}->{st.mean(vp(b,s) for s in seeds):.2f}  game end {st.mean(ta(a,s) for s in seeds):.2f}->{st.mean(ta(b,s) for s in seeds):.2f}")
