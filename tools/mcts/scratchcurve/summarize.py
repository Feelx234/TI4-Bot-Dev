#!/usr/bin/env python3
"""docs/MCTS_SCRATCH_LEARNING_CURVE.md: held table (ref4 / strong / mixed: policy CE, top-1, value CE, BSS) of the scratch arms vs the
reference nets, and the learning-curve extrapolation of held policy CE against the strong-record count.

    summarize.py
Fits per held set: (a) log-linear CE = a + b ln N on the three arms (25/50/100 %), (b) the same on the two largest arms only (the local slope),
(c) power law in the excess over an asymptote CE = c + k N^-alpha with c fixed at the warm-start floor minus 0.02 (an optimistic floor):
k, alpha from the 50/100 % pair. Each gives the N at which the scratch CE reaches W5f's and the best next-checkpoint net's.
"""
import json, math

SC = "/root/deploytmp/scratchcurve-target/held.json"; SD = "/root/deploytmp/strongdata-target/held.json"; NC = "/root/deploytmp/nextcp-target/held.json"
N = {"scratch-strong-25pct": 281_287, "scratch-strong-50pct": 569_808, "scratch-strong-100pct": 1_127_860}
SETS = ["ref4", "strong", "mixed"]
sc, sd, nc = (json.load(open(p)) for p in (SC, SD, NC))
ref = {"W5f": sd["W5f"], "F scratch strong (825k, 16M)": sd["F"], "G scratch mixed (825k, 16M)": sd["G"],
       **{f"nextcp {k}": nc[k] for k in ("strong-weighted-v5-only", "strong-weighted-with-v3-pool", "continued-training-control") if k in nc}}
arms = {k: sc[k] for k in N if k in sc}

print("| net | " + " | ".join(f"{s} CE / top-1" for s in SETS) + " | strong value CE / BSS | mixed value CE / BSS |")
print("|---|" + "---|" * (len(SETS) + 2))
for name, r in list(ref.items()) + list(arms.items()):
    cells = [f"{r[s]['policy_ce']:.4f} / {100 * r[s]['top1']:.1f} %" for s in SETS]
    cells += [f"{r[s]['value_ce']:.3f} / {r[s]['bss']:.3f}" for s in ("strong", "mixed")]
    print(f"| {name} | " + " | ".join(cells) + " |")

if len(arms) >= 2:
    best_nc = {s: min(nc[k][s]["policy_ce"] for k in ("strong-weighted-v5-only", "strong-weighted-with-v3-pool") if k in nc) for s in SETS}
    print("\nExtrapolation (records needed to reach the target CE; M = million strong records):")
    for s in SETS:
        xs = [math.log(N[k]) for k in arms]; ys = [arms[k][s]["policy_ce"] for k in arms]
        def lin(x, y):
            mx, my = sum(x) / len(x), sum(y) / len(y); b = sum((a - mx) * (c - my) for a, c in zip(x, y)) / sum((a - mx) ** 2 for a in x)
            return my - b * mx, b
        fits = {"log-linear 3 pts": lin(xs, ys), "log-linear top 2": lin(xs[-2:], ys[-2:])}
        w5, nb = sd["W5f"][s]["policy_ce"], best_nc[s]
        out = []
        for nm, (a, b) in fits.items():
            per2 = b * math.log(2)
            reach = [(math.exp((t - a) / b) / 1e6 if b < 0 else float("inf")) for t in (w5, nb)]
            out.append(f"{nm}: {per2:+.4f} CE per doubling, W5f at {reach[0]:.1f}M, best warm start at {reach[1]:.1f}M")
        c = nb - 0.02; y1, y2 = ys[-2] - c, ys[-1] - c
        if y1 > 0 and y2 > 0 and y2 < y1:
            al = math.log(y1 / y2) / (xs[-1] - xs[-2]); k = y2 * math.exp(al * xs[-1])
            r = [(k / (t - c)) ** (1 / al) / 1e6 for t in (w5, nb)]
            out.append(f"power law over floor {c:.4f}: alpha {al:.2f}, W5f at {r[0]:.1f}M, best warm start at {r[1]:.1f}M")
        print(f"* {s} (W5f {w5:.4f}, best warm start {nb:.4f}, 100 % arm {ys[-1]:.4f}): " + "; ".join(out))
