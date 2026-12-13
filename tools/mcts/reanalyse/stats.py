#!/usr/bin/env python3
"""stats.py STATS.jsonl [MORE.jsonl..]: per tree kind (and recorded budget) of the relabelled rows: count, seconds per row, mean KL(new || old),
KL(old || new), total variation, how often the argmax changes and how often the new argmax differs from the option played (docs/MCTS_REANALYSE.md)."""
import json, sys, collections
rows = [json.loads(l) for p in sys.argv[1:] for l in open(p) if l.strip()]
games = len({r["seed"] for r in rows})


def table(key, title):
    g = collections.defaultdict(list)
    for r in rows:
        g[key(r)].append(r)
    print(f"{title:26} {'n':>6} {'/game':>6} {'s/row':>6} {'KL(n||o)':>8} {'KL(o||n)':>8} {'TV':>6} {'top1 chg':>8} {'new!=played':>11} {'cand diff':>9}")
    for k in sorted(g, key=str):
        v = g[k]; n = len(v); m = lambda f: sum(f(r) for r in v) / n
        print(f"{str(k):26} {n:6} {n / max(games, 1):6.2f} {m(lambda r: r['s']):6.3f} {m(lambda r: r['kl']):8.4f} {m(lambda r: r['klr']):8.4f} {m(lambda r: r['tv']):6.3f} "
              f"{100 * m(lambda r: r['ot'] != r['nt']):7.1f}% {100 * m(lambda r: r['nt'] != r['pl']):10.1f}% {100 * m(lambda r: r['cd']):8.1f}%")


print(f"{len(rows)} rows, {games} games, {sum(r['s'] for r in rows):.0f} search-s ({sum(r['s'] for r in rows) / max(games, 1):.1f} s per game)")
table(lambda r: r["kind"], "kind")
table(lambda r: (r["kind"], r["old"], r["new"]), "kind, old->new sims")
