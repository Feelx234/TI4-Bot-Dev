#!/usr/bin/env python3
"""Solo report: solo_report.py RESULTS.jsonl [LABEL] [--json]. Clock t of the win (fractional rounds; unfinished games censored at 12.0),
quartiles, shares won by t <= 6.0/6.5/7.0, actions to win, win phase, per faction, VP per round of the actual seat, the dummies' VP."""
import json, sys, statistics as st
from collections import Counter, defaultdict

CAP = 12.0
def q(xs, p):
    xs = sorted(xs); k = (len(xs) - 1) * p; a = int(k); b = min(a + 1, len(xs) - 1)
    return xs[a] + (xs[b] - xs[a]) * (k - a)

def load(path):
    rows = {}
    for l in open(path):
        try: g = json.loads(l)
        except Exception: continue
        rows[g["id"]] = g
    return rows

def stats(rows, actual=None):
    ts, acts, ph, err, cens = [], [], Counter(), 0, 0
    fac = defaultdict(list); vpr = defaultdict(list); dvp = []; ctr = Counter(); rnd = Counter()
    for g in rows.values():
        if g.get("error"): err += 1; continue
        a = g["place"]; w = g.get("win")
        fin = g.get("finished") and w and w["seat"] == a
        t = w["t"] if fin else CAP
        cens += 0 if fin else 1
        ts.append(t); fac[g["factions"][a]].append(t)
        if fin: acts.append(w["acts_total"]); ph[w["phase"]] += 1; rnd[w["round"]] += 1
        ve = [v[a] for v in g.get("vp_end", [])]
        if fin: ve = ve[:w["round"] - 1]
        if fin: ve += [10] * (8 - len(ve))  # a finished game keeps its 10 VP
        for r, v in enumerate(ve): vpr[r + 1].append(v)
        dvp += [v for i, v in enumerate(g["vp"]) if i != a]
        for k, v in (g.get("dummy") or {}).items(): ctr[k] += v
    n = len(ts)
    m = st.mean(ts); se = st.stdev(ts) / n ** 0.5 if n > 1 else 0
    return dict(n=n, errors=err, censored=cens, mean=m, se=se, q1=q(ts, .25), med=q(ts, .5), q3=q(ts, .75),
                by6=sum(t <= 6.0 for t in ts) / n, by65=sum(t <= 6.5 for t in ts) / n, by7=sum(t <= 7.0 for t in ts) / n,
                acts=st.mean(acts) if acts else None, phase=dict(ph), rounds=dict(sorted(rnd.items())),
                fac={k: (len(v), st.mean(v), st.stdev(v) / len(v) ** 0.5 if len(v) > 1 else 0) for k, v in sorted(fac.items())},
                vp={r: st.mean(v) for r, v in sorted(vpr.items())}, dummy_vp=st.mean(dvp) if dvp else 0, dummy_vp_max=max(dvp) if dvp else 0, ctr=dict(ctr), ts=ts)

if __name__ == "__main__":
    rows = load(sys.argv[1]); s = stats(rows)
    print(f"{sys.argv[2] if len(sys.argv) > 2 else sys.argv[1]}: n={s['n']} errors={s['errors']} censored={s['censored']}")
    print(f"  t_win mean {s['mean']:.3f} (SE {s['se']:.3f})  quartiles {s['q1']:.2f} / {s['med']:.2f} / {s['q3']:.2f}  share t<=6.0 {s['by6']:.2f}  <=6.5 {s['by65']:.2f}  <=7.0 {s['by7']:.2f}")
    print(f"  actions to win {s['acts']}  win phase {s['phase']}  win round {s['rounds']}")
    print("  per faction:", {k: f"{v[1]:.2f}+-{v[2]:.2f} (n {v[0]})" for k, v in s['fac'].items()})
    print("  VP at round end:", {r: round(v, 2) for r, v in s['vp'].items()})
    print(f"  dummy VP mean {s['dummy_vp']:.2f} max {s['dummy_vp_max']}  dummy counters {s['ctr']}")
