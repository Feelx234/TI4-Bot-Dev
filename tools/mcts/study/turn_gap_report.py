#!/usr/bin/env python3
"""Reports of docs/STUDY_TURN_ABSTRACTION_SEARCH.md (read-only, seconds).

  turn_gap_report.py census GAPS.jsonl
      what the table does between two consecutive own turns (the output of the `turn_gap` binary).
  turn_gap_report.py drift ROWS.jsonl RESULTS.jsonl LOG [GAPS.jsonl]
      how the net's root value moves inside an own turn and over the foreign interlude (the `move_iso` rows and the ROOTDIAG lines of
      a TI4_TURN_DIAG=1 run), and how much of the interlude's move the abstract tokens {strategy card, other, pass} explain against
      summaries of what really happened (needs GAPS.jsonl of the same games).
"""
import collections, json, math, sys


def mean(x):
    return sum(x) / len(x) if x else float("nan")


def sd(x):
    m = mean(x)
    return math.sqrt(sum((v - m) ** 2 for v in x) / max(1, len(x) - 1)) if x else float("nan")


def act_class(text):
    if text.startswith("Turn(Tactical"):
        return "tactical"
    if text.startswith("Turn(Strategic"):
        return "strategic"
    if text.startswith("Turn(Pass"):
        return "pass"
    return "component"


def census(path, out=sys.stdout):
    games = [json.loads(l) for l in open(path)]
    gaps = [g for game in games for g in game["gaps"]]
    inter = [g for g in gaps if "gap" in g and not g["next_round"]]
    turnover = [g for g in gaps if "gap" in g and g["next_round"]]
    none = [g for g in gaps if "gap" not in g]
    p = lambda *a: print(*a, file=out)
    p(f"games {len(games)}, replay fingerprint ok {sum(g['ok'] for g in games)}, own turns {len(gaps)}")
    p(f"  followed by a foreign interlude inside the round {len(inter)}, over the round's end {len(turnover)}, by no other seat's action {len(none)}")

    def block(name, rows, key):
        if not rows:
            return
        d = [g[key] for g in rows]
        n = len(d)
        share = lambda f: 100.0 * sum(1 for x in d if f(x)) / n
        p(f"\n== {name} (n = {n})")
        p(f"  systems with a unit or control change: mean {mean([x['sys'] for x in d]):.2f}, none in {share(lambda x: x['sys'] == 0):.1f} %")
        p(f"  ... inside the own zone (own systems + neighbours): mean {mean([x['zone'] for x in d]):.2f}, at least one in {share(lambda x: x['zone'] > 0):.1f} %")
        p(f"  ... in a system with own units or planets: mean {mean([x['own_sys'] for x in d]):.2f}, at least one in {share(lambda x: x['own_sys'] > 0):.1f} %")
        f = lambda i: mean([x["flips"][i] for x in d])
        p(f"  planets changing controller: own lost {f(0):.3f}, own gained {f(1):.3f}, others took a free planet {f(2):.3f}, others took a foreign seat's planet {f(3):.3f}")
        p(f"  any planet changed controller in {share(lambda x: sum(x['flips']) > 0):.1f} %; an own planet lost in {share(lambda x: x['flips'][0] > 0):.1f} %")
        l = lambda i: mean([x["lost"][i] for x in d])
        g_ = lambda i: mean([x["gained"][i] for x in d])
        p(f"  units removed (net per unit type): own ships {l(0):.3f}, own ground {l(1):.3f}, own structures {l(2):.3f}; others' ships {l(3):.3f}, ground {l(4):.3f}, structures {l(5):.3f}")
        p(f"  units added (net per unit type): own ships {g_(0):.3f}, own ground {g_(1):.3f}, own structures {g_(2):.3f}; others' ships {g_(3):.3f}, ground {g_(4):.3f}, structures {g_(5):.3f}")
        p(f"  own units lost in {share(lambda x: sum(x['lost'][:3]) > 0):.1f} %; others' units added in {share(lambda x: sum(x['gained'][3:]) > 0):.1f} %")
        p(f"  VP: others {mean([x['other_vp'] for x in d]):.3f} (any in {share(lambda x: x['other_vp'] > 0):.1f} %), own {mean([x['own_vp'] for x in d]):.3f}")
        e = lambda i: mean([x["econ"][i] for x in d])
        p(f"  own pools, mean change: tactic {e(0):+.3f}, fleet {e(1):+.3f}, strategy {e(2):+.3f}, trade goods {e(3):+.3f}, commodities {e(4):+.3f}")
        p(f"  own strategy token spent in {share(lambda x: x['econ'][2] < 0):.1f} %; own goods changed in {share(lambda x: x['econ'][3] != 0 or x['econ'][4] != 0):.1f} %")

    block("own turn (A -> B), turns followed by an interlude", inter, "turn")
    block("foreign interlude inside a round (B -> C)", inter, "gap")
    block("interlude over the round's end (others' last actions, status, agenda, strategy phase)", turnover, "gap")

    # The other seats' actions in an interlude inside the round, by class: what the three-way split calls what.
    c = collections.Counter()
    per = []
    cards = collections.Counter()
    for g in inter:
        k = collections.Counter(act_class(a[1]) for a in g["acts"])
        c.update(k)
        per.append(k)
        for a in g["acts"]:
            if act_class(a[1]) == "strategic":
                cards[a[1].split("card: ")[1].split(",")[0].split(" ")[0]] += 1
    tot = sum(c.values())
    p(f"\n== other seats' actions per interlude inside a round: {tot / len(inter):.2f} (tree questions of other seats {mean([g['asks'] for g in inter]):.1f})")
    for k in ("tactical", "strategic", "component", "pass"):
        p(f"  {k:10s} {100.0 * c[k] / tot:5.1f} %   per interlude {c[k] / len(inter):.2f}")
    p(f"  'other' of the three-way split (tactical + component) {100.0 * (c['tactical'] + c['component']) / tot:.1f} %; with pass {100.0 * (tot - c['strategic']) / tot:.1f} %")
    p(f"  interludes with no strategic action at all {100.0 * sum(1 for k in per if k['strategic'] == 0) / len(per):.1f} %")
    p(f"  own secondary questions per interlude {mean([g['follow'] + g['skip'] for g in inter]):.2f}, followed {mean([g['follow'] for g in inter]):.2f}")
    p("  strategic actions by card: " + ", ".join(f"{k} {v}" for k, v in cards.most_common()))

    # What the label 'other' hides: the spread of real effects among interludes with the same abstract token string.
    by = collections.defaultdict(list)
    for g in inter:
        key = tuple(sorted(("S" if act_class(a[1]) == "strategic" else "P" if act_class(a[1]) == "pass" else "O") for a in g["acts"]))
        by[key].append(g["gap"])
    p("\n== same abstract tokens, different worlds (the 6 most frequent token multisets; S strategy card, O other, P pass)")
    for key, d in sorted(by.items(), key=lambda kv: -len(kv[1]))[:6]:
        p(f"  {''.join(key):6s} n {len(d):5d}: zone systems changed mean {mean([x['zone'] for x in d]):.2f} sd {sd([x['zone'] for x in d]):.2f};"
          f" own units lost in {100.0 * sum(1 for x in d if sum(x['lost'][:3]) > 0) / len(d):.1f} %; a planet changed controller in"
          f" {100.0 * sum(1 for x in d if sum(x['flips']) > 0) / len(d):.1f} %; others' VP in {100.0 * sum(1 for x in d if x['other_vp'] > 0) / len(d):.1f} %")
    only_o = [g["gap"] for g in inter if g["acts"] and all(act_class(a[1]) in ("tactical", "component") for a in g["acts"])]
    if only_o:
        p(f"  interludes of 'other' actions only (n {len(only_o)}): zone systems changed 0 / 1-2 / 3+: "
          f"{100.0 * sum(1 for x in only_o if x['zone'] == 0) / len(only_o):.1f} / {100.0 * sum(1 for x in only_o if 1 <= x['zone'] <= 2) / len(only_o):.1f} /"
          f" {100.0 * sum(1 for x in only_o if x['zone'] >= 3) / len(only_o):.1f} %")

    # Per round: the whole of what the other three seats did between the own first and last action menu.
    per_round = collections.defaultdict(lambda: collections.Counter())
    rounds = collections.Counter()
    for game in games:
        seen = set()
        for g in game["gaps"]:
            if "gap" not in g:
                continue
            r = g["round"]
            if r not in seen:
                seen.add(r)
                rounds[r] += 1
            x = g["gap"]
            k = per_round[r]
            k["zone"] += x["zone"]
            k["sys"] += x["sys"]
            k["own_lost_planets"] += x["flips"][0]
            k["others_planets"] += x["flips"][2] + x["flips"][3]
            k["own_units_lost"] += sum(x["lost"][:3])
            k["others_units_lost"] += sum(x["lost"][3:])
            k["others_units_added"] += sum(x["gained"][3:])
            k["other_vp"] += x["other_vp"]
            k["follow"] += g["follow"]
            k["acts"] += len(g["acts"])
    p("\n== per round and game, summed over the interludes that START in the round (the status phase and agenda are in the last one)")
    p("  round games | others' actions | systems changed (in the own zone) | planets: others took, own lost | units: others' added, others' removed, own removed | others' VP | own follows")
    for r in sorted(rounds):
        n, k = rounds[r], per_round[r]
        p(f"  {r:5d} {n:5d} | {k['acts'] / n:5.1f} | {k['sys'] / n:5.1f} ({k['zone'] / n:4.1f}) | {k['others_planets'] / n:4.2f}, {k['own_lost_planets'] / n:4.2f} |"
          f" {k['others_units_added'] / n:5.1f}, {k['others_units_lost'] / n:5.1f}, {k['own_units_lost'] / n:4.2f} | {k['other_vp'] / n:4.2f} | {k['follow'] / n:4.2f}")


def ols_r2(xs, y):
    """R^2 and adjusted R^2 of y on the columns xs (with an intercept): normal equations, Gauss elimination."""
    n, k = len(y), len(xs[0]) + 1
    a = [[0.0] * (k + 1) for _ in range(k)]
    for row, t in zip(xs, y):
        v = [1.0] + list(row)
        for i in range(k):
            for j in range(k):
                a[i][j] += v[i] * v[j]
            a[i][k] += v[i] * t
    for i in range(k):
        a[i][i] += 1e-6
    for i in range(k):
        piv = max(range(i, k), key=lambda r: abs(a[r][i]))
        a[i], a[piv] = a[piv], a[i]
        for r in range(k):
            if r != i and a[i][i] != 0.0:
                f = a[r][i] / a[i][i]
                for j in range(i, k + 1):
                    a[r][j] -= f * a[i][j]
    beta = [a[i][k] / a[i][i] if a[i][i] else 0.0 for i in range(k)]
    m = mean(y)
    ss_tot = sum((t - m) ** 2 for t in y)
    ss_res = sum((t - sum(b * v for b, v in zip(beta, [1.0] + list(row)))) ** 2 for row, t in zip(xs, y))
    r2 = 1.0 - ss_res / ss_tot if ss_tot else 0.0
    return r2, 1.0 - (1.0 - r2) * (n - 1) / max(1, n - k)


def drift(rows_path, results_path, log_path, gaps_path=None, out=sys.stdout):
    p = lambda *a: print(*a, file=out)
    seeds = [json.loads(l)["seed"] for l in open(results_path)]
    ids = {json.loads(l)["id"]: json.loads(l)["seed"] for l in open(results_path)}
    roots, game, last = collections.defaultdict(dict), -1, None
    for l in open(log_path, errors="replace"):
        if not l.startswith("ROOTDIAG "):
            continue
        r = json.loads(l[9:])
        if last is None or r["n"] < last:
            game += 1
        last = r["n"]
        if game < len(seeds):
            roots[seeds[game]][r["n"]] = r
    gaps = {}
    if gaps_path:
        for l in open(gaps_path):
            g = json.loads(l)
            gaps[g["seed"]] = g["gaps"]
    recs = []
    for l in open(rows_path):
        g = json.loads(l)
        seed, own, rs = ids.get(g["id"]), g["net"], roots.get(ids.get(g["id"]), {})
        rows = g["rows"]
        # Own turns: the own action menus (not a transaction Open), the last own searched root before the next seat's menu.
        turns = []
        cur = None
        for n, rnd, _ph, seat, kind, _ask, played, opts in rows:
            if seat == own:
                if kind == "menu" and not (opts and 0 <= played < len(opts) and opts[played].startswith("Turn(Open")):
                    if cur:
                        turns.append(cur)
                    cur = {"n": n, "round": rnd, "last_own": None, "foreign": False}
                if cur and not cur["foreign"] and n in rs:
                    root = rs[n]
                    if played in root["cands"]:
                        q = root["q"][root["cands"].index(played)]
                        if q >= 0:
                            cur["last_own"] = q
            elif cur and kind == "menu" and not (opts and opts[0].startswith("Turn(Open")):
                cur["foreign"] = True
        if cur:
            turns.append(cur)
        gg = gaps.get(seed)
        for i, t in enumerate(turns[:-1]):
            nx = turns[i + 1]
            if t["n"] not in rs or nx["n"] not in rs or t["last_own"] is None:
                continue
            v0, v1, ve = rs[t["n"]]["v"], rs[nx["n"]]["v"], t["last_own"]
            rec = {"seed": seed, "round": t["round"], "same_round": nx["round"] == t["round"], "foreign": t["foreign"], "own": ve - v0, "gap": v1 - ve, "total": v1 - v0, "v0": v0}
            if gg is not None and i < len(gg):
                rec["census"] = gg[i]
            recs.append(rec)
    inter = [r for r in recs if r["foreign"] and r["same_round"]]
    over = [r for r in recs if r["foreign"] and not r["same_round"]]
    p(f"own turns with a searched menu root at both ends: {len(recs)}; with a foreign interlude inside the round {len(inter)}, over the round's end {len(over)}")
    for name, rows in (("inside a round", inter), ("over the round's end", over)):
        if not rows:
            continue
        p(f"\n== value of the own seat (win probability, points = x100), {name} (n = {len(rows)})")
        for k, label in (("own", "own turn: Q of the last own pick - net value at the menu"), ("gap", "interlude: net value at the next own menu - that Q"), ("total", "menu to next menu")):
            x = [100.0 * r[k] for r in rows]
            p(f"  {label:62s} mean {mean(x):+6.2f}  sd {sd(x):5.2f}  mean |.| {mean([abs(v) for v in x]):5.2f}")
    if not gaps:
        return
    rows = [r for r in inter if "census" in r and "gap" in r["census"]]
    if len(rows) < 50:
        p("too few joined turns")
        return

    def tokens(r):
        k = collections.Counter(act_class(a[1]) for a in r["census"]["acts"])
        return [k["strategic"], k["tactical"] + k["component"], k["pass"]]

    def tokens_by_seat(r):
        # Per other seat (by seat id): strategy cards played, other actions, passed.
        v = collections.defaultdict(lambda: [0, 0, 0])
        for seat, text in r["census"]["acts"]:
            c = act_class(text)
            v[seat][0 if c == "strategic" else 2 if c == "pass" else 1] += 1
        out = []
        for seat in sorted(v):
            out += v[seat]
        return (out + [0] * 9)[:9]

    def cards(r):
        names = ["Leadership", "Diplomacy", "Politics", "Construction", "Trade", "Warfare", "Technology", "Imperial"]
        v = [0] * 8
        for _seat, text in r["census"]["acts"]:
            if act_class(text) == "strategic":
                for i, nme in enumerate(names):
                    if nme in text:
                        v[i] += 1
        return v

    def effects(r):
        x = r["census"]["gap"]
        return [x["zone"], x["own_sys"], x["sys"], x["flips"][0], x["flips"][2] + x["flips"][3], sum(x["lost"][:3]), sum(x["lost"][3:]), sum(x["gained"][3:]),
                x["other_vp"], x["econ"][2], x["econ"][3], r["census"]["follow"]]

    base = [[r["v0"], r["round"]] for r in rows]
    for key, name in (("gap", "the interlude's value move (net value at the next own menu - Q of the last own pick)"), ("total", "the move from menu to next menu (net values only; the own turn is in it)")):
        y = [100.0 * r[key] for r in rows]
        p(f"\n== how much of {name} do summaries explain? (n = {len(rows)}, sd {sd(y):.2f} points; R^2, adjusted R^2)")
        for label, cols in (
            ("position only (value at the menu, round)", base),
            ("+ abstract tokens: counts of strategy cards, other actions, passes", [b + tokens(r) for b, r in zip(base, rows)]),
            ("+ abstract tokens per other seat and which cards", [b + tokens_by_seat(r) + cards(r) for b, r in zip(base, rows)]),
            ("+ what really changed (12 summaries of the census)", [b + effects(r) for b, r in zip(base, rows)]),
            ("+ tokens per seat, cards and what really changed", [b + tokens_by_seat(r) + cards(r) + effects(r) for b, r in zip(base, rows)]),
        ):
            r2, adj = ols_r2(cols, y)
            p(f"  {label:66s} {r2:.3f}  {adj:.3f}")
    p("\n== the interlude's value move by what happened (points)")
    for label, f in (
        ("no system of the own zone changed", lambda x: x["zone"] == 0),
        ("1-2 systems of the own zone changed", lambda x: 1 <= x["zone"] <= 2),
        ("3+ systems of the own zone changed", lambda x: x["zone"] >= 3),
        ("own units removed", lambda x: sum(x["lost"][:3]) > 0),
        ("an own planet lost", lambda x: x["flips"][0] > 0),
        ("another seat scored", lambda x: x["other_vp"] > 0),
        ("nobody scored, no own loss", lambda x: x["other_vp"] == 0 and sum(x["lost"][:3]) == 0 and x["flips"][0] == 0),
    ):
        d = [100.0 * r["gap"] for r in rows if f(r["census"]["gap"])]
        if d:
            p(f"  {label:40s} n {len(d):5d}  mean {mean(d):+6.2f}  sd {sd(d):5.2f}")


if __name__ == "__main__":
    if len(sys.argv) >= 3 and sys.argv[1] == "census":
        census(sys.argv[2])
    elif len(sys.argv) >= 5 and sys.argv[1] == "drift":
        drift(sys.argv[2], sys.argv[3], sys.argv[4], sys.argv[5] if len(sys.argv) > 5 else None)
    else:
        print(__doc__)
