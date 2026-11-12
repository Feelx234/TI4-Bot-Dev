#!/usr/bin/env python3
"""Progress / final counts of the te redo generation: games, records, per (bot, budget) cell: games containing it and search seats."""
import collections, json
D = "/root/deploytmp/te-redo/gen"
tab = {}
for l in open(f"{D}/tables.jsonl"):
    d = json.loads(l); tab[d["id"]] = d
games = recs = err = unf = 0
secs = 0.0
seats, ing, types = collections.Counter(), collections.Counter(), collections.Counter()
rounds = []
sup = 0
for l in open(f"{D}/results.jsonl"):
    r = json.loads(l)
    if r.get("error") or "z" not in r:
        err += 1
        continue
    t = tab[r["id"]]
    games += 1; recs += r.get("records", 0); secs += r["seconds"]
    unf += 0 if r.get("finished") else 1
    types[t["type"]] += 1
    rounds.append(r["round"])
    sup += sum(abs(x) for x in r.get("support_vp", []))
    for c in t["cells"]:
        seats[c] += 1
    for c in set(t["cells"]):
        ing[c] += 1
print(f"games {games} (errors {err}, unfinished {unf}), records {recs}, worker-seconds {secs:.0f} ({secs/max(games,1):.1f}/game), mean round {sum(rounds)/max(len(rounds),1):.2f}, support vp total {sup}")
print("types", dict(types))
print("cell  games-with-cell  seats")
for c in sorted(seats):
    print(f"{c:14s} {ing[c]:6d} {seats[c]:6d}")
