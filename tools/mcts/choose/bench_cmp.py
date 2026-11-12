"""Paired bench rows against the scratch-v3 64/16 reference (seeds 1,000,000-1,000,959).
usage: bench_cmp.py ROW [ROW...]   rows in /root/deploytmp/budget-build/results/ROW.jsonl; the reference is /root/deploytmp/features-v3/results/scratch-v3-d64.jsonl
Prints win share with Wilson interval, paired share difference (SE), paired VP difference (SE), P(improve) with bootstrap interval, seconds per game,
and the chooser counters from ROW.prodlog.jsonl (windows per game, deviations, budgets chosen, trade goods at the end)."""
import json
import os
import sys

sys.path.insert(0, "/root/deploytmp/distill")
import analyze_big as B  # noqa: E402

RES = "/root/deploytmp/budget-build/results"
REF = "/root/deploytmp/features-v3/results"


def path(row):
    for d in (RES, REF):
        if os.path.exists(f"{d}/{row}.jsonl"):
            return f"{d}/{row}.jsonl"
    return f"{RES}/{row}.jsonl"


B.path = path


def counters(row):
    p = f"{RES}/{row}.prodlog.jsonl"
    if not os.path.exists(p):
        return None
    games = {}
    win_b, lead_b = {}, {}
    for l in open(p):
        r = json.loads(l)
        if r.get("kind") == "end":
            games.setdefault(r["game"], []).append(r)
        elif r.get("kind") == "prod" and "choose" in r:
            b = r["choose"]["pick_b"]
            win_b[b] = win_b.get(b, 0) + 1
        elif r.get("kind_") == "lead":
            lead_b[r["pick"]] = lead_b.get(r["pick"], 0) + 1
    ends = [e for v in games.values() for e in v]
    n = max(len(ends), 1)
    out = {"games": len(ends), "prod_windows_per_game": sum(e["prod_windows"] for e in ends) / n, "prod_deviated_share": sum(e["prod_deviated"] for e in ends) / max(sum(e["prod_windows"] for e in ends), 1),
           "lead_points_per_game": sum(e["lead_points"] for e in ends) / n, "lead_deviated_share": sum(e["lead_deviated"] for e in ends) / max(sum(e["lead_points"] for e in ends), 1),
           "tg_last_mean": sum(e["tg_last"] for e in ends) / n, "budget_chosen": dict(sorted(win_b.items())), "lead_tokens_chosen": dict(sorted(lead_b.items()))}
    return out


def main():
    ref = os.environ.get("REFROW", "scratch-v3-d64")
    for row in sys.argv[1:]:
        R = B.load(row)
        n_done = len(R)
        for k in (240, 960):
            if n_done < min(k, 10):
                continue
            r = B.compare(row, ref, ks=(k,))
            if r and str(k) in r:
                v = r[str(k)]
                print(f"{row} n={v['n']}: win {100*v['new_share']:.1f} ({100*v['new_wilson'][0]:.1f}-{100*v['new_wilson'][1]:.1f}) vs ref {100*v['base_share']:.1f}; d {100*v['d_share']:+.1f}+-{100*v['d_share_se']:.1f}; "
                      f"VP {v['new_vp']:.2f} vs {v['base_vp']:.2f}, dVP {v['dvp']:+.2f}+-{v['dvp_se']:.2f}; P(improve) {100*v['p_improve']:.1f} [{100*v['p_improve_ci'][0]:.1f},{100*v['p_improve_ci'][1]:.1f}]; s/game {r['game_s_new']:.1f} vs {r['game_s_base']:.1f}")
        c = counters(row)
        if c:
            print("   ", json.dumps(c))


if __name__ == "__main__":
    main()
