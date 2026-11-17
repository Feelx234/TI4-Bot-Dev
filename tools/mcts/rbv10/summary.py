#!/usr/bin/env python3
"""Arms table of docs/MCTS_RB_V10.md. usage: summary.py REF ARM [ARM ...]   (tags as bench.py writes them, e.g. ref-480 i2-480 v10-960;
`ref-960` joins ref-480 and ref-480-480). Reads /root/deploytmp/rbv10/<tag>.jsonl (result lines) and <tag>.pace.jsonl (vp_pace over the
answer log, any number of games).

Result lines (all games): games, errors, unfinished, rounds (mean, share ending in round <=6), rule-bot VP per round (final VP / rounds,
mean over the 3 rule seats), seconds per game, the net seat's win / VP / margin and their paired diffs (by seed) against REF.
Pace lines (replayed games): per rule bot per round, VP by source (public objectives, secrets, Imperial primary, other), command-token
income (every token gained), planets at the start of the action phase in rounds 3 and 5, and the share of rule-bot status phases from
round 3 with no public objective scoreable."""
import gzip, json, math, os, sys
from collections import defaultdict

O = "/root/deploytmp/rbv10"


def lines(tag, kind):
    parts = ["ref-480", "ref-480-480"] if tag == "ref-960" else [tag]
    for p in parts:
        try:
            path = f"{O}/{p}{kind}"
            fh = gzip.open(path + ".gz", "rt") if not os.path.exists(path) and os.path.exists(path + ".gz") else open(path)
            for line in fh:
                yield json.loads(line)
        except FileNotFoundError:
            pass


def load(tag):
    allres = list(lines(tag, ".jsonl"))
    res = {g["seed"]: g for g in allres if g.get("finished") and not g.get("error")}
    pace = {g["seed"]: g for g in lines(tag, ".pace.jsonl") if g.get("ok", True)}
    return allres, res, pace


def net(g):
    p, vp = g["place"], g["vp"]
    return g["z"][p], vp[p], vp[p] - max(v for i, v in enumerate(vp) if i != p)


def mean(x):
    return sum(x) / len(x) if x else float("nan")


def paired(a, b, k, scale=1.0):
    seeds = sorted(set(a) & set(b))
    d = [(net(b[s])[k] - net(a[s])[k]) * scale for s in seeds]
    if len(d) < 2:
        return float("nan"), float("nan")
    m = mean(d)
    se = math.sqrt(sum((x - m) ** 2 for x in d) / (len(d) - 1) / len(d))
    return m, se


def pace_stats(pace):
    src = defaultdict(float)
    tok = 0.0
    seat_rounds = 0
    planets = {3: [], 5: []}
    empty = [0, 0]
    for g in pace.values():
        n = g["net"]
        rounds = g["round"]
        rule = [s for s in range(4) if s != n]
        seat_rounds += 3 * rounds
        for r, ph, s, d, why in g["vp_rows"]:
            if s == n:
                continue
            key = "public" if why == "Objective" else "secret" if why == "SecretObjective" else "imperial" if why == "ImperialPrimary" else "other"
            src[key] += d
        for r, ph, s, dt, df, ds, lab in g["tok"]:
            if s == n or lab == "start":
                continue
            tot = dt + df + ds
            if tot > 0:
                tok += tot
        for r, start, _, _ in g["econ"]:
            if r in planets and start:
                planets[r].extend(start[s][0] for s in rule)
        for r, per, _, _ in g["status"]:
            if r >= 3:
                for s in rule:
                    empty[1] += 1
                    empty[0] += per[s][0] + per[s][1] == 0
    sr = max(seat_rounds, 1)
    return {
        "n": len(pace),
        "public": src["public"] / sr, "secret": src["secret"] / sr, "imperial": src["imperial"] / sr, "other": src["other"] / sr,
        "tokens": tok / sr, "pl3": mean(planets[3]), "pl5": mean(planets[5]), "empty": empty[0] / max(empty[1], 1),
    }


def main():
    tags = sys.argv[1:]
    _, ref, _ = load(tags[0])
    print("| arm | games | err/unfin | rounds | ends <=6 | RB VP/round | RB pub/sec/imp/other per round (replayed) | RB empty status r3+ | RB tokens/r | RB planets r3/r5 | net win % | net VP | d win (pts) | d VP | d margin | s/game |")
    print("|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|")
    for tag in tags:
        allres, res, pace = load(tag)
        games = list(res.values())
        err = sum(1 for g in allres if g.get("error"))
        unfin = sum(1 for g in allres if not g.get("finished"))
        rounds = mean([g["round"] for g in games])
        short = mean([1.0 if g["round"] <= 6 else 0.0 for g in games]) * 100
        rbvp = mean([v / g["round"] for g in games for i, v in enumerate(g["vp"]) if i != g["place"]])
        secs = mean([g.get("seconds", 0) for g in games])
        win = mean([net(g)[0] for g in games]) * 100
        nvp = mean([net(g)[1] for g in games])
        ps = pace_stats(pace)
        if tag == tags[0]:
            dw = dv = dm = ""
        else:
            dw = "%+.1f +- %.1f" % paired(ref, res, 0, 100.0)
            dv = "%+.2f +- %.2f" % paired(ref, res, 1)
            dm = "%+.2f +- %.2f" % paired(ref, res, 2)
        src = "%.3f/%.3f/%.3f/%.3f (n=%d)" % (ps["public"], ps["secret"], ps["imperial"], ps["other"], ps["n"]) if ps["n"] else ""
        emp = "%.0f%%" % (ps["empty"] * 100) if ps["n"] else ""
        tk = "%.2f" % ps["tokens"] if ps["n"] else ""
        pl = "%.1f/%.1f" % (ps["pl3"], ps["pl5"]) if ps["n"] else ""
        print(f"| {tag} | {len(games)} | {err}/{unfin} | {rounds:.2f} | {short:.0f}% | {rbvp:.3f} | {src} | {emp} | {tk} | {pl} | {win:.1f} | {nvp:.2f} | {dw} | {dv} | {dm} | {secs:.1f} |")


main()
