#!/usr/bin/env python3
"""Analyse budgetoracle output (docs/MCTS_BUDGET_STUDY.md): cross-fit headroom of the oracle's best option over the rule bot's own choice,
P(improve), value curve against the option parameter, share of windows where the rule choice is best.
usage: analyze_budget_oracle.py DIR [DIR...]   (reads DIR/*.jsonl; arm from the lines)"""
import glob, json, math, random, statistics, sys, collections

SEAT = 0
TIE_VP, TIE_Z = 0.05, 0.01

def load(dirs):
    wins = []
    for d in dirs:
        for f in sorted(glob.glob(d + "/*.jsonl")):
            head, cands, alias = None, {}, {}
            for l in open(f):
                x = json.loads(l)
                if x["kind"] == "window": head = x
                elif x["kind"] == "cand": cands[x["name"]] = x
                elif x["kind"] == "alias": alias[x["name"]] = x["same_as"]
            if head and "rule" in cands:
                wins.append((head, cands, alias))
    return wins

def per_salt(c, key):
    return [s[key][SEAT] for s in c["salts"]]

def mean(v): return sum(v) / len(v)

def crossfit(vals, rule, tie):
    """vals: {name: [per-salt]}; returns gain (cross-fit), in-sample best minus rule, picked-is-rule flags."""
    k = len(rule)
    halves = [list(range(0, k, 2)), list(range(1, k, 2))]
    gains, picks = [], []
    for a, b in (halves, halves[::-1]):
        best, bv = "rule", mean([rule[i] for i in a])
        for n, v in vals.items():
            m = mean([v[i] for i in a])
            if m > bv + 1e-12: best, bv = n, m
        picks.append(best)
        gains.append(mean([(rule if best == "rule" else vals[best])[i] for i in b]) - mean([rule[i] for i in b]))
    return mean(gains), picks

def boot(xs, f, n=10000, seed=1):
    r = random.Random(seed)
    out = sorted(f([xs[r.randrange(len(xs))] for _ in xs]) for _ in range(n))
    return out[int(0.025 * n)], out[int(0.975 * n)]

def analyse(wins, label):
    rows = []
    curve = collections.defaultdict(list)
    for head, cands, alias in wins:
        res = {}
        for key in ("vp", "z"):
            vals = {n: per_salt(c, key) for n, c in cands.items()}
            for a, s in alias.items(): vals[a] = vals[s]
            res[key] = vals
        rule_vp, rule_z = res["vp"]["rule"], res["z"]["rule"]
        opts_vp = {n: v for n, v in res["vp"].items() if n != "rule"}
        opts_z = {n: v for n, v in res["z"].items() if n != "rule"}
        g, picks = crossfit(opts_vp, rule_vp, TIE_VP)
        gz, _ = crossfit(opts_z, rule_z, TIE_Z)
        best_all = max(res["vp"], key=lambda n: (mean(res["vp"][n]), n == "rule"))
        insample = mean(res["vp"][best_all]) - mean(rule_vp)
        rule_best = mean(rule_vp) >= max(mean(v) for v in res["vp"].values()) - TIE_VP
        rows.append(dict(head=head, gain=g, gz=gz, insample=insample, rule_best=rule_best, picks=picks, nopts=len(set(map(lambda n: id(res["vp"][n]), res["vp"]))),
                         nal=len(res["vp"])))
        for n, v in res["vp"].items():
            curve[n].append((mean(v) - mean(rule_vp), mean(res["z"][n]) - mean(rule_z), head))
    n = len(rows)
    if not n: print(label, "no windows"); return rows, curve
    def summ(key, tie):
        xs = [r[key] for r in rows]
        m = mean(xs); se = statistics.stdev(xs) / math.sqrt(n) if n > 1 else float("nan")
        better = sum(x > tie for x in xs); worse = sum(x < -tie for x in xs); t = n - better - worse
        p = (better + 0.5 * t) / n
        lo, hi = boot(xs, mean); plo, phi = boot([1.0 if x > tie else 0.5 if abs(x) <= tie else 0.0 for x in xs], mean)
        return m, se, lo, hi, better, t, worse, p, plo, phi
    print(f"== {label}: {n} windows, K={rows[0]['head']['k']}, options per window (distinct results) {mean([r['nopts'] for r in rows]):.1f}, with aliases {mean([r['nal'] for r in rows]):.1f}")
    m, se, lo, hi, b, t, w, p, plo, phi = summ("gain", TIE_VP)
    print(f"  VP cross-fit gain {m:+.3f} (SE {se:.3f}, boot [{lo:+.3f}, {hi:+.3f}]); better/tie/worse {b}/{t}/{w}; P(improve) {p:.3f} [{plo:.2f}, {phi:.2f}]")
    m2, se2, lo2, hi2, b2, t2, w2, p2, plo2, phi2 = summ("gz", TIE_Z)
    print(f"  win-share cross-fit gain {m2:+.3f} (SE {se2:.3f}); better/tie/worse {b2}/{t2}/{w2}; P(improve) {p2:.3f}")
    ins = mean([r["insample"] for r in rows])
    print(f"  in-sample best minus rule {ins:+.3f} VP (winner's curse included); rule choice is best (within 0.05 VP) in {sum(r['rule_best'] for r in rows)}/{n} windows")
    mat = 0.15 <= m and p >= 0.55 and lo > 0
    print("  pre-registered verdict:", "MATERIAL" if mat else ("marginal" if (m >= 0.15 or p >= 0.55) else "none seen"))
    return rows, curve

def split(rows, curve, key):
    g = collections.defaultdict(list)
    for r in rows: g[r["head"][key]].append(r["gain"])
    return {k: (len(v), mean(v), statistics.stdev(v) / math.sqrt(len(v)) if len(v) > 1 else float("nan")) for k, v in sorted(g.items())}

if __name__ == "__main__":
    wins = load(sys.argv[1:])
    by_arm = collections.defaultdict(list)
    for w in wins: by_arm[w[0]["arm"]].append(w)
    for arm, ws in by_arm.items():
        rows, curve = analyse(ws, arm)
        for key in ("round", "faction"):
            print(f"  by {key}:", {k: f"n={v[0]} {v[1]:+.2f}+-{v[2]:.2f}" for k, v in split(rows, curve, key).items()})
        print("  curve: mean (option minus rule) VP / win-share over windows where the option exists; n; share better")
        def okey(n):
            return (0, int(n[1:])) if n[0] in "tb" and n[1:].isdigit() else (1, 0)
        for n in sorted(curve, key=okey):
            v = curve[n]
            print(f"    {n:>5}: n={len(v):2d} VP {mean([x[0] for x in v]):+.3f} (SE {statistics.stdev([x[0] for x in v]) / math.sqrt(len(v)) if len(v) > 1 else float('nan'):.3f}) z {mean([x[1] for x in v]):+.3f}  better {sum(x[0] > 0.05 for x in v)}/{len(v)}")

def prod_relative(dirs):
    """Production arm: value against the budget relative to the rule bot's own spend (bins of the share b / rule spend)."""
    bins = collections.defaultdict(list)
    for head, cands, alias in load(dirs):
        if head["arm"] != "prod": continue
        spent = head["prod"]["rule_spent"]
        if spent <= 0: continue
        vals = {n: per_salt(c, "vp") for n, c in cands.items()}
        for a, s in alias.items(): vals[a] = vals[s]
        rule = mean(vals["rule"])
        for n, v in vals.items():
            if n[0] != "b": continue
            share = int(n[1:]) / spent
            key = "0%" if share == 0 else "<25%" if share < .25 else "<50%" if share < .5 else "<75%" if share < 1 else "100%+"
            bins[key].append(mean(v) - rule)
    for k in ("0%", "<25%", "<50%", "<75%", "100%+"):
        v = bins[k]
        if v: print(f"  budget {k:>5} of the rule spend: n={len(v)} mean VP vs rule {mean(v):+.3f}")

if __name__ == "__main__" and len(sys.argv) > 1:
    prod_relative(sys.argv[1:])
