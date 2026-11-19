#!/usr/bin/env python3
"""Paired cost of recording the turn-horizon seat (docs/MCTS_TURNHORIZON_RECORD.md): the same tables with the seat recorded (ids thr-...)
and not recorded (thn-...). usage: record_paired.py REC_RES.jsonl UNREC_RES.jsonl"""
import json, statistics, sys

a = {json.loads(l)["seed"]: json.loads(l) for l in open(sys.argv[1])}
b = {json.loads(l)["seed"]: json.loads(l) for l in open(sys.argv[2])}
common = sorted(set(a) & set(b))
def ms(xs):
    return f"{statistics.mean(xs):+.2f} ± {statistics.stdev(xs) / len(xs) ** 0.5:.2f}" if len(xs) > 1 else str(xs)
d_cpu = [a[s]["cpu_s"] - b[s]["cpu_s"] for s in common]
d_rec = [a[s].get("records", 0) - b[s].get("records", 0) for s in common]
same_end = sum(a[s]["vp"] == b[s]["vp"] and a[s]["round"] == b[s]["round"] for s in common)
print(json.dumps({"pairs": len(common), "cpu_s_rec": round(statistics.mean(a[s]["cpu_s"] for s in common), 1), "cpu_s_unrec": round(statistics.mean(b[s]["cpu_s"] for s in common), 1),
                  "cpu_s_diff": ms(d_cpu), "records_diff": ms(d_rec), "identical_end_vp_round": same_end,
                  "errors": [s for s in common if a[s].get("error") or b[s].get("error")]}))
