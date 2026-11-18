#!/usr/bin/env python3
"""Root stability (fakeopp_stab output, docs/MCTS_FAKEOPP_DIAGNOSIS.md): per kind, how often two searches of the same root with other
search seeds pick the same option (fake vs normal search), the share of the modal pick, how often the fake pick differs from the normal
modal pick, and the spread of the fake search's q of the same candidate across seeds. usage: stab_report.py STAB.jsonl"""
import json, math, sys
from collections import Counter, defaultdict

by = defaultdict(lambda: defaultdict(list))
for l in open(sys.argv[1]):
    r = json.loads(l)
    for key in (r["kind"], "all", "round%d" % min(r["round"], 6)):
        B = by[key]
        for arm in ("fake", "normal"):
            picks = [x["opt"] for x in r[arm] if x and x.get("opt") is not None and not x.get("nosearch")]
            if len(picks) < 2:
                continue
            n = len(picks)
            agree = sum(1 for i in range(n) for j in range(i + 1, n) if picks[i] == picks[j]) / (n * (n - 1) / 2)
            B[arm + "_agree"].append(agree)
            B[arm + "_modal"].append(Counter(picks).most_common(1)[0][1] / n)
            B[arm + "_nopts"].append(len(r["opts"]))
        fp = [x["opt"] for x in r["fake"] if x and x.get("opt") is not None and not x.get("nosearch")]
        npk = [x["opt"] for x in r["normal"] if x and x.get("opt") is not None and not x.get("nosearch")]
        if fp and npk:
            nm = Counter(npk).most_common(1)[0][0]
            B["fake_vs_normal_modal_differs"].append(sum(1 for p in fp if p != nm) / len(fp))
            B["normal_vs_normal_modal_differs"].append(sum(1 for p in npk if p != nm) / len(npk))
        # q spread of each candidate across seeds (fake), candidates visited in 2+ searches
        qs = defaultdict(list)
        for x in r["fake"]:
            if not x or x.get("nosearch"):
                continue
            for c, q, v in zip(x["cands"], x["q"], x["visits"]):
                if q is not None and v > 0:
                    qs[c].append(q)
        for c, v in qs.items():
            if len(v) >= 2:
                m = sum(v) / len(v)
                B["fake_q_sd"].append(math.sqrt(sum((a - m) ** 2 for a in v) / (len(v) - 1)))
        for x in r["fake"]:
            if not x or x.get("nosearch") or not x.get("cands"):
                continue
            vis = [(q, c) for c, q, v in zip(x["cands"], x["q"], x["visits"]) if q is not None and v > 0]
            if not vis:
                continue
            best = max(q for q, _ in vis)
            B["fake_tie_at_top"].append(1.0 if sum(1 for q, _ in vis if q == best) > 1 else 0.0)
            B["fake_all_equal"].append(1.0 if all(q == best for q, _ in vis) else 0.0)
            pa = x["cands"][max(range(len(x["prior"])), key=lambda i: x["prior"][i])]
            B["fake_pick_not_prior_argmax"].append(1.0 if x["opt"] != pa else 0.0)
            B["fake_top_gap"].append(best - sorted([q for q, _ in vis])[-2] if len(vis) > 1 else 0.0)
        for x in r["normal"]:
            if not x or x.get("nosearch") or not x.get("cands"):
                continue
            pa = x["cands"][max(range(len(x["prior"])), key=lambda i: x["prior"][i])]
            B["normal_pick_not_prior_argmax"].append(1.0 if x["opt"] != pa else 0.0)
        sims = [x["sims"] for x in r["fake"] if x and not x.get("nosearch")]
        if sims:
            B["fake_sims"].append(sum(sims) / len(sims))
for k in sorted(by):
    B = by[k]
    print(f"{k:10s} roots={len(B['fake_agree']):4d} " + " ".join(f"{m}={sum(B[m]) / max(1, len(B[m])):.3f}" for m in
          ("fake_agree", "normal_agree", "fake_modal", "normal_modal", "fake_vs_normal_modal_differs", "normal_vs_normal_modal_differs", "fake_q_sd", "fake_sims", "fake_nopts", "fake_tie_at_top", "fake_all_equal", "fake_pick_not_prior_argmax", "normal_pick_not_prior_argmax", "fake_top_gap")))
