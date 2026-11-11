#!/usr/bin/env python3
"""build_train.py: symlink every recorded shard into train/ and held/ (the last 6 shards of gen-a by name are held out), write counts."""
import glob, json, os
R = "/root/deploytmp/mcts-data/distill"
T, H = f"{R}/train-all", f"{R}/held"
for d in (T, H):
    os.makedirs(d, exist_ok=True)
    for f in glob.glob(d + "/*"):
        os.unlink(f)
gens = sorted(glob.glob(f"{R}/gen-*/s*"))
held = gens[-6:] if len(gens) > 12 else []
n = 0
for p in gens + sorted(glob.glob(f"{R}/scaling/*/s*")):
    if not os.path.isdir(p):
        continue
    name = p[len(R) + 1:].replace("/", "__")
    os.symlink(p, f"{H if p in held else T}/{name}")
    n += 1
print(json.dumps({"shards": n, "held": [os.path.basename(h) for h in held], "gen_shards": len(gens)}))
