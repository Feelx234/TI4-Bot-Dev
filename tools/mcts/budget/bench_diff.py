#!/usr/bin/env python3
"""bench_diff.py BASE.jsonl NET.jsonl [NET2.jsonl ...]: prior-only bench (mk_bench.py) win share and VP of each file, and the paired difference to BASE
(same seeds and places) with a 95 % interval (1.96 x paired SE)."""
import json, sys


def load(p):
    w, v = {}, {}
    for l in open(p):
        r = json.loads(l)
        if r.get("z") is not None:
            w[r["seed"]] = r["z"][r["place"]]
            if r.get("vp"):
                v[r["seed"]] = r["vp"][r["place"]]
    return w, v


def ci(xs):
    n = len(xs); m = sum(xs) / n
    sd = (sum((x - m) ** 2 for x in xs) / (n - 1)) ** 0.5
    return m, 1.96 * sd / n ** 0.5


bw, bv = load(sys.argv[1])
print(f"{'file':40} {'n':>5} {'win %':>7} {'VP':>6}   paired diff to base: win pp / VP")
for p in sys.argv[1:]:
    w, v = load(p)
    n = len(w)
    s = sorted(set(w) & set(bw))
    d = ci([w[k] - bw[k] for k in s]) if p != sys.argv[1] else (0, 0)
    sv = sorted(set(v) & set(bv))
    dv = ci([v[k] - bv[k] for k in sv]) if p != sys.argv[1] else (0, 0)
    print(f"{p.split('/')[-1]:40} {n:5d} {100 * sum(w.values()) / n:7.1f} {sum(v.values()) / len(v):6.2f}   {100 * d[0]:+.1f} +- {100 * d[1]:.1f} / {dv[0]:+.2f} +- {dv[1]:.2f}")
