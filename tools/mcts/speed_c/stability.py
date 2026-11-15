#!/usr/bin/env python3
"""stability.py OUT.jsonl [OUT2.jsonl ...] [--budgets 16/4,64/16,256/64[,1024/256]] [--ref 256/64] [--md]

Choice stability by tree kind and game phase from mcts_tables runs with TI4_MCTS_SPEED=1 and TI4_MCTS_SHADOW=<budgets>.
Per (kind) and (kind x phase): decisions, share where the choice of each budget (and of the real search with reuse, 'real', and the
net's top prior, 'prior') equals the reference budget's choice, the regret against the reference (reference Q of its own choice minus
reference Q of the other choice, win share points x100; unvisited in the reference: counted as unknown), the reference's Q gap and visit
share. Phases: R1, R2, R3, R4, R5+, END (any seat >= 7 VP at the decision; overrides the round)."""
import json, sys, collections, math
KINDS = ["draft", "menu", "closing", "activate", "move", "score", "imperial", "peace", "agent_planet", "agent_infantry", "secondary", "research", "construct"]
args = [a for a in sys.argv[1:] if not a.startswith("--")]
opt = {a.split("=")[0]: (a.split("=")[1] if "=" in a else "1") for a in sys.argv[1:] if a.startswith("--")}
budgets = opt.get("--budgets", "16/4,64/16,256/64").split(",")
ref = opt.get("--ref", "256/64")
ri = budgets.index(ref)

def phase(r, vp):
    if vp >= 7: return "END"
    return f"R{r}" if r <= 4 else "R5+"

rows = []
for p in args:
    for l in open(p):
        g = json.loads(l)
        for sp in g.get("speed") or []:
            if not sp: continue
            for s in sp["shadow"]:
                kind, full, rnd, vp, top, pmax, reused, real, sh = s
                if len(sh) != len(budgets): continue
                rows.append(dict(kind=KINDS[kind], full=full, phase=phase(rnd, vp), top=top, pmax=pmax, reused=reused, real=real, sh=sh))

def stats(rs):
    out = {"n": len(rs)}
    if not rs: return out
    cols = [("prior", lambda r: r["top"])] + [(b, (lambda i: lambda r: r["sh"][i][0])(i)) for i, b in enumerate(budgets) if i != ri] + [("real", lambda r: r["real"][0])]
    for name, f in cols:
        agree = sum(f(r) == r["sh"][ri][0] for r in rs)
        reg, unk = [], 0
        for r in rs:
            q = r["sh"][ri][1]; c = f(r); best = r["sh"][ri][0]
            if c == best: reg.append(0.0)
            elif q[c] is None or q[best] is None: unk += 1
            else: reg.append((q[best] - q[c]) / 10.0)  # milli -> win points x100 / 10 = percent points
        out[name] = (100.0 * agree / len(rs), sum(reg) / max(1, len(reg)), unk)
    gaps, shares = [], []
    for r in rs:
        _, q, n = r["sh"][ri]; c = r["sh"][ri][0]
        others = [x for i, x in enumerate(q) if i != c and x is not None]
        if q[c] is not None and others: gaps.append((q[c] - max(others)) / 10.0)
        shares.append(100.0 * n[c] / max(1, sum(n)))
    out["gap"] = sorted(gaps)[len(gaps) // 2] if gaps else float("nan")
    out["share"] = sum(shares) / len(shares)
    out["sharp"] = 100.0 * sum(r["pmax"] >= 950 for r in rs) / len(rs)
    return out

def line(label, s):
    if s["n"] == 0: return
    cells = [f"{label}", str(s["n"])]
    for name in ["prior"] + [b for i, b in enumerate(budgets) if i != ri] + ["real"]:
        a, rg, unk = s[name]
        cells.append(f"{a:.0f} % / {rg:.2f}" + (f" ({unk}?)" if unk else ""))
    cells += [f"{s['gap']:.2f}", f"{s['share']:.0f}", f"{s['sharp']:.0f}"]
    print("| " + " | ".join(cells) + " |")

hdr = ["kind", "n", "prior"] + [b for i, b in enumerate(budgets) if i != ri] + ["real (reuse)", f"ref Q gap pp (median)", "ref visit share %", "top prior >= .95 %"]
print(f"Agreement with the {ref} choice (%) / mean regret vs {ref} in win-share points (x100); (k?): other choice unvisited in the reference.\n")
print("| " + " | ".join(hdr) + " |"); print("|" + "---|" * len(hdr))
by = collections.defaultdict(list)
for r in rows: by[r["kind"]].append(r)
for k in KINDS:
    if by[k]: line(k, stats(by[k]))
line("**all**", stats(rows))
print()
print("| " + " | ".join(["kind x phase"] + hdr[1:]) + " |"); print("|" + "---|" * len(hdr))
byp = collections.defaultdict(list)
for r in rows: byp[(r["kind"], r["phase"])].append(r)
for k in KINDS:
    for ph in ["R1", "R2", "R3", "R4", "R5+", "END"]:
        if len(byp[(k, ph)]) >= 15: line(f"{k} {ph}", stats(byp[(k, ph)]))
print()
print("| " + " | ".join(["phase"] + hdr[1:]) + " |"); print("|" + "---|" * len(hdr))
bph = collections.defaultdict(list)
for r in rows: bph[r["phase"]].append(r)
for ph in ["R1", "R2", "R3", "R4", "R5+", "END"]:
    if bph[ph]: line(ph, stats(bph[ph]))
