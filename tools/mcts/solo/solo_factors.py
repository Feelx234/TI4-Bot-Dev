#!/usr/bin/env python3
"""Factor breakdown of the time to victory: solo_factors.py RESULTS.jsonl [--actual-seat-col]. Run with /root/mcts-venv/bin/python (numpy).
Tables of mean t_win (SE, n) by faction, home system (map position), speaker offset (actual place minus the speaker, mod 4) and faction x
position; one-factor and joint R^2 of an OLS on the dummies, the residual SD (the noise floor of one game) and the games needed for SE 0.1."""
import json, sys
import numpy as np
from collections import defaultdict

CAP = 12.0

def rows(path):
    out = []
    for l in open(path):
        try: g = json.loads(l)
        except Exception: continue
        if g.get("error"): continue
        a = g["place"]; w = g.get("win")
        fin = g.get("finished") and w and w["seat"] == a
        out.append(dict(t=w["t"] if fin else CAP, fac=g["factions"][a], home=g["homes"][a], spk=(a - g["speaker"]) % 4, place=a))
    return out

def table(rs, key):
    d = defaultdict(list)
    for r in rs: d[key(r)].append(r["t"])
    return {k: (len(v), float(np.mean(v)), float(np.std(v, ddof=1) / len(v) ** .5) if len(v) > 1 else 0.0) for k, v in sorted(d.items())}

def design(rs, keys):
    cols = [np.ones(len(rs))]
    for key in keys:
        levels = sorted({key(r) for r in rs})
        cols += [np.array([1.0 if key(r) == l else 0.0 for r in rs]) for l in levels[1:]]
    return np.stack(cols, 1)

def r2(rs, keys):
    y = np.array([r["t"] for r in rs]); X = design(rs, keys)
    beta, *_ = np.linalg.lstsq(X, y, rcond=None)
    res = y - X @ beta
    return 1 - (res ** 2).sum() / ((y - y.mean()) ** 2).sum(), float(res.std(ddof=X.shape[1])) if len(y) > X.shape[1] else float("nan")

if __name__ == "__main__":
    rs = rows(sys.argv[1]); y = np.array([r["t"] for r in rs])
    print(f"n={len(rs)} mean {y.mean():.3f} SD {y.std(ddof=1):.3f}  games for SE 0.1: {(y.var(ddof=1) / 0.01):.0f}")
    F = {"faction": lambda r: r["fac"], "place (map slot)": lambda r: r["place"], "speaker offset": lambda r: r["spk"]}
    for name, k in F.items():
        print(f"\n{name}:", {a: f"{m:.2f}+-{s:.2f} (n {n})" for a, (n, m, s) in table(rs, k).items()})
    print("\nfaction x place (mean, n):")
    for a, (n, m, s) in table(rs, lambda r: (r["fac"], r["place"])).items(): print(f"  {a}: {m:.2f}+-{s:.2f} (n {n})")
    print("\nR^2 per factor alone / joint (residual SD):")
    for name, k in F.items(): print(f"  {name}: {r2(rs, [k])[0]:.3f}")
    a, s = r2(rs, list(F.values())); print(f"  all three: R^2 {a:.3f}, residual SD {s:.3f}, games for SE 0.1 on the residual {s*s/0.01:.0f}")
    a, s = r2(rs, [F['faction'], F['place (map slot)']]); print(f"  faction+place: R^2 {a:.3f}")
