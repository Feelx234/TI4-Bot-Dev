#!/usr/bin/env python3
"""paired_diff.py A.jsonl B.jsonl: paired difference B - A of the net seat's win (z) and VP over the same seeds (mean +- SE, n)."""
import json, sys, math
def load(p):
    d = {}
    for l in open(p):
        r = json.loads(l)
        if r.get("error") or "z" not in r: continue
        m = r["mine"][0]; d[r["seed"]] = (r["z"][m], r["vp"][m])
    return d
a, b = load(sys.argv[1]), load(sys.argv[2]); ks = sorted(set(a) & set(b))
out = {"n": len(ks)}
for i, nm in enumerate(("win", "vp")):
    x = [b[k][i] - a[k][i] for k in ks]; m = sum(x) / len(x); sd = math.sqrt(sum((v - m) ** 2 for v in x) / max(1, len(x) - 1))
    out[nm] = [round(100 * m if i == 0 else m, 2), round(100 * sd / math.sqrt(len(x)) if i == 0 else sd / math.sqrt(len(x)), 2)]
out["a_win"] = round(100 * sum(a[k][0] for k in ks) / len(ks), 1); out["b_win"] = round(100 * sum(b[k][0] for k in ks) / len(ks), 1)
print(json.dumps(out))
