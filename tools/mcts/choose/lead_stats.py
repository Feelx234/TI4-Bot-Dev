"""lead_stats.py ROW: tokens bought per game by round (Leadership log), win share / dVP by faction of the net seat against the reference rows."""
import json
import sys
from collections import defaultdict

RES = "/root/deploytmp/budget-build/results"
import os
REF = os.environ.get("REFPATH", "/root/deploytmp/features-v3/results/scratch-v3-d64.jsonl")


def games(path):
    out = {}
    for l in open(path):
        r = json.loads(l)
        if not r.get("error") and "z" in r:
            out[r["seed"]] = r
    return out


row = sys.argv[1]
G, R = games(f"{RES}/{row}.jsonl"), games(REF)
by_round, ng = defaultdict(float), 0
seen_games = set()
lead_n = defaultdict(int)
try:
    for l in open(f"{RES}/{row}.prodlog.jsonl"):
        r = json.loads(l)
        if r.get("kind_") == "lead":
            by_round[r["round"]] += r["pick"]
            lead_n[r["game"]] += 1
        if r.get("kind") == "end":
            seen_games.add(r["game"])
except FileNotFoundError:
    pass
n = max(len(seen_games), 1)
print("tokens bought per game by round:", {k: round(v / n, 2) for k, v in sorted(by_round.items())}, "total", round(sum(by_round.values()) / n, 2))
fac = defaultdict(lambda: [0, 0.0, 0.0, 0.0, 0.0])
for s, g in G.items():
    if s not in R:
        continue
    p = g["place"]
    f = g["factions"][p]
    a = fac[f]
    a[0] += 1
    a[1] += g["z"][p]
    a[2] += R[s]["z"][p]
    a[3] += g["vp"][p]
    a[4] += R[s]["vp"][p]
for f, a in sorted(fac.items()):
    print(f"  {f:8s} n={a[0]:3d} win {100*a[1]/a[0]:5.1f} vs ref {100*a[2]/a[0]:5.1f} (d {100*(a[1]-a[2])/a[0]:+5.1f}); VP {a[3]/a[0]:.2f} vs {a[4]/a[0]:.2f} (d {(a[3]-a[4])/a[0]:+.2f})")
