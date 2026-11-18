#!/usr/bin/env python3
"""Paired diagnosis of two arms from fakeopp_diag dumps (docs/MCTS_FAKEOPP_DIAGNOSIS.md).
usage: pair_report.py DIAG.jsonl[,..] [REF ARM]
(1) the first divergence of each seed: question kind, round, the two picks, the VP of both arms at the end of that round;
(2) per-round state at the round's first action-phase question (net seat and the mean rival), VP by source, own actions by type;
(3) the opponents acting on the net seat: ships (cost) and planets lost to other seats' turns, per round."""
import json, math, re, sys
from collections import Counter, defaultdict

ref, arm = (sys.argv[2], sys.argv[3]) if len(sys.argv) > 3 else ("normal", "fakeopp")
games = defaultdict(dict)
for p in sys.argv[1].split(","):
    for l in open(p):
        g = json.loads(l)
        a, i = g["id"].rsplit("-", 1)
        games[int(i)][a] = g
pairs = [(v[ref], v[arm]) for _, v in sorted(games.items()) if ref in v and arm in v]
print(f"{len(pairs)} pairs; replay end check ok: {sum(x['ok'] and y['ok'] for x, y in pairs)}")


def mse(x):
    n = len(x)
    if n < 2:
        return float("nan"), float("nan")
    m = sum(x) / n
    return m, math.sqrt(sum((v - m) ** 2 for v in x) / (n - 1) / n)


def short(pick):
    s = pick
    m = re.match(r"Turn\(Strategic \{ card: (\w+)", s)
    if m:
        return "strategic:" + m.group(1)
    for a, b in (("Turn(Tactical)", "tactical"), ("Turn(Pass)", "pass"), ("Turn(EndTurn)", "end_turn"), ("Decline", "decline"), ("Done", "done")):
        if s.startswith(a):
            return b
    if "Open { with" in s:
        return "transaction"
    if "card: " in s and "Play" in s:
        return "component:ActionCard"
    if s.startswith("Turn("):
        return "component:" + s[5:].split("(")[0].split(" ")[0]
    return s.split("(")[0] + ":" + (s.split("(")[1][:30] if "(" in s else "")


def vp_end_round(g, r):
    # VP of the net seat after round r (status scored): the snap of round r+1 or the end.
    for rr, sn in g["snap"]:
        if rr == r + 1:
            return sn[g["net"]][0]
    return g["end"][g["net"]][0]


def won(g):
    return max(g["vp"]) >= 10 and g["vp"][g["net"]] == max(g["vp"])


# ---- (1) first divergence
print("\n(1) first divergence")
kinds = Counter()
rounds = Counter()
picks = Counter()
dv_vp = []
dv_rows = defaultdict(list)
for x, y in pairs:
    k0 = next((k for k, (a, b) in enumerate(zip(x["ix"], y["ix"])) if a != b), None)
    if k0 is None:
        continue
    dx = next((d for d in x["dec"] if d[0] == k0), None)
    dy = next((d for d in y["dec"] if d[0] == k0), None)
    if not dx or not dy:
        kinds["not-net"] += 1
        continue
    kinds[dx[3] or dx[5][:20]] += 1
    rounds[dx[1]] += 1
    pk = (dx[3], short(dx[6]), short(dy[6]))
    picks[pk] += 1
    r = dx[1]
    dvx, dvy = vp_end_round(x, r), vp_end_round(y, r)
    dv_vp.append(dvy - dvx)
    dv_rows[dx[3]].append((dvy - dvx, won(y) - won(x)))
print("  kind:", dict(kinds.most_common()))
print("  round:", dict(sorted(rounds.items())))
print("  (kind, normal pick, fake pick) top 30:")
for k, n in picks.most_common(30):
    print(f"    {n:3d} {k}")
m, s = mse(dv_vp)
print(f"  VP at the end of the divergence round, fake - normal: {m:+.2f} +- {s:.2f}")
for k, v in dv_rows.items():
    if len(v) > 2:
        a, sa = mse([t[0] for t in v])
        b, sb = mse([t[1] for t in v])
        print(f"    {k:10s} n={len(v):3d} dVP(round) {a:+.2f} +- {sa:.2f}  dwin {100 * b:+.1f} +- {100 * sb:.1f}")

# ---- (2) state per round
FIELDS = ["vp", "planets", "res", "inf", "tactic", "fleet", "strat", "shipcost/2", "ships", "ground", "struct", "techs", "tg"]
print("\n(2) state at the first action-phase question of each round (net seat; paired over seeds both arms reach the round)")
print("  round  " + " ".join(f"{f:>16s}" for f in FIELDS))
for r in range(1, 9):
    rows_d = defaultdict(list)
    rows_r = defaultdict(list)
    n = 0
    for x, y in pairs:
        sx = dict((rr, sn) for rr, sn in x["snap"])
        sy = dict((rr, sn) for rr, sn in y["snap"])
        if r not in sx or r not in sy:
            continue
        n += 1
        for j, f in enumerate(FIELDS):
            a, b = sx[r][x["net"]][j], sy[r][y["net"]][j]
            if f == "shipcost/2":
                a, b = a / 2, b / 2
            rows_d[f].append(b - a)
            rows_r[f].append(a)
    if n < 5:
        continue
    print(f"  r{r} n={n:3d} " + " ".join(f"{mse(rows_r[f])[0]:6.2f}{mse(rows_d[f])[0]:+5.2f}+-{mse(rows_d[f])[1]:.2f}" for f in FIELDS))
print("  rivals (mean of the 3 other seats), same layout")
for r in range(1, 9):
    rows_d = defaultdict(list)
    rows_r = defaultdict(list)
    n = 0
    for x, y in pairs:
        sx = dict((rr, sn) for rr, sn in x["snap"])
        sy = dict((rr, sn) for rr, sn in y["snap"])
        if r not in sx or r not in sy:
            continue
        n += 1
        for j, f in enumerate(FIELDS):
            a = sum(sx[r][s][j] for s in range(4) if s != x["net"]) / 3
            b = sum(sy[r][s][j] for s in range(4) if s != y["net"]) / 3
            if f == "shipcost/2":
                a, b = a / 2, b / 2
            rows_d[f].append(b - a)
            rows_r[f].append(a)
    if n < 5:
        continue
    print(f"  r{r} n={n:3d} " + " ".join(f"{mse(rows_r[f])[0]:6.2f}{mse(rows_d[f])[0]:+5.2f}+-{mse(rows_d[f])[1]:.2f}" for f in FIELDS))

# VP by source (net seat), per game and by round group
print("\n  net-seat VP by source per game (and in rounds 1-4 / 5+): normal, fake")
src = defaultdict(lambda: [[0, 0], [0, 0], [0, 0]])
for side, pr in enumerate(zip(*pairs)):
    for g in pr:
        for r, ph, seat, d, reason in g["vp_rows"]:
            if seat != g["net"]:
                continue
            key = reason.split("(")[0]
            if key.startswith("Objective") or key.startswith("Public") or key.startswith("Secret"):
                key = reason[:40]
            src[key][0][side] += d
            src[key][1 if r <= 4 else 2][side] += d
agg = defaultdict(lambda: [[0, 0], [0, 0], [0, 0]])
for k, v in src.items():
    kk = k
    if "Secret" in k:
        kk = "secret"
    elif "Public" in k or "Objective" in k:
        kk = "public:" + k[:28]
    for a in range(3):
        for b in range(2):
            agg[kk][a][b] += v[a][b]
for k, v in sorted(agg.items(), key=lambda kv: -abs(kv[1][0][1] - kv[1][0][0])):
    n = len(pairs)
    print(f"    {k:42s} game {v[0][0] / n:5.2f} {v[0][1] / n:5.2f} ({(v[0][1] - v[0][0]) / n:+.2f})  r1-4 {v[1][0] / n:5.2f} {v[1][1] / n:5.2f}  r5+ {v[2][0] / n:5.2f} {v[2][1] / n:5.2f}")
print("  rivals' VP by source per game (sum of 3): normal, fake")
ragg = defaultdict(lambda: [0, 0])
for side, pr in enumerate(zip(*pairs)):
    for g in pr:
        for r, ph, seat, d, reason in g["vp_rows"]:
            if seat == g["net"]:
                continue
            k = reason.split("(")[0]
            ragg[k][side] += d
for k, v in sorted(ragg.items(), key=lambda kv: -abs(kv[1][1] - kv[1][0])):
    print(f"    {k:42s} {v[0] / len(pairs):5.2f} {v[1] / len(pairs):5.2f} ({(v[1] - v[0]) / len(pairs):+.2f})")

# own actions by type per round
print("\n  net-seat action-menu answers per round by type (rounds both arms play): normal, fake")
for r in range(1, 8):
    c = [Counter(), Counter()]
    n = 0
    for x, y in pairs:
        if x["round"] < r or y["round"] < r:
            continue
        n += 1
        for side, g in enumerate((x, y)):
            for d in g["dec"]:
                if d[1] == r and d[2] == 1 and d[5].startswith("Turn(ActionMenu"):
                    t = short(d[6]).split(":")[0]
                    c[side][t] += 1
                    c[side]["turns"] += 1
                if d[1] == r and d[2] == 1 and d[5].startswith("Turn(Closing"):
                    c[side]["closing:" + short(d[6]).split(":")[0]] += 1
    keys = sorted(set(c[0]) | set(c[1]))
    print(f"    r{r} n={n:3d} " + "  ".join(f"{k} {c[0][k] / n:.2f}/{c[1][k] / n:.2f}" for k in keys))
# strategic actions by card (whole game) and secondaries followed
cc = [Counter(), Counter()]
fol = [Counter(), Counter()]
for side, pr in enumerate(zip(*pairs)):
    for g in pr:
        for d in g["dec"]:
            if d[5].startswith("Turn(ActionMenu") or d[5].startswith("Turn(Closing"):
                s = short(d[6])
                if s.startswith("strategic") or s.startswith("component"):
                    cc[side][s] += 1
            if d[3] == "secondary":
                card = re.search(r"card: (\w+)", d[5])
                cname = card.group(1) if card else d[5][:30]
                fol[side][cname + (":decline" if short(d[6]) == "decline" else ":follow")] += 1
print("  strategic / component actions per game: " + ", ".join(f"{k} {cc[0][k] / len(pairs):.2f}/{cc[1][k] / len(pairs):.2f}" for k in sorted(set(cc[0]) | set(cc[1]))))
print("  secondary answers per game: " + ", ".join(f"{k} {fol[0][k] / len(pairs):.2f}/{fol[1][k] / len(pairs):.2f}" for k in sorted(set(fol[0]) | set(fol[1]))))

# ---- (3) the opponents acting on the net seat
print("\n(3) ships (cost) and planets the net seat loses during OTHER seats' turns, and what it takes from them, per round")
for r in range(1, 8):
    acc = [[0.0] * 6, [0.0] * 6]
    n = 0
    for x, y in pairs:
        if x["round"] < r or y["round"] < r:
            continue
        n += 1
        for side, g in enumerate((x, y)):
            net = g["net"]
            for rr, ph, act, seat, c in g["loss"]:
                if rr != r or ph != 1:
                    continue
                if seat == net and act != net:
                    acc[side][0] += c / 2
                if seat != net and act == net:
                    acc[side][2] += c / 2
                if seat == net and act == net:
                    acc[side][4] += c / 2
            for rr, ph, act, fr, to, name in g["planet"]:
                if rr != r:
                    continue
                if fr == net and to != net:
                    acc[side][1] += 1
                if to == net and fr not in (net, 255):
                    acc[side][3] += 1
                if to == net and fr == 255:
                    acc[side][5] += 1
    lab = ["own ship cost lost on their turns", "planets lost", "their ship cost killed on our turns", "planets taken from them", "own cost lost on our turns", "neutral planets taken"]
    print(f"  r{r} n={n:3d} " + "; ".join(f"{lab[i]} {acc[0][i] / n:.2f}/{acc[1][i] / n:.2f}" for i in range(6)))

# ---- real own turns left in the round at the fake search's roots (the simulation's own turns per line: 5.24 in the bench)
print("\n(3b) own action-menu answers left in the round (this one included) at action-phase tree questions with 2+ options, per arm")
for side, name in ((0, ref), (1, arm)):
    tot, n = 0, 0
    byk = defaultdict(lambda: [0, 0])
    for pr in pairs:
        g = pr[side]
        menus = [(d[0], d[1]) for d in g["dec"] if d[2] == 1 and d[5].startswith("Turn(ActionMenu")]
        for d in g["dec"]:
            if d[2] != 1 or not d[3] or d[4] < 2:
                continue
            left = sum(1 for k, r in menus if r == d[1] and k >= d[0])
            tot += left
            n += 1
            byk[d[3]][0] += left
            byk[d[3]][1] += 1
    print(f"  {name}: {tot / max(1, n):.2f} over {n} questions; " + ", ".join(f"{k} {v[0] / v[1]:.2f} (n{v[1]})" for k, v in sorted(byk.items()) if v[1] > 20))
