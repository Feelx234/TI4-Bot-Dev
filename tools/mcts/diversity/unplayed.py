#!/usr/bin/env python3
"""ids of results.jsonl (errors included: a line with an id counts as done, as the binary's resume) -> unplayed table summary. usage: unplayed.py TABLES RESULTS"""
import json, re, sys
done = set(); err = 0
for l in open(sys.argv[2]):
    m = re.search(r'"id":"([^"]+)"', l)
    if m: done.add(m.group(1))
un = []; n = 0
for i, l in enumerate(open(sys.argv[1])):
    n += 1; t = json.loads(l)
    if t["id"] not in done: un.append((i, t["id"], t["seed"], t.get("est", 0)))
print("tables", n, "result ids", len(done), "unplayed", len(un))
print("first unplayed", un[0], "last", un[-1], "est worker-s", round(sum(u[3] for u in un)))
print("unplayed new18 (5,132,000-5,139,999):", sum(1 for u in un if 5132000 <= u[2] < 5140000), " older:", sum(1 for u in un if u[2] < 5132000))
