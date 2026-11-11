#!/usr/bin/env python3
"""analyze_big.py: the larger nets against the distilled small net (same sims, and equal wall time), paired on seeds 1,000,000-1,000,959.
Rows are /root/deploytmp/distill/results/ROW.jsonl (or the scaling results for the starting net). Writes big-bench.json and prints a table."""
import json, os, sys
sys.path.insert(0, "/root/deploytmp/mcts-scaling")
import analyze as A

DD = "/root/deploytmp/distill/results"
SC = "/root/deploytmp/mcts-scaling/results"


def path(row):
    return f"{DD}/{row}.jsonl" if os.path.exists(f"{DD}/{row}.jsonl") else f"{SC}/{row}.jsonl"


def load(row):
    out = {}
    if os.path.exists(path(row)):
        for l in open(path(row)):
            r = json.loads(l)
            if r.get("error") or "z" not in r:
                continue
            out[r["seed"]] = r
    return out


def restrict(s, k):
    t = dict(s)
    t["zs"] = {x: v for x, v in s["zs"].items() if x < 1_000_000 + k}
    t["vps"] = {x: v for x, v in s["vps"].items() if x < 1_000_000 + k}
    return t


def sims_per_s(rows):
    ms = sum(r["search"][r["place"]][3] for r in rows.values() if "search" in r) / 1e6
    ss = sum(r["search"][r["place"]][1] for r in rows.values() if "search" in r)
    n = sum(r["search"][r["place"]][0] for r in rows.values() if "search" in r)
    return (ss / (ms / 1e3) if ms else 0.0), (ms / max(n, 1))


def compare(new, base, ks=(480, 960)):
    R, B = load(new), load(base)
    if not R or not B:
        return None
    n, b = A.stats({new: R}, new), A.stats({base: B}, base)
    res = {"new": new, "base": base, "game_s_new": n["game_s"], "game_s_base": b["game_s"], "sims_per_s_new": sims_per_s(R)[0], "sims_per_s_base": sims_per_s(B)[0]}
    for k in ks:
        nn, bb = restrict(n, k), restrict(b, k)
        c = sorted(set(nn["zs"]) & set(bb["zs"]))
        if len(c) < 10:
            continue
        kn, kb = sum(nn["zs"][s] for s in c), sum(bb["zs"][s] for s in c)
        p, e = A.paired(nn, bb), A.extra(nn, bb)
        res[str(k)] = {"n": len(c), "new_share": kn / len(c), "new_wilson": A.wilson(kn, len(c)), "base_share": kb / len(c), "base_wilson": A.wilson(kb, len(c)),
                       "new_vp": sum(nn["vps"][s] for s in c) / len(c), "base_vp": sum(bb["vps"][s] for s in c) / len(c),
                       "d_share": p["d"], "d_share_se": p["se"], "mde80_share": p["mde80"], "dvp": p["dvp"], "dvp_se": p["sevp"],
                       "p_improve": e["p_better"], "p_improve_ci": [e["pb_lo"], e["pb_hi"]]}
    return res


def show(r):
    print(f"{r['new']} vs {r['base']}  (s/game {r['game_s_new']:.1f} vs {r['game_s_base']:.1f}, sims/s {r['sims_per_s_new']:.0f} vs {r['sims_per_s_base']:.0f})")
    for k in ("480", "960"):
        v = r.get(k)
        if v:
            print(f"  n={v['n']}: {100*v['new_share']:.1f} ({100*v['new_wilson'][0]:.1f}-{100*v['new_wilson'][1]:.1f}) vs {100*v['base_share']:.1f} ({100*v['base_wilson'][0]:.1f}-{100*v['base_wilson'][1]:.1f})"
                  f"  d {100*v['d_share']:+.1f}±{100*v['d_share_se']:.1f} (mde80 {100*v['mde80_share']:.1f})  dVP {v['dvp']:+.2f}±{v['dvp_se']:.2f}"
                  f"  P(improve) {100*v['p_improve']:.1f} [{100*v['p_improve_ci'][0]:.1f},{100*v['p_improve_ci'][1]:.1f}]")


def main():
    names = sys.argv[1:]  # e.g. big2 big4
    out = []
    for X in names:
        for b in ("d64", "d256"):
            for base, tag in ((f"distill1-{b}", "same-sims"), (f"eqw-{X}-{b}", "equal-wall")):
                r = compare(f"{X}-{b}", base)
                if r:
                    r["kind"] = tag
                    out.append(r)
                    show(r)
        # against the starting net as well
        for b, s in (("d64", "mean-d64-m8"), ("d256", "mean-d256-m8")):
            r = compare(f"{X}-{b}", s)
            if r:
                r["kind"] = "vs-start"
                out.append(r)
                show(r)
    json.dump(out, open("/root/deploytmp/distill/big-bench.json", "w"), indent=1)


if __name__ == "__main__":
    main()
