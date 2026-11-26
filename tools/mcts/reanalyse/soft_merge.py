#!/usr/bin/env python3
"""soft_merge.py RELABEL_DIR ORIG_SHARDS THR: arm B of docs/MCTS_REANALYSE3.md. In every per-game dir of a `mcts_reanalyse --rows .. --repeats N`
run, a searched row (rl > 0) keeps the averaged soft target only when the N searches split (averaged top-2 margin <= THR); otherwise the original
target (from ORIG_SHARDS/<same dir>) and rl 0 come back. Rewrites pi.npy.gz / rl.npy.gz in place (both are own files of the relabel run, never
hard links). Prints the counts."""
import gzip, os, sys
import numpy as np

rd, od, thr = sys.argv[1], sys.argv[2], float(sys.argv[3])
L = lambda d, x: np.load(gzip.open(os.path.join(d, f"{x}.npy.gz")))


def save(d, x, a):
    p = os.path.join(d, f"{x}.npy.gz")
    assert os.stat(p).st_nlink == 1, f"{p} is a hard link"
    with gzip.open(p + ".tmp", "wb") as f:
        np.save(f, a)
    os.replace(p + ".tmp", p)


n_s = n_k = n_g = 0
for g in sorted(os.listdir(rd)):
    d = os.path.join(rd, g)
    if not os.path.exists(os.path.join(d, "rl.npy.gz")):
        continue
    n_g += 1
    pi, rl, off, opi = L(d, "pi"), L(d, "rl"), L(d, "opt_off"), L(os.path.join(od, g), "pi")
    for r in np.nonzero(rl > 0)[0]:
        p = np.sort(pi[off[r]:off[r + 1]].astype(np.float64))[::-1]
        n_s += 1
        if p[0] - (p[1] if len(p) > 1 else 0) > thr:
            pi[off[r]:off[r + 1]] = opi[off[r]:off[r + 1]]
            rl[r] = 0
        else:
            n_k += 1
    save(d, "pi", pi)
    save(d, "rl", rl)
print(f"{n_g} games, {n_s} searched rows, {n_k} kept the averaged soft target (margin <= {thr}), {n_s - n_k} back to the original")
