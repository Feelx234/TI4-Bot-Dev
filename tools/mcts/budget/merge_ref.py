#!/usr/bin/env python3
"""merge_ref.py OUT_DIR RUN1 RUN2 ...: the reference targets: per shard, pi and rv averaged over the runs (mcts_reanalyse outputs of one budget, other salts), laid
out like one `mcts_reanalyse --repeats N` output (rl kept). All other files are hard links to the recorded shard (never rewritten in place)."""
import glob, gzip, os, sys
import numpy as np

out, runs = sys.argv[1], sys.argv[2:]
os.makedirs(out, exist_ok=True)
for d in sorted(glob.glob(os.path.join(runs[0], "*"))):
    name = os.path.basename(d)
    if not os.path.exists(os.path.join(d, "rl.npy.gz")):
        continue
    dst = os.path.join(out, name)
    os.makedirs(dst, exist_ok=True)
    ld = lambda r, n: np.load(gzip.open(os.path.join(r, name, n + ".npy.gz")))
    pi = np.mean([ld(r, "pi").astype(np.float32) for r in runs], 0).astype(np.float16)
    rv = np.mean([ld(r, "rv") for r in runs], 0).astype(np.float32)
    for f in os.listdir(d):
        t = os.path.join(dst, f)
        if os.path.exists(t):
            os.unlink(t)
        if f in ("pi.npy.gz", "rv.npy.gz"):
            continue
        os.link(os.path.join(d, f), t)
    for n, a in (("pi", pi), ("rv", rv)):
        with gzip.GzipFile(os.path.join(dst, n + ".npy.gz"), "wb", mtime=0) as g:
            np.save(g, a)
