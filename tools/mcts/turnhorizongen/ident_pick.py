#!/usr/bin/env python3
"""Pick N tables of the live v5d list for the identity check of a new generator binary (docs/MCTS_TURNHORIZON_GENERATION.md):
no fakeopp seat, cheap (est <= MAXEST), spread over the table types; ids prefixed with 'ident-' so they never clash with the stream.
usage: ident_pick.py LIVE_TABLES.jsonl OUT.jsonl [N=20] [MAXEST=40]"""
import collections, json, random, sys

src, out = sys.argv[1], sys.argv[2]
n = int(sys.argv[3]) if len(sys.argv) > 3 else 20
maxest = float(sys.argv[4]) if len(sys.argv) > 4 else 40
rows = [json.loads(l) for l in open(src)]
rows = [t for t in rows if not any("fakeopp" in s for s in t["seats"]) and t.get("est", 0) <= maxest]
by = collections.defaultdict(list)
for t in rows:
    by[(t["type"], t["sub"])].append(t)
r = random.Random(20261118)
pick = []
keys = sorted(by)
while len(pick) < n:
    for k in keys:
        if len(pick) < n and by[k]:
            pick.append(by[k].pop(r.randrange(len(by[k]))))
for t in pick:
    t["id"] = "ident-" + t["id"]
open(out, "w").writelines(json.dumps(t) + "\n" for t in pick)
print(collections.Counter((t["type"], t["sub"]) for t in pick))
