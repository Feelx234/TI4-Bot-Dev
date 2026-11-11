#!/usr/bin/env python3
"""build_trainb.py: trainb/ = gen-a (minus the stage-2 held shards) + gen-b (minus its last 5 shards); heldb/ = the 5 stage-2 held gen-a shards + the last 5 gen-b shards."""
import glob, json, os
R = "/root/deploytmp/mcts-data/distill"
T, H = f"{R}/trainb", f"{R}/heldb"
for d in (T, H):
    os.makedirs(d, exist_ok=True)
    for f in glob.glob(d + "/*"):
        os.unlink(f)
old_held = {os.path.realpath(p) for p in glob.glob(f"{R}/held/*")}
a = [p for p in sorted(glob.glob(f"{R}/gen-a/s*")) if os.path.isdir(p)]
b = [p for p in sorted(glob.glob(f"{R}/gen-b/s*")) if os.path.isdir(p)]
held_b = set(b[-5:]) if len(b) > 12 else set()
for p in a:
    os.symlink(p, f"{H if os.path.realpath(p) in old_held else T}/gen-a__{os.path.basename(p)}")
for p in b:
    os.symlink(p, f"{H if p in held_b else T}/gen-b__{os.path.basename(p)}")
print(json.dumps({"gen_a_shards": len(a), "gen_b_shards": len(b), "train_links": len(os.listdir(T)), "held_links": len(os.listdir(H))}))
