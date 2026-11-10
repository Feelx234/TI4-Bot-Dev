#!/usr/bin/env python3
"""analyze_s6.py: the stage-6 nets (s6a: from the first distilled net, s6b: from the start net, both on the scaling + gen-a data) against the first distilled net,
the start net and each other, paired on the 960 seeds, at 64/16 and 256/64. Writes s6r-bench.json."""
import json, sys
sys.path.insert(0, "/root/deploytmp/distill")
import analyze_big as B

out = []
for X in ("s6c", "s6d"):
    for b, start in (("d64", "mean-d64-m8"), ("d256", "mean-d256-m8")):
        for base, kind in ((f"distill1-{b}", "vs-distilled-1"), (start, "vs-start")):
            r = B.compare(f"{X}-{b}", base)
            if r:
                r["kind"] = kind
                out.append(r)
                B.show(r)
for b in ("d64", "d256"):
    r = B.compare(f"s6c-{b}", f"s6d-{b}")
    if r:
        r["kind"] = "s6c-vs-s6b"
        out.append(r)
        B.show(r)
json.dump(out, open("/root/deploytmp/distill/s6r-bench.json", "w"), indent=1)
