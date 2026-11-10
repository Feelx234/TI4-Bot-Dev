#!/usr/bin/env python3
"""analyze_gb.py: the net trained on gen-b (+ gen-a) from net-d1, against net-d1 and the start net, paired on the 960 seeds at 64/16 and 256/64."""
import json, sys
sys.path.insert(0, "/root/deploytmp/distill")
import analyze_big as B

out = []
for b, start in (("d64", "mean-d64-m8"), ("d256", "mean-d256-m8")):
    for base, kind in ((f"distill1-{b}", "vs-distilled-1"), (start, "vs-start")):
        r = B.compare(f"gb-{b}", base)
        if r:
            r["kind"] = kind
            out.append(r)
            B.show(r)
json.dump(out, open("/root/deploytmp/distill/gb-bench.json", "w"), indent=1)
