#!/usr/bin/env python3
"""summary.py ARM [ARM ...] [--vs base64,deep256,cheap16]: per arm (bench/ARM.jsonl of bench.sh): games, win %, mean VP, CPU s per game
(whole run user+sys / games, and the median per-game thread CPU), search simulations per game; paired differences (same seeds) win (points)
and VP +- SE against each --vs arm."""
import json, sys, math, os
D = "/root/deploytmp/speed-c/bench"
arms = [a for a in sys.argv[1:] if not a.startswith("--")]
vs = next((a.split("=", 1)[1] for a in sys.argv[1:] if a.startswith("--vs=")), "base64,deep256,cheap16").split(",")

def load(arm):
    p = f"{D}/{arm}.jsonl"
    if not os.path.exists(p): return None
    d = {}
    for l in open(p):
        r = json.loads(l)
        if r.get("error") or "z" not in r: continue
        m = r["mine"][0]
        sims = sum(v[1] for sp in (r.get("speed") or []) if sp for v in sp["kinds"].values())
        d[r["seed"]] = (r["z"][m], r["vp"][m], r.get("cpu_s", 0.0), sims)
    return d

def paired(a, b, i):
    ks = sorted(set(a) & set(b))
    if len(ks) < 2: return None
    x = [b[k][i] - a[k][i] for k in ks]; m = sum(x) / len(x)
    sd = math.sqrt(sum((v - m) ** 2 for v in x) / (len(x) - 1))
    return m, sd / math.sqrt(len(x)), len(ks)

data = {a: load(a) for a in set(arms) | set(vs)}
print("| arm | n | win % | VP | CPU s/game (median thread) | sims/game | " + " | ".join(f"vs {v}: win pts / VP" for v in vs) + " |")
print("|---|---|---|---|---|---|" + "---|" * len(vs))
for a in arms:
    d = data.get(a)
    if not d: continue
    n = len(d); cpus = sorted(v[2] for v in d.values())
    cells = [a, str(n), f"{100*sum(v[0] for v in d.values())/n:.1f}", f"{sum(v[1] for v in d.values())/n:.2f}", f"{cpus[n//2]:.1f}", f"{sum(v[3] for v in d.values())/n:.0f}"]
    for v in vs:
        if v == a or not data.get(v): cells.append("-"); continue
        w, vp = paired(data[v], d, 0), paired(data[v], d, 1)
        cells.append(f"{100*w[0]:+.1f} +- {100*w[1]:.1f} / {vp[0]:+.2f} +- {vp[1]:.2f} (n {w[2]})" if w else "-")
    print("| " + " | ".join(cells) + " |")
