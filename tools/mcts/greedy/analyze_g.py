#!/usr/bin/env python3
"""analyze_g.py NEW BASE [NEW BASE ...]: paired comparison of two bench rows (results dirs of greedy-1, features-v3, distill, scaling) on the
common seeds: win share with Wilson interval, paired share and VP differences with SE, P(improve) with bootstrap interval, and the VP
difference without the Support for the Throne points when both rows have `support_vp`. Prints, writes nothing."""
import json, os, sys
sys.path.insert(0, "/root/deploytmp/distill")
import analyze_big as B  # noqa: E402

DIRS = ["/root/deploytmp/greedy1/results", "/root/deploytmp/te-redo/results", "/root/deploytmp/features-v3/results", "/root/deploytmp/distill/results", "/root/deploytmp/mcts-scaling/results"]


def path(row):
    for d in DIRS:
        if os.path.exists(f"{d}/{row}.jsonl"):
            return f"{d}/{row}.jsonl"
    return f"{DIRS[0]}/{row}.jsonl"


B.path = path


def vp_play(row):
    """mean final VP of the tested seat without the Support points it holds at the end, per seed (None if the row lacks the field)."""
    out = {}
    for l in open(path(row)):
        r = json.loads(l)
        if r.get("error") or "z" not in r:
            continue
        if "support_vp" not in r:
            return None
        p = r["place"]
        out[r["seed"]] = r["vp"][p] - r["support_vp"][p]
    return out


def main():
    a = sys.argv[1:]
    for new, base in zip(a[::2], a[1::2]):
        ks = (int(os.environ["KS"]),) if "KS" in os.environ else (480, 960)
        r = B.compare(new, base, ks=ks)
        if not r:
            print(new, "vs", base, ": missing rows")
            continue
        B.show(r) if all(k in r for k in ("480", "960")) else print(json.dumps(r, indent=1))
        x, y = vp_play(new), vp_play(base)
        if x and y:
            c = sorted(set(x) & set(y))
            d = [x[s] - y[s] for s in c]
            m = sum(d) / len(d)
            se = (sum((v - m) ** 2 for v in d) / (len(d) - 1) / len(d)) ** 0.5
            print(f"  dVP without Support points: {m:+.2f}±{se:.2f} (n={len(c)})")


if __name__ == "__main__":
    main()
