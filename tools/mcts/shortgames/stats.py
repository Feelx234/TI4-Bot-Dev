#!/usr/bin/env python3
"""docs/MCTS_SHORTGAMES.md: end-round census of the v5-family games (v5, v5b, v5c, v5d incl. dvu- u256 games, the recorded eval-rot sets)."""
import json, glob, collections
D = "/root/deploytmp/diversity"
FILES = {"v5": [f"{D}/v5/results.jsonl"], "v5b": [f"{D}/v5b/results.jsonl"], "v5c": [f"{D}/v5c/results.jsonl"], "v5d": [f"{D}/v5d/results.jsonl"],
         "rot": sorted(glob.glob(f"{D}/eval-rot-v5*/ck*/results.jsonl"))}


def games():
    """seed -> (stream, end round, records) of every finished game with an end round (first copy of a seed wins)."""
    seen = {}
    for k, fs in FILES.items():
        for f in fs:
            for l in open(f):
                try: r = json.loads(l)
                except Exception: continue
                if r.get("error") or not r.get("finished", True) or r.get("round") is None: continue
                seen.setdefault(r["seed"], (k, r["round"], r.get("records")))
    return seen


if __name__ == "__main__":
    done = {k: set(json.load(open(f"{D}/data/{k}-done.json"))) for k in ("v5all", "v5call", "v5dall")}
    g = games(); by = collections.defaultdict(list)
    for s, (k, rd, n) in g.items(): by[k].append((s, rd, n))
    for k, L in by.items():
        c = collections.Counter(rd for _, rd, _ in L)
        ind = sum(any(s in d for d in done.values()) for s, _, _ in L)
        short = sum(rd <= 6 for _, rd, _ in L)
        print(k, len(L), "resharded", ind, "short%", round(100 * short / len(L), 1), sorted(c.items()))
