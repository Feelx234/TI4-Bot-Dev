#!/usr/bin/env python3
"""paired_held.py ROWS.npz ROWS.TXT BASE NET [NET...]: paired held-out differences NET - BASE from held_rows.py output (policy CE against the reference targets:
lower is better; top-1 hit and probability on the reference argmax: higher is better), overall and per group of kinds, 95 % intervals from a cluster
bootstrap over the held GAMES (rows of one game are correlated), 4000 resamples; value CE (win head vs TD target, all rows of the held games, naive SE).
ROWS.TXT is the `seed decision` list of the reference rows (sorted), which fixes the game of each row."""
import sys
import numpy as np

sys.path.insert(0, "/root/deploytmp/reanalyse/py")
from ti4mcts.stream import TREE_KINDS

z = np.load(sys.argv[1])
rows = sorted(tuple(map(int, l.split())) for l in open(sys.argv[2]) if l.strip())
games = np.array([s for s, _ in rows])
base, nets = sys.argv[3], sys.argv[4:]
kind = np.array([TREE_KINDS[k] for k in z["kind"]])
assert len(games) == len(kind), (len(games), len(kind))
G = {"all": np.ones(len(kind), bool), "menu+activate": np.isin(kind, ["menu", "activate"]), "draft": kind == "draft", "secondary": kind == "secondary",
     "closing": kind == "closing", "move": kind == "move"}
ug = np.unique(games); idx = [np.where(games == g)[0] for g in ug]
rng = np.random.default_rng(0)
boots = [np.concatenate([idx[i] for i in rng.integers(0, len(ug), len(ug))]) for _ in range(4000)]


def diff(metric, name, sel):
    d = z[f"{name}_{metric}"] - z[f"{base}_{metric}"]
    m = d[sel].mean()
    bs = [d[b][sel[b]].mean() for b in boots]
    return m, 1.96 * np.std(bs)


print(f"{'net - ' + base:22} {'group':14} {'n':>4} {'dCE(ref)':>16} {'dTop1 pp':>14} {'dP(ref argmax) pp':>20}")
for n in nets:
    for g, sel in G.items():
        c, h, p = diff("ce", n, sel), diff("hit", n, sel), diff("pref", n, sel)
        print(f"{n:22} {g:14} {sel.sum():4d} {c[0]:+.4f}+-{c[1]:.4f} {100 * h[0]:+6.1f}+-{100 * h[1]:4.1f} {100 * p[0]:+9.2f}+-{100 * p[1]:5.2f}")
    d = z[f"{n}_vce"] - z[f"{base}_vce"]
    print(f"{n:22} {'value CE':14} {len(d):4d} {d.mean():+.4f}+-{1.96 * d.std() / len(d) ** 0.5:.4f}")
