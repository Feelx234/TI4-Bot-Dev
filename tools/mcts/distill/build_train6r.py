#!/usr/bin/env python3
"""build_train6r.py: stage 6 rerun snapshot (the first stage-6 snapshot was built before the replay existed, so it lacked the replayed games).
train6r = train6 + every shard of the scaling/<row>-replay rows (weights as before: 1024/256 x2, 256/64 x1; the probe rows pr* are skipped);
held6r = held6 (the same held shards, so the rescores are comparable). Writes s6r-data.json."""
import glob, json, os, sys
sys.path.insert(0, "/root/TI4-Bot-Dev/.claude/worktrees/agent-ab0adf5d94e573057/tools/mcts")
from ti4mcts.data import Shard

R = "/root/deploytmp/mcts-data/distill"
T, H = f"{R}/train6r", f"{R}/held6r"
for d in (T, H):
    os.makedirs(d, exist_ok=True)
    for f in glob.glob(d + "/*"):
        os.unlink(f)
for p in glob.glob(f"{R}/train6/*"):
    os.symlink(os.path.realpath(p), f"{T}/{os.path.basename(p)}")
for p in glob.glob(f"{R}/held6/*"):
    os.symlink(os.path.realpath(p), f"{H}/{os.path.basename(p)}")
man = json.load(open(f"{R}/scaling/manifest.json"))
rows = {}
for row, m in sorted(man.items()):
    if not row.endswith("-replay") or row.startswith("pr"):
        continue
    w = 2 if "sims=1024/" in m["spec"] else (4 if "sims=4096/" in m["spec"] else 1)
    shards = sorted(p for p in glob.glob(f"{R}/scaling/{row}/s*") if os.path.isdir(p))
    n = 0
    for p in shards:
        for k in range(w):
            os.symlink(p, f"{T}/{row}__{os.path.basename(p)}" + (f"__x{k}" if k else ""))
        n += len(Shard(p))
    rows[row] = {"weight": w, "games": len(shards), "records": n, "records_weighted": n * w, "spec": m["spec"]}
json.dump(rows, open("/root/deploytmp/distill/s6r-data.json", "w"), indent=1)
print(json.dumps(rows)[:1500])
print("train6r links", len(os.listdir(T)), "held6r links", len(os.listdir(H)))
