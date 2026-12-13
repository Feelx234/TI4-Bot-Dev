#!/usr/bin/env python3
"""docs/MCTS_NEXT_CHECKPOINT.md step 1: a FIXED snapshot of the v5-family data for the next checkpoint (the v5d generation keeps running).

    snapshot.py N_TABLES      -> /root/deploytmp/nextcp-target/{snapshot.json, seatmap.npz, data/<set>-{train,held}/g<seed>/group.json}

* v5d snapshot = the games of the first N_TABLES lines of v5d/tables.jsonl (the table batches finished before the snapshot; the batch
  running at snapshot time is left out whole) that have a finished shard and are in no loop reshard (v5dall-done.json). Read in place
  through group shards (20 games each, no copy; tools/mcts/strongdata/groups.py layout).
* v5c tail (generation stopped 2026-11-16) = v5c games not in v5call-done.json, same grouping.
* Held-out = seed % 20 == 19 (as reshard_v5.py / groups.py): those go to *-held and are never trained on.
* The seat map (seed -> teacher class per seat, tools/mcts/strongdata/seatmap.py) is rebuilt over all table files now.
"""
import json, os, sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "strongdata"))
import seatmap
sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from ti4mcts import shardpack  # noqa: E402  (shard directory or packed shard)

O = "/root/deploytmp/nextcp-target"; D = "/root/deploytmp/diversity"
n_tables = int(sys.argv[1])
os.makedirs(f"{O}/data", exist_ok=True)
v5d_seeds = [json.loads(l)["seed"] for _, l in zip(range(n_tables), open(f"{D}/v5d/tables.jsonl"))]
assert len(v5d_seeds) == n_tables
SETS = {"v5dsnap": (f"{D}/v5d/shards", f"{D}/data/v5dall-done.json", set(v5d_seeds)),
        "v5ctail": (f"{D}/v5c/shards", f"{D}/data/v5call-done.json", None)}
summary = {"n_tables_v5d": n_tables, "v5d_table_seed_range": [min(v5d_seeds), max(v5d_seeds)]}
all_train_seeds = {}
for name, (src, done_f, allowed) in SETS.items():
    done = set(json.load(open(done_f)))
    by = {}
    for x in shardpack.shard_dirs(src):
        s = int(x[1:].split("-")[0])
        if s in done or (allowed is not None and s not in allowed): continue
        by.setdefault(s, f"{src}/{x}")
    for part, sel in (("train", lambda s: s % 20 != 19), ("held", lambda s: s % 20 == 19)):
        seeds = [s for s in sorted(by) if sel(s)]
        for lo in range(0, len(seeds), 20):
            c = seeds[lo:lo + 20]; g = f"{O}/data/{name}-{part}/g{c[0]:08d}"; os.makedirs(g, exist_ok=True)
            json.dump({"sources": [by[s] for s in c]}, open(f"{g}/group.json", "w"))
        summary[f"{name}-{part}"] = {"games": len(seeds), "seed_range": [min(seeds), max(seeds)] if seeds else None}
        if part == "train": all_train_seeds[name] = seeds
json.dump(all_train_seeds, open(f"{O}/snapshot-train-seeds.json", "w"))
seatmap.build(f"{O}/seatmap.npz")
json.dump(summary, open(f"{O}/snapshot.json", "w"), indent=1)
print(json.dumps(summary, indent=1))
