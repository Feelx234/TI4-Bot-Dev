#!/usr/bin/env python3
"""analyze_te.py NEW:BASE [NEW:BASE ...]: paired comparison of two bench rows of /root/deploytmp/te-redo/results (same seeds 1,000,000..):
win share (Wilson), paired share difference and VP difference with SE, P(improve) with bootstrap interval, s/game. Writes results/summary.json."""
import json, sys

sys.path.insert(0, "/root/deploytmp/distill")
import analyze_big as B  # noqa: E402

R = "/root/deploytmp/te-redo/results"
B.path = lambda row: f"{R}/{row}.jsonl"

out = []
for pair in sys.argv[1:]:
    new, base = pair.split(":")
    r = B.compare(new, base, ks=(240, 480, 960))
    if r:
        out.append(r)
        print(f"{new} vs {base}  (s/game {r['game_s_new']:.1f} vs {r['game_s_base']:.1f})")
        for k in ("240", "480", "960"):
            v = r.get(k)
            if v:
                print(f"  n={v['n']}: {100*v['new_share']:.1f} ({100*v['new_wilson'][0]:.1f}-{100*v['new_wilson'][1]:.1f}) vs {100*v['base_share']:.1f} ({100*v['base_wilson'][0]:.1f}-{100*v['base_wilson'][1]:.1f})"
                      f"  d {100*v['d_share']:+.1f}+-{100*v['d_share_se']:.1f}  dVP {v['dvp']:+.2f}+-{v['dvp_se']:.2f}  P(improve) {100*v['p_improve']:.1f} [{100*v['p_improve_ci'][0]:.1f},{100*v['p_improve_ci'][1]:.1f}]  VP {v['new_vp']:.2f} vs {v['base_vp']:.2f}")
json.dump(out, open(f"{R}/summary.json", "w"), indent=1)
