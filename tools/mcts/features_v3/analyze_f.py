#!/usr/bin/env python3
"""analyze_f.py NAME [NAME...]: the paired bench rows `NAME-d64` / `NAME-d256` (results in /root/deploytmp/features-v3/results) against net-d1
(`distill1-d64/d256`) and the start net (`mean-d64-m8` / `mean-d256-m8`) on seeds 1,000,000-1,000,959, with the percentages computed directly:
win share with Wilson interval, paired share and VP differences with SE, P(improve) with bootstrap interval, minimum detectable effect.
Writes /root/deploytmp/features-v3/bench.json and prints the table."""
import json
import os
import sys

sys.path.insert(0, "/root/deploytmp/distill")
import analyze_big as B  # noqa: E402

MY = "/root/deploytmp/features-v3/results"
DD = "/root/deploytmp/distill/results"
SC = "/root/deploytmp/mcts-scaling/results"


def path(row):
    for d in (MY, DD, SC):
        if os.path.exists(f"{d}/{row}.jsonl"):
            return f"{d}/{row}.jsonl"
    return f"{MY}/{row}.jsonl"


B.path = path


def main():
    out = []
    for name in sys.argv[1:]:
        for b, start in (("d64", "mean-d64-m8"), ("d256", "mean-d256-m8")):
            for base, kind in ((f"distill1-{b}", "vs-distilled-1"), (start, "vs-start")):
                r = B.compare(f"{name}-{b}", base)
                if r:
                    r["kind"] = kind
                    out.append(r)
                    B.show(r)
    json.dump(out, open("/root/deploytmp/features-v3/bench.json", "w"), indent=1)


if __name__ == "__main__":
    main()
