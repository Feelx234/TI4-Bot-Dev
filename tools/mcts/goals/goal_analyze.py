#!/usr/bin/env python3
"""Summarise a goal-bench result file: win share, VP, seconds, errors, goal counters, and the monitor head's metric per round
(tested seat vs the mean of the three rule seats).   goal_analyze.py RES.jsonl [METRIC=planets]"""
import json, sys, collections

rows = [json.loads(l) for l in open(sys.argv[1])]
metric = sys.argv[2] if len(sys.argv) > 2 else "planets"
n = len(rows)
err = sum(1 for r in rows if r.get("error"))
win = sum(r["z"][r["place"]] for r in rows if "z" in r) / max(1, n)
vp = sum(r["vp"][r["place"]] for r in rows if "vp" in r) / max(1, n)
rvp = sum(sum(v for i, v in enumerate(r["vp"]) if i != r["place"]) / 3 for r in rows if "vp" in r) / max(1, n)
sec = sum(r.get("seconds", 0) for r in rows) / max(1, n)
print(f"games {n}  errors {err}  win share {100*win:.1f} %  VP {vp:.2f} (rule seats {rvp:.2f})  s/game {sec:.1f}")
g = collections.Counter()
for r in rows:
    for rep in ((r.get("goal") or [])[r["place"]:r["place"] + 1] or [[]])[0]:
        for k in ("covered", "goal_decisions", "differs_from_rule", "ties", "fails"):
            g[k] += rep[k]
        g["secs"] += rep["secs"]
        g["from"] += rep["from"]
if g:
    print("goal per game: " + "  ".join(f"{k} {v/n:.1f}" for k, v in g.items()))
per = collections.defaultdict(lambda: [0.0, 0.0, 0])
for r in rows:
    m = r.get("monitor")
    if not m or "place" not in r:
        continue
    p = r["place"]
    pts = m["rounds"] + [[len(m["rounds"]) + 1, m["end"]]]
    for rd, s in pts:
        mine = s[p].get(metric, 0)
        others = sum(s[i].get(metric, 0) for i in range(4) if i != p) / 3
        a = per[rd]
        a[0] += mine; a[1] += others; a[2] += 1
if per:
    print(f"{metric} at the start of round (end: final), tested seat / rule seats mean:")
    for rd in sorted(per):
        a = per[rd]
        print(f"  {rd:>3}: {a[0]/a[2]:.2f} / {a[1]/a[2]:.2f}  (n {a[2]})")
