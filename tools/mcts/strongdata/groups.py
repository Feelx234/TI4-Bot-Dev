#!/usr/bin/env python3
"""docs/MCTS_STRONGDATA.md: group shards (20 games each, `group.json` = the source shard dirs, read in place: no copy) for the v5-family
games that are in no existing reshard (v5d after the loop's last reshard, the v5c tail). Held-out = seed % 20 == 19 (as reshard_v5.py).

  groups.py OUT_DIR    -> OUT_DIR/{v5dnew,v5cnew}-{train,held}/g<seed>/group.json, OUT_DIR/groups.json (the snapshot: games per set)
"""
import json, os, sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from ti4mcts import shardpack  # noqa: E402  (shard directory or packed shard)

D = "/root/deploytmp/diversity"
SETS = {"v5dnew": (f"{D}/v5d/shards", f"{D}/data/v5dall-done.json"), "v5cnew": (f"{D}/v5c/shards", f"{D}/data/v5call-done.json")}
out = sys.argv[1]; summary = {}
for name, (src, done_f) in SETS.items():
    done = set(json.load(open(done_f)))
    by = {}
    for x in shardpack.shard_dirs(src):
        s = int(x[1:].split("-")[0])
        if s in done: continue
        by.setdefault(s, f"{src}/{x}")
    for part, sel in (("train", lambda s: s % 20 != 19), ("held", lambda s: s % 20 == 19)):
        seeds = [s for s in sorted(by) if sel(s)]
        for lo in range(0, len(seeds), 20):
            c = seeds[lo:lo + 20]; g = f"{out}/{name}-{part}/g{c[0]:08d}"; os.makedirs(g, exist_ok=True)
            json.dump({"sources": [by[s] for s in c]}, open(f"{g}/group.json", "w"))
        summary[f"{name}-{part}"] = len(seeds)
json.dump(summary, open(f"{out}/groups.json", "w"), indent=1)
print(summary)
