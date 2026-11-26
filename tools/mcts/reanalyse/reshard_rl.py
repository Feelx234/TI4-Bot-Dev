#!/usr/bin/env python3
"""reshard_rl.py --src DIR --seeds FILE --out OUT [--per 20]: group the per-game shards of the seeds in FILE (in seed order, 20 games per shard, as
reshard_v5.py does) into OUT/t<first seed>; the relabel files of mcts_reanalyse (`rl`, `rv`) are concatenated too when present. Run with the
trainer's python path in PYTHONPATH (the ti4mcts and features_v3 packages of the recipe, docs/MCTS_REANALYSE.md). An arm of original targets and an
arm of relabelled ones resharded from the same seed list have the same rows in the same order."""
import argparse, gzip, os, sys
from pathlib import Path
import numpy as np
sys.path.insert(0, os.environ.get("TI4_PY", "/root/deploytmp/reanalyse/py") + "/features_v3")
sys.path.insert(0, os.environ.get("TI4_PY", "/root/deploytmp/reanalyse/py"))
import reshard as R  # noqa: E402

ap = argparse.ArgumentParser()
ap.add_argument("--src", required=True); ap.add_argument("--seeds", required=True); ap.add_argument("--out", required=True); ap.add_argument("--per", type=int, default=20)
ap.add_argument("--prefix", default="t")
a = ap.parse_args()
want = {int(x) for x in open(a.seeds).read().split()}
by = {}
for d in sorted(Path(a.src).iterdir()):
    if not (d / "meta.npy.gz").exists():
        continue
    s = R.seeds_of(d)
    if s and s[0] in want:
        by.setdefault(s[0], d)
seeds = sorted(by)
missing = sorted(want - set(seeds))
out = Path(a.out); out.mkdir(parents=True, exist_ok=True)
for lo in range(0, len(seeds), a.per):
    grp = seeds[lo:lo + a.per]
    dst = out / f"{a.prefix}{grp[0]:08d}"
    if (dst / "schema.json").exists():
        continue
    parts = [R.load(by[s]) for s in grp]
    keep = [i for i, p in enumerate(parts) if len(p["ask_kind"]) > 0] or [0]
    arrays = R.concat(parts)
    extra = {}
    for name in ("rl", "rv"):
        if all((by[grp[i]] / f"{name}.npy.gz").exists() for i in keep):
            extra[name] = np.concatenate([np.load(gzip.open(by[grp[i]] / f"{name}.npy.gz")) for i in keep], axis=0)
    first = by[grp[keep[0]]]
    R.write(dst, {**arrays, **extra}, first)
print(f"{len(seeds)} games into {(len(seeds) + a.per - 1) // a.per} shards, {len(missing)} seeds without a shard")
