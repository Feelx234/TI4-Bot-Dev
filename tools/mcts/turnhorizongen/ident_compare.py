#!/usr/bin/env python3
"""Compare two generator runs of the same tables (docs/MCTS_TURNHORIZON_GENERATION.md): result lines on every field but the timings
(seconds, cpu_s, speed, and the seconds inside the greedy counters), the answer-log lines, and the shard directories byte for byte.
usage: ident_compare.py DIR_NEW DIR_REF     (each with res.jsonl, ans.jsonl, shards/)"""
import filecmp, json, os, sys

def load(p):
    out = {}
    for l in open(p):
        r = json.loads(l)
        out[r["id"]] = r
    return out

def strip(r):
    r = {k: v for k, v in r.items() if k not in ("seconds", "cpu_s", "speed")}
    if r.get("greedy"):
        r["greedy"] = [None if g is None else g[:4] + g[5:] for g in r["greedy"]]
    if r.get("fakeopp"):  # the fake-opponent diagnostics' timers (docs/MCTS_HUNG_GAMES.md)
        r["fakeopp"] = [None if f is None else {k: v for k, v in f.items() if k not in ("engine_share", "eval_share", "ms_per_search", "sims_per_s")} for f in r["fakeopp"]]
    if r.get("goal"):  # the goal reports' own timer
        r["goal"] = [[{k: v for k, v in g.items() if k != "secs"} for g in seat] for seat in r["goal"]]
    return r

a, b = sys.argv[1], sys.argv[2]
ra, rb = load(f"{a}/res.jsonl"), load(f"{b}/res.jsonl")
same = [i for i in ra if i in rb and strip(ra[i]) == strip(rb[i])]
print(f"results: {len(ra)} new, {len(rb)} ref, {len(same)} identical (all fields but timings)")
for i in ra:
    if i in rb and i not in same:
        d = [k for k in set(ra[i]) | set(rb[i]) if strip(ra[i]).get(k) != strip(rb[i]).get(k)]
        print("  differs", i, sorted(d))
aa, ab = load(f"{a}/ans.jsonl"), load(f"{b}/ans.jsonl")
print(f"answer logs: {len(aa)} / {len(ab)}, identical {sum(1 for i in aa if aa[i] == ab.get(i))}")
key = lambda d: d.split("-w")[0]  # s<seed>-w<worker>: the worker differs between runs
sa = {key(d): d for d in os.listdir(f"{a}/shards")}; sb = {key(d): d for d in os.listdir(f"{b}/shards")}
ok = 0
for k, d in sa.items():
    if k in sb:
        pa, pb = f"{a}/shards/{d}", f"{b}/shards/{sb[k]}"
        fa, fb = sorted(os.listdir(pa)), sorted(os.listdir(pb))
        _, mism, err = filecmp.cmpfiles(pa, pb, fa, shallow=False)
        ok += fa == fb and not mism and not err
print(f"shards: {len(sa)} / {len(sb)}, byte-identical {ok}")
