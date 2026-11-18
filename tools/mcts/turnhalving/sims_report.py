#!/usr/bin/env python3
"""Simulations per game and per second of the net seat per arm (result lines with TI4_MCTS_SPEED=1: the `speed` field; fake-opponent
seats: the `fakeopp` block), plus s/game. usage: sims_report.py RESULTS.jsonl[,..] [PREFIX ..]"""
import json, sys
from collections import defaultdict

acc = defaultdict(lambda: defaultdict(float))
for path in sys.argv[1].split(","):
    for l in open(path):
        r = json.loads(l)
        pre = r["id"].rsplit("-", 1)[0]
        if len(sys.argv) > 2 and pre not in sys.argv[2:]:
            continue
        a = acc[pre]
        a["games"] += 1
        a["secs"] += r.get("seconds", 0.0)
        for sp in r.get("speed") or []:
            if not sp:
                continue
            for k, v in sp.get("kinds", {}).items():
                a["searches"] += v[0]
                a["attempted"] += v[1]
                a["sims"] += v[2]
                a["search_s"] += v[12] / 1e9
        for f in r.get("fakeopp") or []:
            a["f_searches"] += f["searches"]
            a["f_sims"] += f["sims_per_search"] * f["searches"]
            a["f_s"] += f["ms_per_search"] * f["searches"] / 1e3
            h = f.get("halving")
            if h:
                for i, x in enumerate(h):
                    a[f"h{i}"] += x
for pre, a in sorted(acc.items()):
    g = a["games"]
    line = f"{pre:48s} games {int(g):4d}  s/game {a['secs'] / g:6.2f}"
    if a["searches"]:
        line += f"  searches/game {a['searches'] / g:6.1f}  sims/game {a['sims'] / g:8.0f}  sims/search {a['sims'] / a['searches']:6.1f}  sims/s(search time) {a['sims'] / max(a['search_s'], 1e-9):7.0f}"
    if a["f_searches"]:
        line += f"  fake searches/game {a['f_searches'] / g:6.1f}  fake sims/search {a['f_sims'] / a['f_searches']:5.1f}  fake ms/search {1e3 * a['f_s'] / a['f_searches']:6.1f}"
    if a["h0"]:
        n = a["h0"]
        line += (f"  halving per search: stage0 sims {a['h1'] / n:.1f}, extensions {a['h2'] / n:.1f}, new lines {a['h3'] / n:.1f}, ended-line skips {a['h4'] / n:.1f},"
                 f" margin drops {a['h5'] / n:.2f}, stages {a['h7'] / n:.2f}, pick != stage-0 best {a['h6'] / n:.3f}, errors {a['h8']:.0f}")
    print(line)
