#!/usr/bin/env python3
"""Paired report of the fake-opponent search bench (docs/MCTS_FAKE_OPPONENT_SEARCH.md).

usage: bench_report.py RESULTS.jsonl [REF_PREFIX ARM_PREFIX]   (ids "<prefix>-<i>", same seed per i; default prefixes normal, fakeopp)
Per arm: net win %, win by round 5/6/7, net VP, VP after rounds 2-5, VP gained per round (rounds 1-5, from vp_end), end round,
s/game; paired differences arm - reference with +- SE over the seeds both arms finished without error. Fake-search counters summed."""
import json, math, sys
from collections import defaultdict

path = sys.argv[1]
ref_p, arm_p = (sys.argv[2], sys.argv[3]) if len(sys.argv) > 3 else ("normal", "fakeopp")
rows = defaultdict(dict)
for l in open(path):
    r = json.loads(l)
    pre, i = r["id"].rsplit("-", 1)
    rows[int(i)][pre] = r


def metrics(r):
    p = r["place"]
    vp = r["vp"][p]
    rnd = r["round"]
    win = 1.0 if r.get("z", [0] * 4)[p] == 1.0 and r.get("finished") else 0.0
    ve = r.get("vp_end") or []
    after = {}
    for k in (2, 3, 4, 5):
        # vp_end[k-1] holds the VP at the end of round k; a game that ended earlier keeps its final VP.
        after[k] = (ve[k - 1][p] if len(ve) >= k and any(ve[k - 1]) else vp) if rnd > k else vp
    gains = []
    prev = 0
    for k in range(1, 6):
        if rnd > k and len(ve) >= k:
            gains.append(ve[k - 1][p] - prev)
            prev = ve[k - 1][p]
    m = {"win": 100 * win, "vp": vp, "round": rnd, "secs": r.get("seconds", 0.0),
         "win_by5": 100 * win * (rnd <= 5), "win_by6": 100 * win * (rnd <= 6), "win_by7": 100 * win * (rnd <= 7),
         "vp_per_round_r1_5": sum(gains) / len(gains) if gains else float("nan")}
    for k, v in after.items():
        m[f"vp_after_r{k}"] = v
    m["ended_by6"] = 1.0 if rnd <= 6 else 0.0
    return m


pairs = [(v[ref_p], v[arm_p]) for i, v in sorted(rows.items()) if ref_p in v and arm_p in v and not v[ref_p].get("error") and not v[arm_p].get("error")]
errs = {p: sum(1 for v in rows.values() if p in v and v[p].get("error")) for p in (ref_p, arm_p)}
print(f"{path}: {len(pairs)} paired seeds (errors {errs})")
keys = ["win", "win_by5", "win_by6", "win_by7", "vp", "vp_after_r2", "vp_after_r3", "vp_after_r4", "vp_after_r5", "vp_per_round_r1_5", "round", "secs"]
print(f"{'metric':22s} {ref_p:>10s} {arm_p:>10s} {'diff':>9s} {'+-SE':>7s}")
for k in keys:
    a = [metrics(x)[k] for x, _ in pairs]
    b = [metrics(y)[k] for _, y in pairs]
    d = [y - x for x, y in zip(a, b) if not (math.isnan(x) or math.isnan(y))]
    if not d:
        continue
    n = len(d)
    md = sum(d) / n
    se = math.sqrt(sum((x - md) ** 2 for x in d) / (n - 1) / n) if n > 1 else float("nan")
    ma = sum(x for x in a if not math.isnan(x)) / max(1, sum(1 for x in a if not math.isnan(x)))
    mb = sum(x for x in b if not math.isnan(x)) / max(1, sum(1 for x in b if not math.isnan(x)))
    print(f"{k:22s} {ma:10.3f} {mb:10.3f} {md:+9.3f} {se:7.3f}")
# Wins split by the reference game's end round (ended by round 6 / later).
for lab, f in (("ended_by6(ref)", lambda r: r["round"] <= 6), ("ended_later(ref)", lambda r: r["round"] > 6)):
    sub = [(x, y) for x, y in pairs if f(x)]
    if len(sub) > 1:
        d = [metrics(y)["win"] - metrics(x)["win"] for x, y in sub]
        md = sum(d) / len(d)
        se = math.sqrt(sum((v - md) ** 2 for v in d) / (len(d) - 1) / len(d))
        print(f"win in games {lab:18s} n={len(sub)}: {sum(metrics(x)['win'] for x, _ in sub) / len(sub):.1f} -> {sum(metrics(y)['win'] for _, y in sub) / len(sub):.1f}  diff {md:+.1f} +- {se:.1f}")
tot = defaultdict(float)
nf = 0
for _, y in pairs:
    for f in y.get("fakeopp", []):
        nf += 1
        for k in ("searches", "leaves"):
            tot[k] += f.get(k, 0)
        s = f.get("searches", 0)
        lv = f.get("leaves", 0)
        tot["sims"] += f.get("sims_per_search", 0) * s
        tot["ms"] += f.get("ms_per_search", 0) * s
        tot["own_turns"] += f.get("own_turns_per_leaf", 0) * lv
        tot["horizon"] += f.get("share_horizon", 0) * lv
        tot["differs"] += f.get("differs_from_halving", 0) * s
        tot["gain"] += f.get("mean_gain", 0) * lv
if tot["searches"]:
    s, lv = tot["searches"], max(1, tot["leaves"])
    print(f"fake searches: {s / max(1, nf):.0f} per game, {tot['sims'] / s:.1f} sims and {tot['ms'] / s:.0f} ms per search, {tot['sims'] / (tot['ms'] / 1e3):.1f} sims/s; "
          f"own turns per simulation {tot['own_turns'] / lv:.2f}, share of simulations reaching the round's end {tot['horizon'] / lv:.3f}, "
          f"mean VP gained per leaf {tot['gain'] / lv:.2f}, pick differs from the halving pick in {100 * tot['differs'] / s:.1f} %")
