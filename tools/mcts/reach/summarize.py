#!/usr/bin/env python3
"""summarize.py A.jsonl B.jsonl ...: per file win share, VP, s/game, own-home-lost games, home_bars rounds/game; then paired differences (win points +- SE, VP +- SE) of each file
against the first and the others (same seeds)."""
import json, math, sys

def load(p):
    d = {}
    for l in open(p):
        r = json.loads(l)
        if r.get("error") or "z" not in r: continue
        d[r["seed"]] = r
    return d

def stats(d):
    rs = list(d.values()); n = len(rs)
    win = sum(r["z"][r["mine"][0]] for r in rs) / n; vp = sum(r["vp"][r["mine"][0]] for r in rs) / n; sec = sum(r["seconds"] for r in rs) / n
    lost = bars = 0
    for r in rs:
        hb = r.get("home_bars") or []; me = r["mine"][0]
        lost += any((m >> me) & 1 for m in hb); bars += sum(1 for m in hb if (m >> me) & 1)
    return {"n": n, "win%": round(100 * win, 1), "vp": round(vp, 3), "s/game": round(sec, 2), "own_home_lost_games%": round(100 * lost / n, 1), "own_bar_rounds/game": round(bars / n, 3)}

def paired(a, b):
    ks = sorted(set(a) & set(b)); out = {"n": len(ks)}
    for i, nm in enumerate(("win", "vp")):
        f = (lambda r: r["z"][r["mine"][0]]) if i == 0 else (lambda r: r["vp"][r["mine"][0]])
        x = [f(b[k]) - f(a[k]) for k in ks]; m = sum(x) / len(x); sd = math.sqrt(sum((v - m) ** 2 for v in x) / max(1, len(x) - 1))
        sc = 100 if i == 0 else 1
        out[nm] = f"{sc * m:+.2f} +- {sc * sd / math.sqrt(len(x)):.2f}"
    return out

ds = {p: load(p) for p in sys.argv[1:]}
for p, d in ds.items(): print(p.split("/")[-1], json.dumps(stats(d)))
ps = list(ds)
for i in range(len(ps)):
    for j in range(len(ps)):
        if i != j: print(f"{ps[j].split('/')[-1]} - {ps[i].split('/')[-1]}:", json.dumps(paired(ds[ps[i]], ds[ps[j]])))
