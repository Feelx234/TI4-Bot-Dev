#!/usr/bin/env python3
"""One line per fakeopp_probe output: search cost (ms, simulations/s), depth, time split, and the probe advantage and planned-minus-realized
bias. usage: probe_cost.py [--max-seed S] PROBE.jsonl ..."""
import json, math, sys

args = sys.argv[1:]
max_seed = None
if args and args[0] == "--max-seed":
    max_seed = int(args[1]); args = args[2:]
for p in args:
    rows = [json.loads(l) for l in open(p)]
    rs = [r for r in rows if r.get("fake") and r.get("normal") and (max_seed is None or r["seed"] < max_seed)]
    fs = [r["fake_search"] for r in rs]
    S = sum(f["searches"] for f in fs)
    sims = sum(f["sims_per_search"] * f["searches"] for f in fs)
    ms = sum(f["ms_per_search"] * f["searches"] for f in fs)
    lv = sum(f["leaves"] for f in fs) or 1
    w = lambda k: sum(f.get(k, 0) * f["leaves"] for f in fs) / lv
    ws = lambda k: sum(f.get(k, 0) * f["ms_per_search"] for f in fs) / ms
    d, bias = [], []
    for r in rs:
        a = {x["arm"]: x for x in r["arms"]}
        if "normal" in a and "fake" in a and a["normal"]["gain"] and a["fake"]["gain"]:
            k = min(len(a["normal"]["gain"]), len(a["fake"]["gain"]))
            d.append(sum(a["fake"]["gain"][:k]) / k - sum(a["normal"]["gain"][:k]) / k)
            j = r["fake"]["cands"].index(r["fake"]["option"])
            q = r["fake"]["q"][j]
            if q is not None:
                bias.append(q - sum(a["fake"]["gain"]) / len(a["fake"]["gain"]))
    m = sum(d) / len(d) if d else float("nan")
    se = math.sqrt(sum((x - m) ** 2 for x in d) / (len(d) - 1) / len(d)) if len(d) > 1 else float("nan")
    nms = sum(r["normal"]["ms"] for r in rs) / len(rs)
    print(f"{p}: roots {len(rs)}, differ {100 * sum(not r['same'] for r in rs) / len(rs):.0f} %, {ms / S:.0f} ms/search (normal {nms:.0f}), {sims / (ms / 1e3):.1f} sims/s, "
          f"own turns/sim {w('own_turns_per_leaf'):.2f}, own roll/sim {w('own_roll_per_leaf'):.1f}, delegated/sim {w('delegated_per_leaf'):.0f}, "
          f"horizon share {w('share_horizon'):.3f}, eval share {ws('eval_share'):.2f}, engine share {ws('engine_share'):.2f}; "
          f"probe fake - normal {m:+.3f} +- {se:.3f} (n={len(d)}), planned - realized {sum(bias) / max(1, len(bias)):+.3f}")
