#!/usr/bin/env python3
"""docs/MCTS_STRONGDATA.md: bench summaries, paired by seed against references.

    summarize.py KIND N REF [ARM...]     (files bench/<KIND><N>-<NAME>.jsonl; first name = the reference of the paired columns)
    summarize.py h2h N ARM...            (win share of the arm's 2 seats against 2 W5f seats; 50 % = equal)
Per arm: games, win %, VP, margin (own VP - best other VP), fast-round metrics (share of ALL games won by round 6; win rate in games that
ended by round 6 / later; mean last round); paired vs REF (common seeds): win, VP, margin, won-by-R6, length +- SE.
"""
import json, math, sys

O = "/root/deploytmp/strongdata-target/bench"


def load(kind, n, name):
    d = {}
    for l in open(f"{O}/{kind}{n}-{name}.jsonl"):
        try: r = json.loads(l)
        except Exception: continue
        if r.get("error") or not r.get("finished", True) or "vp" not in r: continue
        mine = r.get("mine") or [r["place"]]; vp = r["vp"]; z = r.get("z") or [0] * 4
        if kind == "h2h":
            d[r["seed"]] = {"win": sum(z[s] for s in mine), "round": r["round"]}
            continue
        p = r["place"]
        d[r["seed"]] = {"win": z[p], "vp": vp[p], "margin": vp[p] - max(v for i, v in enumerate(vp) if i != p), "round": r["round"],
                        "r6win": z[p] if r["round"] <= 6 else 0.0}
    return d


def mean_se(x):
    n = len(x); m = sum(x) / n
    sd = math.sqrt(sum((v - m) ** 2 for v in x) / (n - 1)) if n > 1 else 0.0
    return m, sd / math.sqrt(n)


def row(name, d):
    g = list(d.values()); n = len(g)
    early = [x["win"] for x in g if x["round"] <= 6]; late = [x["win"] for x in g if x["round"] > 6]
    w, ws = mean_se([x["win"] for x in g])
    return (f"| {name} | {n} | {100 * w:.1f} +- {100 * ws:.1f} | {sum(x['vp'] for x in g) / n:.2f} | {sum(x['margin'] for x in g) / n:+.2f} | "
            f"{100 * sum(x['r6win'] for x in g) / n:.1f} | {100 * sum(early) / max(1, len(early)):.1f} ({len(early)}) | {100 * sum(late) / max(1, len(late)):.1f} ({len(late)}) | "
            f"{sum(x['round'] for x in g) / n:.2f} |")


def paired(name, a, ref):
    s = sorted(set(a) & set(ref)); out = [f"| {name} - ref | {len(s)} |"]
    for k, sc in (("win", 100), ("vp", 1), ("margin", 1), ("r6win", 100), ("round", 1)):
        m, se = mean_se([(a[x][k] - ref[x][k]) * sc for x in s])
        out.append(f" {m:+.2f} +- {se:.2f} |")
    return "".join(out)


if __name__ == "__main__":
    kind, n = sys.argv[1], sys.argv[2]
    if kind == "h2h":
        print("| arm (2 seats) vs W5f (2 seats) | games | win share of the arm's seats |\n|---|---|---|")
        for name in sys.argv[3:]:
            d = load(kind, n, name); m, se = mean_se([x["win"] / 1.0 for x in d.values()])
            print(f"| {name} | {len(d)} | {100 * m:.1f} % +- {100 * se:.1f} |")
        sys.exit()
    names = sys.argv[3:]; data = {x: load(kind, n, x) for x in names}
    print("| net | games | win % | VP | margin | won by R6 (% of all) | win % if ended <= R6 (n) | win % if later (n) | mean last round |\n|---|---|---|---|---|---|---|---|---|")
    for x in names: print(row(x, data[x]))
    print(f"\n| paired vs {names[0]} | seeds | win (pp) | VP | margin | won by R6 (pp) | last round |\n|---|---|---|---|---|---|---|")
    for x in names[1:]: print(paired(x, data[x], data[names[0]]))
