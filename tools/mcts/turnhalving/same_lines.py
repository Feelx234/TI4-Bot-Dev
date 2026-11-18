#!/usr/bin/env python3
"""Identity check: do two runs' result lines agree in every field but the listed ones (default: seconds, fakeopp)?
usage: same_lines.py A.jsonl B.jsonl [DROP,DROP,..]"""
import json, sys

drop = set((sys.argv[3] if len(sys.argv) > 3 else "seconds,fakeopp").split(","))


def load(p):
    out = {}
    for l in open(p):
        r = json.loads(l)
        out[r["id"]] = {k: v for k, v in r.items() if k not in drop}
    return out


a, b = load(sys.argv[1]), load(sys.argv[2])
same = sum(1 for k in a if k in b and a[k] == b[k])
both = sum(1 for k in a if k in b)
print(f"identical {same} / {both} (fields compared: all but {sorted(drop)})")
for k in a:
    if k in b and a[k] != b[k]:
        print("differs", k, [f for f in a[k] if a[k].get(f) != b[k].get(f)])
