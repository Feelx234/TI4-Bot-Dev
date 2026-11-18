#!/usr/bin/env python3
"""Arm summaries from the bench result lines alone (docs/MCTS_FAKEOPP_DIAGNOSIS.md): searched questions per kind per game round,
net-seat actions per round, the opponents' VP, the per-round VP of the rivals, the round the net seat's lead over the best rival flips,
win split by the round-2 lead. usage: bench_summary.py BENCH.jsonl [REF ARM]"""
import json, math, sys
from collections import defaultdict

ref, arm = (sys.argv[2], sys.argv[3]) if len(sys.argv) > 3 else ("normal", "fakeopp")
rows = defaultdict(dict)
for l in open(sys.argv[1]):
    r = json.loads(l)
    a, i = r["id"].rsplit("-", 1)
    rows[int(i)][a] = r
pairs = [(v[ref], v[arm]) for v in rows.values() if ref in v and arm in v]


def mse(x):
    n = len(x)
    m = sum(x) / n
    return m, math.sqrt(sum((v - m) ** 2 for v in x) / (n - 1) / n)


def kinds(r):
    c = r["counts"][0]["by_kind"]
    return {k: v / r["round"] for k, v in c.items()}


allk = sorted({k for x, y in pairs for k in list(x["counts"][0]["by_kind"]) + list(y["counts"][0]["by_kind"])})
print(f"{len(pairs)} pairs; searched questions per game round (paired diff)")
for k in allk:
    d = [kinds(y).get(k, 0) - kinds(x).get(k, 0) for x, y in pairs]
    a = sum(kinds(x).get(k, 0) for x, _ in pairs) / len(pairs)
    b = sum(kinds(y).get(k, 0) for _, y in pairs) / len(pairs)
    m, s = mse(d)
    print(f"  {k:16s} {a:6.2f} {b:6.2f} {m:+6.2f} +- {s:.2f}")
for lab, f in (("searched", lambda r: r["counts"][0]["searched"]), ("delegated", lambda r: r["counts"][0]["delegated"]),
               ("own actions", lambda r: r["acts_total"][r["place"]])):
    d = [f(y) / y["round"] - f(x) / x["round"] for x, y in pairs]
    m, s = mse(d)
    print(f"  {lab:16s} per round {sum(f(x) / x['round'] for x, _ in pairs) / len(pairs):6.2f} {sum(f(y) / y['round'] for _, y in pairs) / len(pairs):6.2f} {m:+6.2f} +- {s:.2f}")
# VP of the net seat and the best rival at each round end; lead flips.
print("round-end VP: net / best rival / lead (net - best rival), per arm, games still running at that round")
for k in range(1, 9):
    out = []
    for side in (0, 1):
        net, riv, n = 0, 0, 0
        for pr in pairs:
            r = pr[side]
            p = r["place"]
            if r["round"] > k and len(r["vp_end"]) >= k:
                v = r["vp_end"][k - 1]
                net += v[p]
                riv += max(v[s] for s in range(4) if s != p)
                n += 1
        out.append((net / max(1, n), riv / max(1, n), n))
    print(f"  r{k}: {ref} {out[0][0]:.2f}/{out[0][1]:.2f} lead {out[0][0] - out[0][1]:+.2f} (n{out[0][2]})   {arm} {out[1][0]:.2f}/{out[1][1]:.2f} lead {out[1][0] - out[1][1]:+.2f} (n{out[1][2]})")
# Final: who wins when the arm loses; the winner's VP lead; the rivals' final VP.
for side, name in ((0, ref), (1, arm)):
    rv = [max(r["vp"][s] for s in range(4) if s != r["place"]) for r in (pr[side] for pr in pairs)]
    print(f"  {name}: best rival final VP {sum(rv) / len(rv):.2f}; rivals' total VP {sum(sum(r['vp']) - r['vp'][r['place']] for r in (pr[side] for pr in pairs)) / len(pairs):.2f}")
# win split by the round-2 lead of the arm over the reference
print("win by the arm's VP difference to the reference at the end of round 2 and 4")
for k in (2, 4):
    b = defaultdict(lambda: [0, 0, 0])
    for x, y in pairs:
        p = x["place"]
        vx = x["vp_end"][k - 1][p] if x["round"] > k else x["vp"][p]
        vy = y["vp_end"][k - 1][p] if y["round"] > k else y["vp"][p]
        d = max(-2, min(2, vy - vx))
        b[d][0] += 1
        b[d][1] += x["z"][p] == 1
        b[d][2] += y["z"][p] == 1
    for d in sorted(b):
        n, wx, wy = b[d]
        print(f"  r{k} diff {d:+d}: n={n:3d} win {ref} {100 * wx / n:5.1f} {arm} {100 * wy / n:5.1f}")
