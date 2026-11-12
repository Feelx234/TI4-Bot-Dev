#!/usr/bin/env python3
"""Re-plan trigger frequencies from `budgetoracle trace` output (docs/MCTS_BUDGET_STUDY.md, section on plan + packer)."""
import json, sys, statistics, collections
rows = [json.loads(l) for l in open(sys.argv[1])]
games = len({r["seed"] for r in rows})
print("games", games, "seat-rounds", len(rows))
def m(k, sel=lambda r: True):
    v = [r[k] for r in rows if sel(r)]
    return sum(v) / max(1, len(v))
by_round = collections.defaultdict(list)
for r in rows: by_round[r["round"]].append(r)
print("per round (1..7): n, windows, lead points, planets lost, gained, ready-events, planets readied, tg up-steps, tg down-steps, seat decisions")
for k in sorted(by_round):
    v = by_round[k]
    f = lambda key: sum(x[key] for x in v) / len(v)
    print(f"R{k}: n={len(v)} win {f('windows'):.2f} lead {f('lead_points'):.2f} lost {f('lost'):.2f} gained {f('gained'):.2f} readyEv {f('ready_events'):.2f} readied {f('readied'):.2f} tgUp {f('tg_up'):.2f} tgDown {f('tg_down'):.2f} dec {f('decisions'):.1f}")
print("per game (sum over rounds):", {k: round(sum(r[k] for r in rows) / games, 2) for k in ("windows", "lead_points", "lost", "gained", "ready_events", "readied", "tg_up", "tg_down")})
# money change between round start and the first window.
d = [(r["first_window_res"] - r["start_res"]) for r in rows if r["first_window_res"] is not None and r["start_res"] is not None]
big = sum(abs(x) > 2 for x in d)
print(f"first window money vs round start: n={len(d)} |diff|>2 in {big} ({100*big/len(d):.1f}%), mean diff {statistics.mean(d):+.2f}, up {sum(x>0 for x in d)}, down {sum(x<0 for x in d)}")
d2 = [r["windows"] for r in rows]
print("share of seat-rounds with any trigger (loss, gain, ready, tg change, window):", sum(1 for r in rows if r["lost"] or r["gained"] or r["ready_events"] or r["tg_up"] or r["tg_down"] or r["windows"]) / len(rows))
# money drift inside a round: spread of resources before successive windows
spread = [max(r["res_before_windows"]) - min(r["res_before_windows"]) for r in rows if len(r["res_before_windows"]) >= 2]
print(f"rounds with >=2 windows: {len(spread)}; money before windows differs by >2 in {sum(x>2 for x in spread)} ({100*sum(x>2 for x in spread)/max(1,len(spread)):.0f}%)")
# plan decisions per round if a decision appears at: round start + each window + each ready event + each loss/gain event + each lead point
dec = [1 + r["windows"] + r["ready_events"] + (r["lost"] > 0) + (r["gained"] > 0) + r["lead_points"] for r in rows]
dec_min = [1 + r["windows"] + r["lead_points"] for r in rows]
print(f"plan decisions per seat-round: all triggers {statistics.mean(dec):.2f} (max {max(dec)}); round start + windows + Leadership only {statistics.mean(dec_min):.2f}")
