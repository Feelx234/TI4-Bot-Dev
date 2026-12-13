#!/usr/bin/env python3
"""docs/MCTS_SCRATCH_LEARNING_CURVE.md: strong 13-kind policy records (what the scratch arms train on) of the next-checkpoint snapshot,
in the nested whole-game subsets of train_arm.py (frac_unit game, salt 7). Meta + pi only, one thread.

    count_subsets.py OUT.json
"""
import json, os, sys
from pathlib import Path
import numpy as np
sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "strongdata"))
import gzip, seatmap  # noqa: E402
sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from ti4mcts import shardpack  # noqa: E402  (shard directory or packed shard)
SM = "/root/deploytmp/nextcp-target/seatmap.npz"


def read(p, name): return shardpack.read_array(os.path.join(p, name))

sys.path.insert(0, str(Path(__file__).resolve().parent))
from train_arm import V5, SALT, FRACS, game_hash  # noqa: E402

S = seatmap.CLASS_NAMES.index("strong")


def one_plain(p):
    sch = json.loads(shardpack.read_bytes(p, "schema.json")); mi = {k: i for i, k in enumerate(sch["meta"])}
    meta = read(p, "meta"); off = read(p, "opt_off").astype(np.int64); pi = read(p, "pi").astype(np.float64)
    cs = np.concatenate([[0.0], np.cumsum(pi)]); has = (cs[off[1:]] - cs[off[:-1]]) > 0.5
    tk = meta[:, mi["tree_kind"]]; seed = meta[:, mi["seed"]]
    c = seatmap.classes(SM, seed, meta[:, mi["actor"]], tk, meta[:, mi["sims"]])
    ok = has & (tk >= 0) & (tk < 13) & (c == S)
    u = game_hash(seed)
    return {f: int((ok & (u < f)).sum()) for f in FRACS}, {f: set(seed[ok & (u < f)].tolist()) for f in FRACS}


def one(p):
    g = os.path.join(p, "group.json")
    srcs = json.load(open(g))["sources"] if os.path.exists(g) else [p]
    rec = {f: 0 for f in FRACS}; games = {f: set() for f in FRACS}
    for s in srcs:
        r, gs = one_plain(s)
        for f in FRACS: rec[f] += r[f]; games[f] |= gs[f]
    return rec, games


res = {}
for d in V5:
    rec = {f: 0 for f in FRACS}; games = {f: set() for f in FRACS}
    for x in sorted(os.listdir(d)):
        r, gs = one(os.path.join(d, x))
        for f in FRACS: rec[f] += r[f]; games[f] |= gs[f]
    res[d] = {str(f): {"strong": rec[f], "games": len(games[f])} for f in FRACS}
    print(d, res[d], flush=True)
res["total"] = {str(f): {k: sum(res[d][str(f)][k] for d in V5) for k in ("strong", "games")} for f in FRACS}
print("total", res["total"], flush=True)
json.dump(res, open(sys.argv[1], "w"), indent=1)
