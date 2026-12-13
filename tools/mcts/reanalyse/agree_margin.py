#!/usr/bin/env python3
"""agree_margin.py STATS.jsonl SHARD_DIR [--json OUT]: the quick agreement-vs-margin study of docs/MCTS_REANALYSE2.md from EXISTING round-1 data:
the `--stats` lines of a `--repeats 4` relabel (ra = share of repeats 2-4 whose argmax equals repeat 1's) joined on (seed, decision) with the
averaged policy of the same run's per-game shards (`pi`, rows with rl > 0). Per row: kind, ra, the averaged target's top mass and the margin
between its two largest masses (the proxy for the Q gap: the per-repeat Q values were not stored in round 1), the candidate count. Tables per kind
and margin bin (<.05, .05-.15, .15-.3, >.3) and top-mass bin: share of rows, mean ra, and the share of all disagreement (sum of 1 - ra) in the bin."""
import collections, gzip, json, os, sys
import numpy as np

stats, shard_dir = sys.argv[1], sys.argv[2]
MB = [(0, .05, "<.05"), (.05, .15, ".05-.15"), (.15, .3, ".15-.3"), (.3, 9, ">.3")]
TB = [(0, .4, "<.4"), (.4, .6, ".4-.6"), (.6, .8, ".6-.8"), (.8, 9, ">=.8")]
L = lambda d, x: np.load(gzip.open(os.path.join(d, f"{x}.npy.gz")))
pol = {}
for g in os.listdir(shard_dir):
    d = os.path.join(shard_dir, g)
    if not os.path.exists(os.path.join(d, "rl.npy.gz")):
        continue
    meta, off, pi, rl = L(d, "meta"), L(d, "opt_off"), L(d, "pi").astype(np.float64), L(d, "rl")
    for r in np.nonzero(rl > 0)[0]:
        p = pi[off[r]:off[r + 1]]
        pol[(int(meta[r, 1]), int(meta[r, 9]))] = p / max(p.sum(), 1e-9)
rows, miss = [], 0
for l in open(stats):
    s = json.loads(l)
    p = pol.get((s["seed"], s["d"]))
    if p is None or s.get("ra") is None:
        miss += 1
        continue
    srt = np.sort(p)[::-1]
    rows.append({"kind": s["kind"], "ra": s["ra"], "top": srt[0], "margin": srt[0] - (srt[1] if len(srt) > 1 else 0), "c": s["c"]})
print(f"{len(rows)} rows joined, {miss} without a policy / ra")
res = {}
kinds = ["all"] + sorted({r["kind"] for r in rows}, key=lambda k: -sum(r["kind"] == k for r in rows))
for kd in kinds:
    sel = [r for r in rows if kd == "all" or r["kind"] == kd]
    if len(sel) < 30:
        continue
    dis = sum(1 - r["ra"] for r in sel)
    out = {"n": len(sel), "ra": float(np.mean([r["ra"] for r in sel])), "all4": float(np.mean([r["ra"] == 1 for r in sel])),
           "cands": float(np.mean([r["c"] for r in sel])), "margin": {}, "top": {}}
    for key, bins in (("margin", MB), ("top", TB)):
        for lo, hi, name in bins:
            b = [r for r in sel if lo <= r[key] < hi]
            if b:
                out[key][name] = {"share": len(b) / len(sel), "ra": float(np.mean([r["ra"] for r in b])), "dis_share": sum(1 - r["ra"] for r in b) / max(dis, 1e-9)}
    res[kd] = out
    print(f"\n== {kd}: n {out['n']}, ra {100 * out['ra']:.1f} %, all four agree {100 * out['all4']:.1f} %, candidates {out['cands']:.1f}")
    print(f"   {'bin':10} {'rows %':>7} {'ra %':>6} {'disagr. %':>9}")
    for key in ("margin", "top"):
        for name, b in out[key].items():
            print(f"   {key[0]}{name:9} {100 * b['share']:7.1f} {100 * b['ra']:6.1f} {100 * b['dis_share']:9.1f}")
if "--json" in sys.argv:
    json.dump(res, open(sys.argv[sys.argv.index("--json") + 1], "w"), indent=1)
