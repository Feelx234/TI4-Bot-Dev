#!/usr/bin/env python3
"""Time-matched report of the turn-horizon firming bench (docs/MCTS_TURN_HORIZON_FIRMING.md).

usage: firm_report.py DIR [REF ..]   (DIR holds one <arm>.jsonl per arm, ids "<arm>-<i>"; REF: reference arms, default
normal-search-budget-128-32 normal-search-budget-256-64)
Per arm: games, errors, s/game (wall), cpu s/game (the game thread's CPU time, `cpu_s`: less sensitive to the box load), net-seat searches/game, simulations per game (normal searches from the `speed` field, fake-opponent
searches from the `fakeopp` block), simulations per second of search time, fake-search re-hit share (1 - fresh leaves / simulations)
and fresh leaves per search; then per reference the paired differences (arm - ref, +- SE) of win, win by round 5/6/7, VP after rounds
2-5, end round and s/game over the seeds both finished without error."""
import glob, json, math, os, sys
from collections import defaultdict

d = sys.argv[1]
refs = sys.argv[2:] or ["normal-search-budget-128-32", "normal-search-budget-256-64"]
arms = {}
for f in sorted(glob.glob(os.path.join(d, "*.jsonl"))):
    name = os.path.basename(f)[:-6]
    if name.startswith(("t-", "answers-")):
        continue
    rows = {}
    for l in open(f):
        r = json.loads(l)
        rows[int(r["id"].rsplit("-", 1)[1])] = r
    arms[name] = rows


def metrics(r):
    p = r["place"]
    vp = r["vp"][p]
    rnd = r["round"]
    win = 1.0 if r.get("z", [0] * 4)[p] == 1.0 and r.get("finished") else 0.0
    ve = r.get("vp_end") or []
    m = {"win": 100 * win, "win_by5": 100 * win * (rnd <= 5), "win_by6": 100 * win * (rnd <= 6), "win_by7": 100 * win * (rnd <= 7),
         "round": rnd, "secs": r.get("seconds", 0.0), "cpu": r.get("cpu_s", 0.0)}
    for k in (2, 3, 4, 5):
        m[f"vp_r{k}"] = (ve[k - 1][p] if len(ve) >= k and any(ve[k - 1]) else vp) if rnd > k else vp
    return m


def sims(rows):
    a = defaultdict(float)
    for r in rows.values():
        a["games"] += 1
        a["secs"] += r.get("seconds", 0.0)
        a["cpu"] += r.get("cpu_s", 0.0)
        for sp in r.get("speed") or []:
            for v in (sp or {}).get("kinds", {}).values():
                a["searches"] += v[0]
                a["sims"] += v[2]
                a["search_s"] += v[12] / 1e9
        for f in r.get("fakeopp") or []:
            s = f["searches"]
            a["f_searches"] += s
            a["f_sims"] += f["sims_per_search"] * s
            a["f_s"] += f["ms_per_search"] * s / 1e3
            a["f_leaves"] += f["leaves"]
            a["f_rehits"] += f.get("rehits_per_search", 0.0) * s
            a["f_resampled"] += f.get("resampled_per_search", 0.0) * s
    return a


KEYS = ["win", "win_by5", "win_by6", "win_by7", "vp_r2", "vp_r3", "vp_r4", "vp_r5", "round", "secs", "cpu"]
print(f"{'arm':44s} {'games':>5s} {'err':>3s} {'s/game':>6s} {'cpu/g':>6s} {'srch/g':>6s} {'sims/g':>7s} {'sims/s':>6s} {'fake':>24s}")
for name, rows in arms.items():
    a = sims(rows)
    g = a["games"]
    errs = sum(1 for r in rows.values() if r.get("error"))
    # The `speed` kinds count every searched decision of the seat, fake-opponent ones included (their simulations too).
    line = f"{name:44s} {int(g):5d} {errs:3d} {a['secs'] / g:6.2f} {a['cpu'] / g:6.2f} {a['searches'] / g:6.1f} {a['sims'] / g:7.0f} {a['sims'] / max(a['search_s'], 1e-9):6.0f}"
    if a["f_searches"]:
        fs = a["f_searches"]
        line += (f"  fake: {fs / g:.1f} searches/g, {a['f_sims'] / fs:.1f} sims/search, {1e3 * a['f_s'] / fs:.1f} ms/search,"
                 f" {a['f_sims'] / max(a['f_s'], 1e-9):.0f} sims/s, fresh leaves/search {a['f_leaves'] / fs:.1f},"
                 f" re-hit share {1 - a['f_leaves'] / max(a['f_sims'], 1e-9):.3f}")
        if a["f_rehits"]:
            line += f" (counted {a['f_rehits'] / max(a['f_sims'], 1e-9):.3f}, resampled/search {a['f_resampled'] / fs:.1f})"
    print(line)


def se(x):
    n = len(x)
    m = sum(x) / n
    return m, math.sqrt(sum((v - m) ** 2 for v in x) / (n - 1) / n) if n > 1 else float("nan")


for ref in refs:
    if ref not in arms:
        continue
    print(f"\npaired vs {ref}: arm - ref (+- SE)")
    print(f"{'arm':44s} {'n':>4s} " + " ".join(f"{k:>13s}" for k in KEYS))
    base = {k: se([metrics(r)[k] for r in arms[ref].values() if not r.get("error")])[0] for k in KEYS}
    print(f"{ref + ' (level)':44s} {len(arms[ref]):4d} " + " ".join(f"{base[k]:13.2f}" for k in KEYS))
    for name, rows in arms.items():
        if name == ref:
            continue
        common = [i for i in rows if i in arms[ref] and not rows[i].get("error") and not arms[ref][i].get("error")]
        if len(common) < 2:
            continue
        cells = []
        for k in KEYS:
            m, s = se([metrics(rows[i])[k] - metrics(arms[ref][i])[k] for i in common])
            cells.append(f"{m:+7.2f}±{s:5.2f}")
        print(f"{name:44s} {len(common):4d} " + " ".join(f"{c:>13s}" for c in cells))
