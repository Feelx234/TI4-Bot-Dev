#!/usr/bin/env python3
"""Realism check of the dummies vs real seats from traces: solo_check.py SOLO_TRACE.jsonl REAL_TRACE.jsonl [--paired OTHER_SOLO_TRACE.jsonl].
Pass turn and tactical actions by round (real seats vs dummies), card shares held by dummies vs real seats, and (with --paired) how often two
different nets on the same seed see the same dummy picks / play turns / pass turns."""
import json, sys
from collections import defaultdict, Counter
N = {1: "Lead", 2: "Dipl", 3: "Poli", 4: "Cons", 5: "Trad", 6: "Warf", 7: "Tech", 8: "Impe"}

def games(path):
    for l in open(path):
        g = json.loads(l)
        if g.get("trace") and not g.get("error"): yield g

def seatrounds(g, seats):
    d = defaultdict(lambda: {"pass": None, "acts": 0, "cards": []})
    for e in g["trace"]:
        if e["k"] == "menu" and e["s"] in seats:
            x = d[(e["r"], e["s"])]
            if e["a"] == "P": x["pass"] = e["t"]
            else: x["acts"] += 1
            if e["a"][0] == "S": x["cards"].append((int(e["a"][1:]), e["t"]))
    return d

def stats(paths, actual_only=None):
    by = defaultdict(list); held = defaultdict(Counter); n = defaultdict(int)
    for p in paths:
        for g in games(p):
            seats = {0} if actual_only == "actual" else ({1, 2, 3} if actual_only == "dummy" else {0, 1, 2, 3})
            for (r, s), x in seatrounds(g, seats).items():
                if x["pass"] is None: continue
                rb = min(r, 6)
                by[rb].append((x["pass"], x["acts"] - len(x["cards"])))
                n[rb] += 1
                for c, _ in x["cards"]: held[rb][c] += 1
    return by, held, n

if __name__ == "__main__":
    solo, real = sys.argv[1], sys.argv[2]
    for name, (by, held, n) in (("real net seats", stats([real])), ("dummies", stats([solo], "dummy")), ("actual seat (solo net)", stats([solo], "actual"))):
        print(f"\n{name}: mean pass turn / tactical actions before the pass, by round (n seat-rounds)")
        print(" ".join(f"r{r}: {sum(a for a, _ in v)/len(v):.2f}/{sum(b for _, b in v)/len(v):.2f} ({len(v)})" for r, v in sorted(by.items())))
        print("card share per seat-round (rounds pooled):", {N[c]: round(sum(h[c] for h in held.values()) / max(1, sum(n.values())), 3) for c in range(1, 9)})
    if "--paired" in sys.argv:
        other = sys.argv[sys.argv.index("--paired") + 1]
        A = {g["seed"]: g for g in games(solo)}; B = {g["seed"]: g for g in games(other)}
        same = tot = 0; ps = pt = 0; cs = ct = 0
        for sd in set(A) & set(B):
            da = {(e["r"], e["i"]): e for e in A[sd]["trace"] if e["k"] == "draft" and e["s"] != 0}
            db = {(e["r"], e["i"]): e for e in B[sd]["trace"] if e["k"] == "draft" and e["s"] != 0}
            for k in set(da) & set(db):
                if da[k]["av"] == db[k]["av"]:
                    tot += 1; same += da[k]["c"] == db[k]["c"]
            pa = {(r, s): x["pass"] for (r, s), x in seatrounds(A[sd], {1, 2, 3}).items()}
            pb = {(r, s): x["pass"] for (r, s), x in seatrounds(B[sd], {1, 2, 3}).items()}
            for k in set(pa) & set(pb): pt += 1; ps += pa[k] == pb[k]
        print(f"\npaired nets, same seed: dummy draft picks equal when the available set is equal: {same}/{tot} = {same/max(1,tot):.2f}; pass turns equal in the same (round, seat): {ps}/{pt} = {ps/max(1,pt):.2f}")
