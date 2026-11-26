#!/usr/bin/env python3
"""bench_arm.py NAME NET.t4w [WORKERS=3]: the 960-seed bench of loop5k b960-*-H (docs/MCTS_REANALYSE.md): seeds 1,000,000.., the net at place
(i/24)%4 at 64/16 m 8 Gumbel 0 lead=product hgate=1 reach=1, three rule bots version 9 (leaders + heuristics on, leadership_multi, no Support
trades), te cards. Rows: /root/deploytmp/reanalyse/bench/b960-NAME-H.jsonl; prints the win share and the paired difference to b960-w5f-H.
Env BENCH=S2 (docs/MCTS_REANALYSE3.md): the same tables against loop5d b960-w5f-S2 (current bin), rows in /root/deploytmp/reanalyse3/bench/*-S2."""
import json, os, subprocess, sys
NAME, NET = sys.argv[1], sys.argv[2]; W = sys.argv[3] if len(sys.argv) > 3 else "3"
S = os.environ.get("BENCH", "H")
B = "/root/deploytmp/reanalyse/bench" if S == "H" else "/root/deploytmp/reanalyse3/bench"; os.makedirs(B, exist_ok=True)
BASE = "/root/deploytmp/diversity/loop5k/b960-w5f-H.jsonl" if S == "H" else "/root/deploytmp/diversity/loop5d/b960-w5f-S2.jsonl"
res, tb = f"{B}/b960-{NAME}-{S}.jsonl", f"{B}/b960-{NAME}-{S}.tables.jsonl"
rows = []
for i in range(960):
    p = (i // 24) % 4; seats = ["rule"] * 4; seats[p] = f"mcts:net={NET},sims=64/16,m=8,gumbel=0,lead=product,hgate=1,reach=1"
    rows.append({"id": f"b960-{NAME}-{i}", "seed": 1000000 + i, "place": p, "seats": seats, "players": ["x"] * 4, "group": "a", "mine": [p]})
open(tb, "w").writelines(json.dumps(r) + "\n" for r in rows)
subprocess.run(["nice", "-n", "10", "/root/deploytmp/diversity/bin/mcts_tables", "--tables", tb, "--out", res, "--workers", W, "--bot-version", "9", "--no-support-trade",
                "--game-timeout", "1200", "--max-decisions", "15000", "--rule-leadership-multi"], env=dict(os.environ, TI4_MCTS_CARD_SET="te", TI4_REACH_CACHE="1"),
               stderr=open(res + ".log", "a"), check=True)


def wins(path):
    out = {}
    for l in open(path):
        r = json.loads(l)
        if r.get("z") is not None:
            out[r["seed"]] = r["z"][r["place"]]
    return out


a, base = wins(res), wins(BASE)
common = sorted(set(a) & set(base))
d = [a[s] - base[s] for s in common]
n = len(d); m = sum(d) / n; sd = (sum((x - m) ** 2 for x in d) / (n - 1)) ** 0.5
vp = lambda path: {r["seed"]: r["vp"][r["place"]] for r in map(json.loads, open(path)) if r.get("vp")}
va, vb = vp(res), vp(BASE)
cv = sorted(set(va) & set(vb))
print(f"mean VP {sum(va[s] for s in cv) / len(cv):.2f} vs W5f-{S} {sum(vb[s] for s in cv) / len(cv):.2f} on {len(cv)} seeds")
print(f"{NAME}: {100 * sum(a.values()) / len(a):.1f} % of {len(a)}; W5f-{S} on the same seeds {100 * sum(base[s] for s in common) / n:.1f} %; paired diff {100 * m:+.1f} +- {100 * 1.96 * sd / n ** 0.5:.1f}")
