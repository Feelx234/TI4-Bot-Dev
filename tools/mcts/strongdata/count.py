#!/usr/bin/env python3
"""Record counts by class (13-kind records with a policy target only, i.e. what the 13-kind arms train on) per training/held dir.
Meta + pi only (no feature arrays). usage: count.py OUT.json DIR...   (DIR: a shard dir of shards or of group dirs)"""
import gzip, json, os, sys
from concurrent.futures import ThreadPoolExecutor as ProcessPoolExecutor
from pathlib import Path
import numpy as np
sys.path.insert(0, str(Path(__file__).resolve().parent))
import seatmap
sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from ti4mcts import shardpack  # noqa: E402  (shard directory or packed shard)

SM = os.environ.get("TI4_SEATMAP", "/root/deploytmp/strongdata-target/seatmap.npz")


def read(p, name): return shardpack.read_array(os.path.join(p, name))


def one_plain(p):
    sch = json.loads(shardpack.read_bytes(p, "schema.json")); mi = {k: i for i, k in enumerate(sch["meta"])}
    meta = read(p, "meta"); off = read(p, "opt_off").astype(np.int64); pi = read(p, "pi").astype(np.float64)
    cs = np.concatenate([[0.0], np.cumsum(pi)]); has = (cs[off[1:]] - cs[off[:-1]]) > 0.5
    tk = meta[:, mi["tree_kind"]]
    ok = has & (tk >= 0) & (tk < 13)
    c = seatmap.classes(SM, meta[:, mi["seed"]], meta[:, mi["actor"]], tk, meta[:, mi["sims"]])
    return np.bincount(c[ok], minlength=7), len(np.unique(meta[:, mi["seed"]]))


def one(p):
    g = os.path.join(p, "group.json")
    if os.path.exists(g):
        tot = np.zeros(7, np.int64); n = 0
        for s in json.load(open(g))["sources"]:
            c, k = one_plain(s); tot += c; n += k
        return tot, n
    return one_plain(p)


res = {}
for d in sys.argv[2:]:
    ps = sorted(os.path.join(d, x) for x in os.listdir(d))
    tot = np.zeros(7, np.int64); games = 0
    with ProcessPoolExecutor(2) as ex:
        for c, n in ex.map(one, ps, chunksize=8):
            tot += c; games += n
    res[d] = {"games": games, **{seatmap.CLASS_NAMES[i]: int(tot[i]) for i in range(7)}, "all": int(tot.sum())}
    print(d, res[d], flush=True)
json.dump(res, open(sys.argv[1], "w"), indent=1)
