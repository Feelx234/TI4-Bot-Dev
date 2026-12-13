#!/usr/bin/env python3
"""h2h_stat.py RESULTS.jsonl...: for each mk_h2h.py result file: games, win share of the net's two seats (50 % = equal to W5f), 95 % interval, mean VP of the
net seats minus the W5f seats."""
import json, sys

for p in sys.argv[1:]:
    s, d = [], []
    for l in open(p):
        r = json.loads(l)
        if r.get("z") is None:
            continue
        a = r["place"]; seats = (a, a + 2)
        s.append(sum(r["z"][q] for q in seats))
        if r.get("vp"):
            d.append(sum(r["vp"][q] for q in seats) / 2 - sum(r["vp"][q] for q in range(4) if q not in seats) / 2)
    n = len(s); m = sum(s) / n
    sd = (sum((x - m) ** 2 for x in s) / (n - 1)) ** 0.5
    vm = sum(d) / len(d)
    vs = (sum((x - vm) ** 2 for x in d) / (len(d) - 1)) ** 0.5 / len(d) ** 0.5
    print(f"{p.split('/')[-1]:36} n={n:5d} net-seat win share {100 * m:5.1f} % +- {196 * sd / n ** 0.5:.1f}   VP diff {vm:+.2f} +- {1.96 * vs:.2f}")
