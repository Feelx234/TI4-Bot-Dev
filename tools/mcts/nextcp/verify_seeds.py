#!/usr/bin/env python3
"""docs/MCTS_NEXT_CHECKPOINT.md: leakage check. Game seeds of every training dir (meta `seed` of every record, read raw: no selection)
against the bench seed ranges and the held-out rule.

    verify_seeds.py OUT.json DIR...
Per dir: records, distinct game seeds, min / max seed, seed ranges (by million), records whose seed lies in a bench range
(1,000,000-1,001,999 = S2 / prior-only, 1,100,000-1,100,959 = head-to-head, 2,000,000-2,000,959 = the firming lane's fresh set) and
games with seed % 20 == 19 (held-out rule of the v5 family; the v3 pool has its own held dirs).
"""
import gzip, json, os, sys
from concurrent.futures import ThreadPoolExecutor
import numpy as np

BENCH = {"s2_prior_1000000": (1_000_000, 1_001_999), "h2h_1100000": (1_100_000, 1_100_959), "fresh_2000000": (2_000_000, 2_000_959)}


def read(p, name):
    plain = os.path.join(p, name + ".npy")
    if os.path.exists(plain): return np.load(plain)
    with gzip.open(plain + ".gz", "rb") as f: return np.lib.format.read_array(f)


def seeds_of(p):
    g = os.path.join(p, "group.json")
    srcs = json.load(open(g))["sources"] if os.path.exists(g) else [p]
    out = []
    for s in srcs:
        sch = json.load(open(os.path.join(s, "schema.json"))); i = sch["meta"].index("seed")
        out.append(read(s, "meta")[:, i].astype(np.int64))
    return np.concatenate(out) if out else np.zeros(0, np.int64)


res = {}
for d in sys.argv[2:]:
    ps = sorted(os.path.join(d, x) for x in os.listdir(d) if os.path.exists(os.path.join(d, x, "schema.json")) or os.path.exists(os.path.join(d, x, "group.json")))
    with ThreadPoolExecutor(2) as ex:
        allseeds = np.concatenate(list(ex.map(seeds_of, ps)))
    u = np.unique(allseeds)
    r = {"records": int(len(allseeds)), "games": int(len(u)), "min": int(u.min()), "max": int(u.max()),
         "millions": {str(k): int(v) for k, v in zip(*np.unique(u // 1_000_000, return_counts=True))},
         "held_rule_games_seed_mod20_19": int((u % 20 == 19).sum())}
    for k, (lo, hi) in BENCH.items():
        r[f"games_in_{k}"] = int(((u >= lo) & (u <= hi)).sum())
    res[d] = r
    print(d, r, flush=True)
json.dump(res, open(sys.argv[1], "w"), indent=1)
