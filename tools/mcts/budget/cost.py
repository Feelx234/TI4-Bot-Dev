#!/usr/bin/env python3
"""cost.py GENDIR...: per generation run: games, worker-seconds (results.jsonl `seconds`, wall per game on a loaded box, 4 workers), recorded rows and
rows per game, worker-seconds per recorded row, share of the first 250 seed ids only (the N-game arm)."""
import glob, gzip, json, os, sys
import numpy as np

for g in sys.argv[1:]:
    rs = [json.loads(l) for l in open(os.path.join(g, "results.jsonl"))]
    sec = {r["seed"]: r["seconds"] for r in rs if r.get("finished")}
    rows = {}
    for d in glob.glob(os.path.join(g, "shards", "*")):
        try:
            m = np.load(gzip.open(os.path.join(d, "meta.npy.gz")))
        except Exception:
            continue
        rows[int(m[0][1])] = len(m)
    common = sorted(set(sec) & set(rows))
    s = sum(sec[k] for k in common); n = sum(rows[k] for k in common)
    print(f"{g}: {len(common)} games, {s:.0f} worker-s ({s / len(common):.1f} per game), {n} rows ({n / len(common):.1f} per game), {s / n:.3f} worker-s per row")
