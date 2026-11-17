#!/usr/bin/env python3
"""Arms table of docs/MCTS_RB_TOKENS.md. usage: summary.py default et10 et14 all
Reads /root/deploytmp/rbtokens/<arm>.jsonl (result lines) and <arm>.pace.jsonl (vp_pace over <arm>.answers.jsonl).
Per arm: rule-bot Leadership tokens bought / token income / actions per rule bot per round (rounds 1-5 mean over seat-rounds alive),
rule-bot VP per round, planets at the start of the action phase in rounds 2-5, rounds, seconds per game; the net seat's win/VP/margin
paired by seed against the first arm (mean diff +- SE)."""
import json, math, sys
from collections import defaultdict

O = "/root/deploytmp/rbtokens"


def load(arm):
    res = {}
    for line in open(f"{O}/{arm}.jsonl"):
        g = json.loads(line)
        if g.get("finished") and not g.get("error"):
            res[g["seed"]] = g
    pace = {}
    try:
        for line in open(f"{O}/{arm}.pace.jsonl"):
            g = json.loads(line)
            pace[g["seed"]] = g
    except FileNotFoundError:
        pass
    return res, pace


def net_stats(g):
    p = g["place"]
    vp = g["vp"]
    return g["z"][p], vp[p], vp[p] - max(v for i, v in enumerate(vp) if i != p)


WIN = {"p": [], "s": []}


def rule_rows(res, pace):
    """Per rule bot per round: lead bought, income, actions; planets by round."""
    acc = defaultdict(float)
    cnt = defaultdict(int)
    planets = defaultdict(float)
    pcnt = defaultdict(int)
    for seed, g in pace.items():
        net = g["net"]
        rounds = g["round"]
        holder = {x[0]: {c: s for c, s in x[2]} for x in g["start"]}
        lead = defaultdict(int)
        income = defaultdict(int)
        for r, ph, s, dt, df, ds, lab in g["tok"]:
            if lab == "start" or s == net:
                continue
            tot = dt + df + ds
            if tot <= 0 or ph == 3:
                continue
            if ph == 2 or "R52_" in lab or "Warfare" in lab or tot > 0:
                income[(r, s)] += tot
            if ph != 2 and "R52_" in lab:
                lead[(r, s)] += tot
        acts = {x[0]: x[1] for x in g["acts"]}
        for r in range(1, 6):
            if r > rounds:
                continue
            for s in range(4):
                if s == net:
                    continue
                bought = lead[(r, s)]
                if holder.get(r, {}).get("Leadership") == s:
                    bought = max(bought - 3, 0)
                    WIN["p"].append(bought)
                elif bought:
                    WIN["s"].append(bought)
                acc["lead"] += bought
                acc["income"] += income[(r, s)]
                acc["acts"] += acts.get(r, [0] * 4)[s]
                cnt["n"] += 1
        for x in g["econ"]:
            r = x[0]
            if 2 <= r <= 5:
                for s in range(4):
                    if s != net:
                        planets[r] += x[1][s][0]
                        pcnt[r] += 1
    n = max(cnt["n"], 1)
    return acc["lead"] / n, acc["income"] / n, acc["acts"] / n, {r: planets[r] / max(pcnt[r], 1) for r in range(2, 6)}


def mean_se(xs):
    n = len(xs)
    if n < 2:
        return float("nan"), float("nan")
    m = sum(xs) / n
    v = sum((x - m) ** 2 for x in xs) / (n - 1)
    return m, math.sqrt(v / n)


def main(arms):
    data = {a: load(a) for a in arms}
    base = data[arms[0]][0]
    print("| arm | games | rounds | s/game | RB lead tokens bought /r | RB token income /r | RB actions /r | RB VP/round | RB planets r2/r3/r4/r5 | net win % | net VP | d win (pts) | d VP | d margin |")
    print("|" + "---|" * 15)
    for a in arms:
        res, pace = data[a]
        rounds = [g["round"] for g in res.values()]
        secs = [g["seconds"] for g in res.values()]
        rbvp = [sum(v for i, v in enumerate(g["vp"]) if i != g["place"]) / 3 / g["round"] for g in res.values()]
        nets = [net_stats(g) for g in res.values()]
        lead, inc, acts, pl = rule_rows(res, pace) if pace else (float("nan"),) * 3 + ({r: float("nan") for r in range(2, 6)},)
        common = sorted(set(res) & set(base))
        dw = [net_stats(res[s])[0] - net_stats(base[s])[0] for s in common]
        dv = [net_stats(res[s])[1] - net_stats(base[s])[1] for s in common]
        dm = [net_stats(res[s])[2] - net_stats(base[s])[2] for s in common]
        f = lambda ms, k=1: f"{ms[0]*k:+.2f} +- {ms[1]*k:.2f}" if a != arms[0] else ""
        print(f"| {a} | {len(res)} | {sum(rounds)/len(rounds):.2f} | {sum(secs)/len(secs):.1f} | {lead:.2f} | {inc:.2f} | {acts:.2f} | {sum(rbvp)/len(rbvp):.2f} | "
              + "/".join(f"{pl[r]:.1f}" for r in range(2, 6))
              + f" | {100*sum(n[0] for n in nets)/len(nets):.1f} | {sum(n[1] for n in nets)/len(nets):.2f} | {f(mean_se(dw), 100)} | {f(mean_se(dv))} | {f(mean_se(dm))} |")
    print()
    print("rule-bot Leadership windows, rounds 1-5 (primary: tokens bought past the free 3; secondary: windows with a purchase):")
    for a in arms:
        WIN["p"].clear(); WIN["s"].clear()
        rule_rows(*data[a])
        p, q = WIN["p"], WIN["s"]
        print(f"  {a}: primary mean {sum(p)/max(len(p),1):.2f} (0: {100*sum(1 for x in p if x == 0)/max(len(p),1):.0f}%, 3+: {100*sum(1 for x in p if x >= 3)/max(len(p),1):.0f}%, n={len(p)}); "
              f"secondary mean {sum(q)/max(len(q),1):.2f} (3+: {100*sum(1 for x in q if x >= 3)/max(len(q),1):.0f}%, n={len(q)})")
    print()
    print("rounds distribution (share of games ending in round 4/5/6/7/8+):")
    for a in arms:
        rs = [g["round"] for g in data[a][0].values()]
        n = len(rs)
        print(f"  {a}: " + " / ".join(f"{100*sum(1 for r in rs if (r == k if k < 8 else r >= 8))/n:.0f}%" for k in (4, 5, 6, 7, 8)))


if __name__ == "__main__":
    main(sys.argv[1:])
