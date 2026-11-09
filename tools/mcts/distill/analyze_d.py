#!/usr/bin/env python3
"""analyze_d.py: distilled net vs the starting net on the common seeds (paired), at 64/16 and 256/64, whole and first 480 seeds.
Reuses /root/deploytmp/mcts-scaling/analyze.py (stats / paired / extra); the starting rows are the scaling queue's mean-d64-m8 / mean-d256-m8."""
import json, math, os, sys
sys.path.insert(0, "/root/deploytmp/mcts-scaling")
import analyze as A

DD = "/root/deploytmp/distill/results"
BASE = {"d64": "mean-d64-m8", "d256": "mean-d256-m8"}


def load(path):
    out = {}
    if os.path.exists(path):
        for l in open(path):
            r = json.loads(l)
            if r.get("error") or "z" not in r:
                continue
            out[r["seed"]] = r
    return out


def restrict(s, k):
    keep = {x for x in s["zs"] if x < 1_000_000 + k}
    t = dict(s)
    t["zs"] = {x: v for x, v in s["zs"].items() if x in keep}
    t["vps"] = {x: v for x, v in s["vps"].items() if x in keep}
    return t


def row(name, R):
    return A.stats({name: R}, name)


def main():
    tag = sys.argv[1] if len(sys.argv) > 1 else "distill1"
    out = {}
    for budget, base in BASE.items():
        new = load(f"{DD}/{tag}-{budget}.jsonl")
        if not new:
            continue
        b = row(base, load(f"/root/deploytmp/mcts-scaling/results/{base}.jsonl"))
        n = row(tag + "-" + budget, new)
        for k in (480, 960):
            bb, nn = restrict(b, k), restrict(n, k)
            c = sorted(set(bb["zs"]) & set(nn["zs"]))
            if len(c) < 10:
                continue
            kb = sum(bb["zs"][s] for s in c)
            kn = sum(nn["zs"][s] for s in c)
            p = A.paired(nn, bb)
            e = A.extra(nn, bb)
            out[f"{budget}-{k}"] = {
                "n": len(c),
                "start_share": kb / len(c), "start_wilson": A.wilson(kb, len(c)),
                "new_share": kn / len(c), "new_wilson": A.wilson(kn, len(c)),
                "start_vp": sum(bb["vps"][s] for s in c) / len(c), "new_vp": sum(nn["vps"][s] for s in c) / len(c),
                "paired_d_share": p["d"], "paired_d_share_se": p["se"], "paired_dvp": p["dvp"], "paired_dvp_se": p["sevp"], "mde80_share": p["mde80"],
                "mde80_vp": 2.8 * p["sevp"],
                "p_improve": e["p_better"], "p_improve_ci": [e["pb_lo"], e["pb_hi"]], "vp_more": e["vp_more"], "vp_tie": e["vp_tie"], "vp_less": e["vp_less"],
                "win_only_new": e["win_only"], "win_only_start": e["lose_only"],
                "game_s_new": n["game_s"], "game_s_start": b["game_s"],
            }
    json.dump(out, open(f"/root/deploytmp/distill/{tag}-bench.json", "w"), indent=1)
    for k, v in out.items():
        print(k, f"n={v['n']} start {100*v['start_share']:.1f} ({100*v['start_wilson'][0]:.1f}-{100*v['start_wilson'][1]:.1f}) new {100*v['new_share']:.1f} ({100*v['new_wilson'][0]:.1f}-{100*v['new_wilson'][1]:.1f})"
              f" dshare {100*v['paired_d_share']:+.1f}±{100*v['paired_d_share_se']:.1f} mde80 {100*v['mde80_share']:.1f}  dVP {v['paired_dvp']:+.2f}±{v['paired_dvp_se']:.2f}"
              f" P(improve) {100*v['p_improve']:.1f} [{100*v['p_improve_ci'][0]:.1f},{100*v['p_improve_ci'][1]:.1f}]")


main()
