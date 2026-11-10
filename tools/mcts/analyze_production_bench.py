#!/usr/bin/env python3
"""Paired bench analysis (docs/MCTS_PRODUCTION_STAGE0.md, C and D).

usage: analyze_production_bench.py BASE.jsonl VARIANT.jsonl [VARIANT2.jsonl ...]

Net seat = seat 0 of every table (`place` 0). Per variant: win share with Wilson 95 % interval, paired win-share difference with SE,
paired VP difference with SE and a 90 % lower bound, P(improve) = better + 0.5 tie with a bootstrap interval, MDE at 80 % power.
Percentages are computed from the paired games directly.
"""
import json
import math
import random
import sys


def load(f):
    out = {}
    for l in open(f):
        r = json.loads(l)
        if not r.get("error") and r.get("finished", True):
            out[r["id"]] = r
    return out


def wilson(k, n, z=1.96):
    p = k / n
    d = 1 + z * z / n
    c = (p + z * z / (2 * n)) / d
    h = z * math.sqrt(p * (1 - p) / n + z * z / (4 * n * n)) / d
    return 100 * (c - h), 100 * (c + h)


def main():
    base = load(sys.argv[1])
    for vf in sys.argv[2:]:
        var = load(vf)
        ids = sorted(set(base) & set(var))
        n = len(ids)
        wb = [1.0 if base[i]["z"][0] >= 1.0 else base[i]["z"][0] for i in ids]
        wv = [1.0 if var[i]["z"][0] >= 1.0 else var[i]["z"][0] for i in ids]
        dz = [b - a for a, b in zip(wb, wv)]
        dv = [var[i]["vp"][0] - base[i]["vp"][0] for i in ids]
        def se(x):
            m = sum(x) / len(x)
            return math.sqrt(sum((v - m) ** 2 for v in x) / (len(x) - 1) / len(x))
        mz, mv = sum(dz) / n, sum(dv) / n
        better = sum(1 for v in dv if v > 0)
        worse = sum(1 for v in dv if v < 0)
        tie = n - better - worse
        rnd = random.Random(3)
        ps = []
        for _ in range(5000):
            s = [dv[rnd.randrange(n)] for _ in range(n)]
            ps.append((sum(1 for v in s if v > 0) + 0.5 * sum(1 for v in s if v == 0)) / n)
        ps.sort()
        kb, kv = sum(1 for w in wb if w >= 1), sum(1 for w in wv if w >= 1)
        lo_b, hi_b = wilson(kb, n)
        lo_v, hi_v = wilson(kv, n)
        print(f"{vf.split('/')[-1]}: n={n}  base win {100*kb/n:.1f} ({lo_b:.1f}-{hi_b:.1f})  variant win {100*kv/n:.1f} ({lo_v:.1f}-{hi_v:.1f})  "
              f"dshare {100*mz:+.1f}+-{100*se(dz):.1f} (MDE80 {100*2.8*se(dz):.1f})  dVP {mv:+.3f}+-{se(dv):.3f} (90% lower {mv-1.645*se(dv):+.3f})  "
              f"better/tie/worse {100*better/n:.1f}/{100*tie/n:.1f}/{100*worse/n:.1f}  P(improve) {100*(better+0.5*tie)/n:.1f} [{100*ps[125]:.1f},{100*ps[4875]:.1f}]")


main()
