#!/usr/bin/env python3
"""Report of fakeopp_probe (docs/MCTS_FAKE_OPPONENT_SEARCH.md): agreement of the fake-opponent search with the normal search on recorded
action-phase roots, and the realized VP gained over the round by both choices from paired forks with the real opponents.
usage: probe_report.py PROBE.jsonl [...]"""
import json, math, sys
from collections import defaultdict

roots = []
for p in sys.argv[1:]:
    for l in open(p):
        r = json.loads(l)
        if "game_done" in r or "error" in r or not r.get("normal") or not r.get("fake"):
            continue
        roots.append(r)


def mse(xs):
    n = len(xs)
    if n == 0:
        return float("nan"), float("nan")
    m = sum(xs) / n
    return m, (math.sqrt(sum((x - m) ** 2 for x in xs) / (n - 1) / n) if n > 1 else float("nan"))


print(f"roots {len(roots)}; the fake-opponent search picks another option than the normal search in {100 * sum(not r['same'] for r in roots) / max(1, len(roots)):.1f} %")
by = defaultdict(list)
for r in roots:
    by[r["kind"]].append(r)
    by[f"round {min(r['round'], 6)}{'+' if r['round'] >= 6 else ''}"].append(r)
for k in sorted(by):
    v = by[k]
    print(f"  {k:10s} n={len(v):4d} differ {100 * sum(not r['same'] for r in v) / len(v):5.1f} %")
ms_n = [r["normal"]["ms"] for r in roots]
ms_f = [r["fake"]["ms"] for r in roots]
sims_n = [r["normal"]["sims"] for r in roots]
sims_f = [r["fake"]["sims"] for r in roots]
print(f"cost per search: normal {sum(ms_n) / len(ms_n):.0f} ms, {sum(sims_n) / len(sims_n):.1f} sims ({sum(sims_n) / (sum(ms_n) / 1e3):.0f} sims/s incl. the root eval); "
      f"fake {sum(ms_f) / len(ms_f):.0f} ms, {sum(sims_f) / len(sims_f):.1f} sims ({sum(sims_f) / (sum(ms_f) / 1e3):.1f} sims/s)")
fs = [r["fake_search"] for r in roots]
print(f"fake search: own turns per simulation {sum(f['own_turns_per_leaf'] for f in fs) / len(fs):.2f}, own questions answered below the tree per simulation "
      f"{sum(f['own_roll_per_leaf'] for f in fs) / len(fs):.1f}, share reaching the round's end {sum(f['share_horizon'] for f in fs) / len(fs):.3f} (game end {sum(f['share_end'] for f in fs) / len(fs):.3f}), "
      f"fake turns per simulation {[round(sum(f['fake_turns_per_leaf'][i] for f in fs) / len(fs), 2) for i in range(5)]} (tactical, s1, s2, other, pass)")
# Realized VP over the round, paired per salt then averaged per root.
for metric in ("gain", "margin"):
    d_root = []
    an, af = [], []
    for r in roots:
        arms = {a["arm"]: a for a in r.get("arms", [])}
        if "normal" not in arms or "fake" not in arms:
            continue
        n, f = arms["normal"][metric], arms["fake"][metric]
        k = min(len(n), len(f))
        if k == 0:
            continue
        d_root.append(sum(f[:k]) / k - sum(n[:k]) / k)
        an.append(sum(n[:k]) / k)
        af.append(sum(f[:k]) / k)
    m, se = mse(d_root)
    print(f"differing roots with continuations: {len(d_root)}; realized VP {metric} over the round: normal pick {sum(an) / max(1, len(an)):.3f}, fake pick {sum(af) / max(1, len(af)):.3f}, "
          f"fake - normal {m:+.3f} +- {se:.3f} (per root, paired salts)")
    if metric == "gain":
        better = sum(1 for x in d_root if x > 0)
        worse = sum(1 for x in d_root if x < 0)
        print(f"  per root: fake better {better}, worse {worse}, equal {len(d_root) - better - worse}")
# Calibration: the fake search's predicted mean gain of its pick vs the realized gain of that pick.
pred, real = [], []
for r in roots:
    arms = {a["arm"]: a for a in r.get("arms", [])}
    f = r["fake"]
    try:
        j = f["cands"].index(f["option"])
    except ValueError:
        continue
    q = f["q"][j]
    if q is None or "fake" not in arms or not arms["fake"]["gain"]:
        continue
    pred.append(q)
    real.append(sum(arms["fake"]["gain"]) / len(arms["fake"]["gain"]))
if pred:
    print(f"fake search's predicted VP gain of its pick {sum(pred) / len(pred):.3f} vs realized with real opponents {sum(real) / len(real):.3f} (n={len(pred)})")
