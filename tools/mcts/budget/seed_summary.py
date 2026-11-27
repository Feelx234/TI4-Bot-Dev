#!/usr/bin/env python3
"""seed_summary.py EVALDIR ROWS.TXT: the three training seeds (rows-s0/s1/s2.npz of held_rows.py; nets `ARM`, `ARM-s1`, `ARM-s2`) per arm: the mean held CE against the
reference of each seed (spread = training noise), and the seed-averaged paired difference to the 1x-N arm (cluster bootstrap over held games, 4000 resamples) for policy CE,
top-1, probability on the reference argmax, and the value CE (win head vs TD, all held rows). Also W5f (the common init) against 1x-N."""
import sys
import numpy as np

sys.path.insert(0, "/root/deploytmp/reanalyse/py")
from ti4mcts.stream import TREE_KINDS

ev, rows = sys.argv[1], sys.argv[2]
import os
PFX = os.environ.get("PFX", "rows-s")  # rows8192-s: the uncapped reference
Z = [np.load(f"{ev}/{PFX}{k}.npz") for k in range(3)]
ARMS = ["1x-N", "2x-N", "4x-N", "1x-2N", "1x-4N"]
nm = lambda a, k: a if k == 0 else f"{a}-s{k}"
games = np.array([s for s, _ in sorted(tuple(map(int, l.split())) for l in open(rows) if l.strip())])
kind = np.array([TREE_KINDS[k] for k in Z[0]["kind"]])
G = {"all": np.ones(len(kind), bool), "menu+activate": np.isin(kind, ["menu", "activate"]), "draft": kind == "draft", "secondary": kind == "secondary",
     "closing": kind == "closing", "move": kind == "move"}
ug = np.unique(games); idx = [np.where(games == g)[0] for g in ug]
rng = np.random.default_rng(0)
boots = [np.concatenate([idx[i] for i in rng.integers(0, len(ug), len(ug))]) for _ in range(4000)]
print("per-seed mean held CE against the reference (all 960 rows) / top-1 % / value CE")
for a in ["W5f"] + ARMS:
    ce = [float(Z[k][f"{nm(a, k) if a != 'W5f' else 'W5f'}_ce"].mean()) for k in range(3)]
    hit = [100 * float(Z[k][f"{nm(a, k) if a != 'W5f' else 'W5f'}_hit"].mean()) for k in range(3)]
    v = [float(Z[k][f"{nm(a, k) if a != 'W5f' else 'W5f'}_vce"].mean()) for k in range(3)]
    print(f"  {a:6} CE " + " ".join(f"{x:.4f}" for x in ce) + f"  mean {np.mean(ce):.4f} sd {np.std(ce, ddof=1):.4f} | top1 {np.mean(hit):.1f} | value CE {np.mean(v):.4f} sd {np.std(v, ddof=1):.4f}")


def avg(a, metric):
    return np.mean([Z[k][f"{nm(a, k) if a != 'W5f' else 'W5f'}_{metric}"] for k in range(3)], 0)


print("\nseed-averaged paired difference to 1x-N (policy: CE lower better; value: lower better)")
print(f"{'arm - 1x-N':12} {'group':14} {'n':>4} {'dCE':>16} {'dTop1 pp':>14} {'dP(ref) pp':>16}")
for a in ["W5f", "2x-N", "4x-N", "1x-2N", "1x-4N"]:
    for g, sel in G.items():
        out = []
        for m in ("ce", "hit", "pref"):
            d = avg(a, m) - avg("1x-N", m)
            out.append((d[sel].mean(), 1.96 * np.std([d[b][sel[b]].mean() for b in boots])))
        print(f"{a:12} {g:14} {sel.sum():4d} {out[0][0]:+.4f}+-{out[0][1]:.4f} {100 * out[1][0]:+6.1f}+-{100 * out[1][1]:4.1f} {100 * out[2][0]:+7.2f}+-{100 * out[2][1]:4.2f}")
    d = avg(a, "vce") - avg("1x-N", "vce")
    print(f"{a:12} {'value CE':14} {len(d):4d} {d.mean():+.4f}+-{1.96 * d.std() / len(d) ** 0.5:.4f}")
