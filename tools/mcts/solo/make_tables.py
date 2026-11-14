#!/usr/bin/env python3
"""Build the dummy behaviour tables from result lines that carry a `trace` (mcts_tables --trace-play).

usage: make_tables.py OUT.json RESULTS.jsonl [RESULTS2.jsonl ...]   -> OUT.json (draft / play / pass tables, see ti4_engine_search::dummy::Tables)
       make_tables.py --report RESULTS.jsonl ...                    -> readable tables on stdout (markdown)

Cards are keyed by initiative number 1..8 (1 Leadership, 2 Diplomacy, 3 Politics, 4 Construction, 5 Trade, 6 Warfare, 7 Technology, 8 Imperial).
"""
import json, sys
from collections import defaultdict

NAMES = {1: "Leadership", 2: "Diplomacy", 3: "Politics", 4: "Construction", 5: "Trade", 6: "Warfare", 7: "Technology", 8: "Imperial"}
rb = lambda r: max(1, min(6, r))


def load(paths):
    for p in paths:
        for line in open(p):
            try:
                g = json.loads(line)
            except Exception:
                continue
            if g.get("error") or not g.get("trace"):
                continue
            yield g


def build(paths):
    draft = defaultdict(lambda: [[0] * 8, [0] * 8])
    play = defaultdict(lambda: [0] * 10)
    pas = defaultdict(lambda: [0] * 12)
    n = 0
    for g in load(paths):
        n += 1
        for e in g["trace"]:
            if e["k"] == "draft":
                for key in (f"r{rb(e['r'])}|p{e['i']}", f"p{e['i']}", f"r{rb(e['r'])}", "all"):
                    for c in e["av"]:
                        draft[key][0][c - 1] += 1
                    draft[key][1][e["c"] - 1] += 1
            elif e["k"] == "menu":
                t = min(e["t"], 10 if e["a"][0] == "S" else 12) - 1
                if e["a"][0] == "S":
                    c = int(e["a"][1:])
                    for key in (f"c{c}|r{rb(e['r'])}", f"c{c}", f"all|r{rb(e['r'])}", "all"):
                        play[key][t] += 1
                elif e["a"] == "P":
                    for key in (f"r{rb(e['r'])}", "all"):
                        pas[key][t] += 1
    return n, {"draft": {k: {"off": v[0], "ch": v[1]} for k, v in draft.items()}, "play": play, "pass": pas}


def mean(c):
    s = sum(c)
    return sum((i + 1) * x for i, x in enumerate(c)) / s if s else float("nan")


def report(paths):
    n, t = build(paths)
    print(f"games with a trace: {n}\n")
    print("### First/second pick: share of each card chosen per round (pick index 0-3 = first picks, 4-7 = second picks)")
    for rnd in range(1, 7):
        row = {}
        for half, ks in (("first", range(0, 4)), ("second", range(4, 8))):
            ch = [0] * 8
            for i in ks:
                v = t["draft"].get(f"r{rnd}|p{i}")
                if v:
                    ch = [a + b for a, b in zip(ch, v["ch"])]
            tot = sum(ch)
            row[half] = (tot, [x / tot if tot else 0 for x in ch])
        print(f"r{rnd}: n={row['first'][0]} first: " + " ".join(f"{NAMES[c+1][:4]} {row['first'][1][c]:.2f}" for c in range(8)))
        print(f"    n={row['second'][0]} second: " + " ".join(f"{NAMES[c+1][:4]} {row['second'][1][c]:.2f}" for c in range(8)))
    print("\n### Own turn a card is played at: mean (n) per card and round")
    for c in range(1, 9):
        print(f"{NAMES[c]:13}", " ".join(f"r{r}: {mean(t['play'].get(f'c{c}|r{r}', [0]*10)):.2f} ({sum(t['play'].get(f'c{c}|r{r}', [0]*10))})" for r in range(1, 7)))
    print("\n### Turn at which the seat passes (1-based, passes included): mean (n) per round")
    print(" ".join(f"r{r}: {mean(t['pass'].get(f'r{r}', [0]*12)):.2f} ({sum(t['pass'].get(f'r{r}', [0]*12))})" for r in range(1, 7)))


if __name__ == "__main__":
    a = sys.argv[1:]
    if a and a[0] == "--report":
        report(a[1:])
    else:
        n, t = build(a[1:])
        json.dump(t, open(a[0], "w"))
        print(f"{n} games -> {a[0]}")
