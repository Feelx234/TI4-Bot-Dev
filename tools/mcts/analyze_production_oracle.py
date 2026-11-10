#!/usr/bin/env python3
"""Analyse the output of `prodoracle headroom` (docs/MCTS_PRODUCTION_STAGE0.md, sections 0 and 2).

usage: analyze_production_oracle.py DIR [--json OUT.json]   (DIR holds o<seed>.jsonl files)

Pre-registered: cross-fit (odd/even salts) selection of the best bundle against the rule bot's own bundle, better/tie/worse at +-0.05 VP,
P(improve) = better + 0.5 tie, bootstrap over windows; material headroom = mean gain >= 0.15 VP and P(improve) >= 0.55 and lower bound > 0.
Value probe: Spearman of the value head's afterstate score against the mean playout VP, top-pick agreement, paired gain against the rule bundle.
"""
import collections
import glob
import json
import math
import random
import sys

TIE = 0.05


def load(d):
    wins = []
    for f in sorted(glob.glob(f"{d}/o*.jsonl")):
        cur = None
        for l in open(f):
            r = json.loads(l)
            if r["kind"] == "window":
                cur = dict(r, cands_out=[])
                wins.append(cur)
            elif r["kind"] == "cand" and cur is not None:
                cur["cands_out"].append(r)
    return [w for w in wins if len(w["cands_out"]) >= 3]


def seat_vals(w, c, key="vp"):
    s = w["seat"]
    return [x[key][s] for x in c["salts"] if not x.get("error")]


def mean(xs):
    return sum(xs) / len(xs) if xs else 0.0


def crossfit(w, key="vp"):
    """Mean over the two directions of (confirm mean of the selected bundle - confirm mean of the rule bundle)."""
    cs = w["cands_out"]
    per = []
    for c in cs:
        v = [x[key][w["seat"]] for x in c["salts"]]
        per.append(v)
    n = min(len(v) for v in per)
    gains = []
    for sel, conf in ((0, 1), (1, 0)):
        idx_sel = [i for i in range(n) if i % 2 == sel]
        idx_conf = [i for i in range(n) if i % 2 == conf]
        m_sel = [mean([v[i] for i in idx_sel]) for v in per]
        best = max(range(len(per)), key=lambda k: (m_sel[k], k == 0))
        if best == 0:
            gains.append(0.0)
        else:
            gains.append(mean([per[best][i] for i in idx_conf]) - mean([per[0][i] for i in idx_conf]))
    return mean(gains)


def boot(xs, f, n=10000, seed=1):
    rnd = random.Random(seed)
    out = []
    for _ in range(n):
        s = [xs[rnd.randrange(len(xs))] for _ in xs]
        out.append(f(s))
    out.sort()
    return out[int(0.025 * n)], out[int(0.975 * n)]


def pimp(gains, tie=TIE):
    b = sum(1 for g in gains if g > tie)
    t = sum(1 for g in gains if abs(g) <= tie)
    return (b + 0.5 * t) / len(gains)


def ranks(x):
    order = sorted(range(len(x)), key=lambda i: x[i])
    r = [0.0] * len(x)
    i = 0
    while i < len(order):
        j = i
        while j + 1 < len(order) and x[order[j + 1]] == x[order[i]]:
            j += 1
        for k in range(i, j + 1):
            r[order[k]] = (i + j) / 2 + 1
        i = j + 1
    return r


def spearman(a, b):
    ra, rb = ranks(a), ranks(b)
    ma, mb = mean(ra), mean(rb)
    num = sum((x - ma) * (y - mb) for x, y in zip(ra, rb))
    den = math.sqrt(sum((x - ma) ** 2 for x in ra) * sum((y - mb) ** 2 for y in rb))
    return num / den if den > 0 else float("nan")


def report(d):
    wins = load(d)
    out = {"windows": len(wins)}
    if not wins:
        return out
    print(f"{len(wins)} windows, {len(set(w['seed'] for w in wins))} games, K={wins[0]['k']}, cands per window {mean([len(w['cands_out']) for w in wins]):.1f}")
    print("by faction:", dict(collections.Counter(w["faction"] for w in wins)), " by round:", dict(sorted(collections.Counter(w["round"] for w in wins).items())))
    # A: cross-fit oracle
    for key, label in (("vp", "VP"), ("z", "win share")):
        gains = [crossfit(w, key) for w in wins]
        tie = TIE if key == "vp" else 0.01
        b = sum(1 for g in gains if g > tie)
        wo = sum(1 for g in gains if g < -tie)
        t = len(gains) - b - wo
        m = mean(gains)
        se = math.sqrt(sum((g - m) ** 2 for g in gains) / (len(gains) - 1) / len(gains)) if len(gains) > 1 else 0
        lo, hi = boot(gains, mean)
        plo, phi = boot(gains, lambda s: pimp(s, tie))
        n = len(gains)
        print(f"[A] cross-fit oracle gain in {label}: mean {m:+.3f} (SE {se:.3f}, 95% boot [{lo:+.3f},{hi:+.3f}]); better {100*b/n:.1f}% tie {100*t/n:.1f}% worse {100*wo/n:.1f}%; P(improve) {100*pimp(gains,tie):.1f}% [{100*plo:.1f},{100*phi:.1f}]")
        out[f"A_{key}"] = {"mean": m, "se": se, "lo": lo, "hi": hi, "better": b / n, "tie": t / n, "worse": wo / n, "p": pimp(gains, tie), "p_lo": plo, "p_hi": phi}
        if key == "vp":
            mat = m >= 0.15 and pimp(gains) >= 0.55 and lo > 0
            part = (m >= 0.15) or (pimp(gains) >= 0.55)
            out["A_verdict"] = "material" if mat else ("marginal" if part else "none seen")
            print("    pre-registered verdict:", out["A_verdict"])
    # in-sample oracle (optimistic) and by-candidate means
    ins = [max(mean(seat_vals(w, c)) for c in w["cands_out"]) - mean(seat_vals(w, w["cands_out"][0])) for w in wins]
    print(f"    in-sample best minus rule (optimistic, winner's curse included): {mean(ins):+.3f} VP")
    bycand = collections.defaultdict(list)
    for w in wins:
        r0 = mean(seat_vals(w, w["cands_out"][0]))
        for c in w["cands_out"][1:]:
            bycand[c["name"]].append(mean(seat_vals(w, c)) - r0)
    print("    mean VP of each bundle type minus the rule bundle (all salts, windows where it exists):")
    for k, v in sorted(bycand.items(), key=lambda kv: -mean(kv[1])):
        print(f"      {k:11s} n={len(v):3d} {mean(v):+.3f}  better {100*sum(1 for x in v if x > TIE)/len(v):.0f}% worse {100*sum(1 for x in v if x < -TIE)/len(v):.0f}%")
    out["by_cand"] = {k: [len(v), mean(v)] for k, v in bycand.items()}
    # B: value probe
    nets = sorted({k for w in wins for c in w["cands_out"] for k in (c.get("values") or {})})
    for net in nets:
        rhos, agree, chance, ruleshare, gains, regrets, picks = [], 0, 0.0, 0, [], [], 0
        for w in wins:
            cs = w["cands_out"]
            vals = [(c.get("values") or {}).get(net, {}).get("win") for c in cs]
            if any(v is None for v in vals):
                continue
            mv = [mean(seat_vals(w, c)) for c in cs]
            best = max(mv)
            pick = max(range(len(cs)), key=lambda i: (vals[i], -i))
            rhos.append(spearman(vals, mv))
            agree += mv[pick] >= best - TIE
            chance += sum(1 for x in mv if x >= best - TIE) / len(cs)
            ruleshare += mv[0] >= best - TIE
            gains.append(mv[pick] - mv[0])
            regrets.append(best - mv[pick])
            picks += 1
        if not picks:
            continue
        rhos = [r for r in rhos if r == r]
        lo, hi = boot(gains, mean)
        plo, phi = boot(gains, pimp)
        short = net.split("/")[-4] if net.count("/") > 3 else net
        print(f"[B] value probe {short}: windows {picks}; mean Spearman {mean(rhos):+.3f}; top pick equals or ties the oracle best {100*agree/picks:.1f}% (chance {100*chance/picks:.1f}%, rule bundle {100*ruleshare/picks:.1f}%); regret {mean(regrets):.3f} VP;")
        print(f"    value pick minus rule bundle (all salts): {mean(gains):+.3f} VP [boot {lo:+.3f},{hi:+.3f}], P(improve) {100*pimp(gains):.1f}% [{100*plo:.1f},{100*phi:.1f}]")
        out[f"B_{net}"] = {"rho": mean(rhos), "agree": agree / picks, "chance": chance / picks, "rule": ruleshare / picks, "regret": mean(regrets), "gain": mean(gains), "p": pimp(gains), "p_lo": plo, "p_hi": phi, "gain_lo": lo, "gain_hi": hi}
    return out


if __name__ == "__main__":
    res = report(sys.argv[1])
    if "--json" in sys.argv:
        json.dump(res, open(sys.argv[sys.argv.index("--json") + 1], "w"), indent=1)
