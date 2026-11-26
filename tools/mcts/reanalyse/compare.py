#!/usr/bin/env python3
"""compare.py ORIG_SHARDS NAME=DIR... : top-1 agreement and KL between the policy targets of several relabel runs of the same games (per-game shard
dirs written by mcts_reanalyse, or the original shards), per tree kind, for every pair of runs: the self-consistency of a budget (two seeds of the same
budget) against the agreement across budgets (docs/MCTS_REANALYSE.md). Only rows relabelled in every run (rl > 0) are compared."""
import gzip, itertools, os, sys, collections
import numpy as np
K = "draft menu closing activate move score imperial peace agent_planet agent_infantry secondary research construct".split()
orig = sys.argv[1]
runs = dict(a.split("=", 1) for a in sys.argv[2:])
runs = {"orig": orig, **runs}
L = lambda d, x: np.load(gzip.open(os.path.join(d, f"{x}.npy.gz")))
names = sorted(set.intersection(*[set(os.listdir(d)) for d in runs.values()]))
agree = collections.defaultdict(lambda: collections.defaultdict(list))
for g in names:
    base = os.path.join(orig, g)
    if not os.path.exists(os.path.join(base, "meta.npy.gz")):
        continue
    meta = L(base, "meta"); off = L(base, "opt_off")
    pis = {n: L(os.path.join(d, g), "pi").astype(np.float64) for n, d in runs.items()}
    ok = np.ones(len(meta), bool)
    for n, d in runs.items():
        if n != "orig":
            ok &= L(os.path.join(d, g), "rl") > 0
    for r in np.nonzero(ok)[0]:
        a, b = off[r], off[r + 1]
        kind = K[meta[r, 6]] if meta[r, 6] < len(K) else str(meta[r, 6])
        for x, y in itertools.combinations(runs, 2):
            p, q = pis[x][a:b], pis[y][a:b]
            p, q = p / max(p.sum(), 1e-9), q / max(q.sum(), 1e-9)
            tv = 0.5 * np.abs(p - q).sum()
            agree[(x, y)][kind].append((p.argmax() == q.argmax(), tv))
            agree[(x, y)]["ALL"].append((p.argmax() == q.argmax(), tv))
kinds = ["ALL"] + [k for k in K if any(k in v for v in agree.values())]
pairs = list(agree)
print("top-1 agreement % (TV) per pair; rows relabelled in every run")
print(f"{'kind':14}{'n':>6} " + " ".join(f"{x + '~' + y:>18}" for x, y in pairs))
for k in kinds:
    n = len(agree[pairs[0]].get(k, []))
    if not n:
        continue
    print(f"{k:14}{n:6} " + " ".join(f"{100 * np.mean([a for a, _ in agree[p][k]]):9.1f} ({np.mean([t for _, t in agree[p][k]]):.2f})".rjust(18) for p in pairs))
