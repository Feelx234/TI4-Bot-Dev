#!/usr/bin/env python3
"""Fallback-search sweep table: solo4_sweep.py BASE.jsonl[,BASE2..] LABEL=file[,file2] ...  -> per arm: n, win share, paired diff +- SE vs BASE, P(improve),
decision-level shares of the fallback (`fb` counters summed: win value / each time level / none / too few) and seconds per game."""
import json, math, sys, statistics as st

def load(files):
    d = {}
    for f in files.split(","):
        for l in open(f):
            if l.strip():
                g = json.loads(l)
                if not g.get("error"): d[g["seed"]] = g
    return d

base = load(sys.argv[1])
print(f"{'arm':14} {'n':>4} {'win':>6} {'diff':>7} {'SE':>6} {'P(imp)':>6} {'VP':>5} {'s/game':>6}  fb levels (value | T10 T9 T8 T7 T6 T5 T4 T3 T2 T1 | none few)")
for arg in sys.argv[2:]:
    label, files = arg.split("=", 1)
    d = load(files)
    seeds = sorted(set(d) & set(base))
    if len(seeds) < 2: print(label, "no seeds"); continue
    z = lambda r, s: r[s]["z"][r[s]["place"]]
    diff = [z(d, s) - z(base, s) for s in seeds]
    m, se = st.mean(diff), st.stdev(diff) / len(diff) ** .5
    p = 0.5 * (1 + math.erf((m / se) / 2 ** .5)) if se > 0 else 0.5
    fb = [0] * 13
    for g in d.values():
        for i, x in enumerate(g.get("fb") or []): fb[i] += x
    tot = max(1, sum(fb))
    lv = " ".join(f"{100*x/tot:.0f}" for x in fb)
    print(f"{label:14} {len(seeds):4} {st.mean(z(d,s) for s in seeds):6.3f} {m:+7.3f} {se:6.3f} {p:6.2f} {st.mean(d[s]['vp'][d[s]['place']] for s in seeds):5.2f} {st.mean(d[s]['seconds'] for s in seeds):6.1f}  {lv}")
