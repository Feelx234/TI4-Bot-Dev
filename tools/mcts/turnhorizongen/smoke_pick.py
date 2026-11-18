#!/usr/bin/env python3
"""Smoke tables of docs/MCTS_TURNHORIZON_GENERATION.md: N turn-horizon tables of a make_v5e.py list made with --th-share 1 and their
paired controls (the same seeds from a list made with --th-share 0: the replaced seat plays its v5d seat), plus M alternative-net tables.
usage: smoke_pick.py TH_ALL.jsonl TH_NONE.jsonl ALT_ALL.jsonl OUTDIR [N=40] [M=20]  -> OUTDIR/th.jsonl, ctl.jsonl, alt.jsonl"""
import json, random, sys

th_all, th_none, alt_all, out = sys.argv[1:5]
n = int(sys.argv[5]) if len(sys.argv) > 5 else 40
m = int(sys.argv[6]) if len(sys.argv) > 6 else 20
r = random.Random(7)
a = [json.loads(l) for l in open(th_all)]
b = {t["seed"]: t for t in map(json.loads, open(th_none))}
th = r.sample([t for t in a if t["th_seat"] is not None], n)
ctl = []
for t in th:
    c = dict(b[t["seed"]]); c["id"] = "ctl-" + c["id"]; ctl.append(c)
    t["id"] = "th-" + t["id"]
alt = r.sample([t for t in map(json.loads, open(alt_all)) if t["alt_seats"] > 0], m)
for t in alt:
    t["id"] = "alt-" + t["id"]
for name, rows in (("th", th), ("ctl", ctl), ("alt", alt)):
    open(f"{out}/{name}.jsonl", "w").writelines(json.dumps(t) + "\n" for t in rows)
print("th", len(th), "alt-tagged among them", sum(t["alt_seats"] > 0 for t in th), "replaced", [t["th_replaced"] for t in th][:8], "... alt", len(alt))
