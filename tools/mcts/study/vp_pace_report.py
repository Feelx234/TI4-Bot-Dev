#!/usr/bin/env python3
"""Tables for docs/STUDY_VP_PACE.md from the `vp_pace` replay lines (one JSON line per game).

usage: vp_pace_report.py OUT1.jsonl [OUT2.jsonl ...]

Prints markdown tables: VP per round per source (net seat vs rule-bot average vs the human heuristic), scoreable vs scored public
objectives and secrets, the Imperial card per round, the command-token economy, passes, and the influence economy.
"""
import json
import sys
from collections import defaultdict

ROUNDS = range(1, 8)


def kind(row):
    _r, phase, _s, delta, reason = row
    if reason == "Objective":
        if phase == 1:
            return "pub_imperial"  # a public scored in the action phase: Imperial's primary
        return "pub_I" if delta == 1 else "pub_II" if delta == 2 else "pub_other"
    if reason == "SecretObjective":
        return "secret"
    if reason == "ImperialPrimary":
        return "imperial_pt"
    if reason == "Custodians":
        return "custodians"
    if reason == "SupportForTheThrone":
        return "support"
    return "other"


def tok_kind(row):
    r, phase, seat, dt, df, ds, label = row
    actor, ask, origin, picked = (label.split("|") + ["", "", "", ""])[:4]
    tot = dt + df + ds
    lab = label
    if phase == 2:
        return "status" if tot > 0 else ("status_split" if tot == 0 else "status_other")
    if tot > 0:
        if "Leadership" in lab:
            return "gain_leadership"
        if "Warfare" in lab:
            return "gain_warfare"
        return "gain_other"
    if tot == 0:
        return "move_between_pools"
    # spent
    if ds < 0 and ("secondary: true" in origin or "secondary: true" in ask):
        return "spend_secondary"
    if dt < 0 and ("Activate" in picked or "Activate" in ask or "Tactical" in ask or "Tactical" in origin):
        return "spend_tactical"
    if dt < 0 and ds == 0 and df == 0 and ("Turn" in ask):
        return "spend_tactical"
    if ds < 0:
        return "spend_secondary?"
    if df < 0:
        return "spend_fleet"
    return "spend_other"


def main(paths):
    games = [json.loads(l) for p in paths for l in open(p) if l.strip()]
    games = [g for g in games if g.get("ok")]
    n = len(games)
    print(f"games: {n} (replayed to the logged end)\n")
    rounds = [g["round"] for g in games]
    print(f"rounds: mean {sum(rounds)/n:.2f}\n")

    # --- VP per round per source
    src = ["pub_I", "pub_II", "pub_imperial", "secret", "imperial_pt", "custodians", "support", "other"]
    acc = {w: defaultdict(float) for w in ("net", "rule")}
    alive = defaultdict(int)  # games that reached round r
    for g in games:
        for r in ROUNDS:
            if g["round"] >= r:
                alive[r] += 1
        for row in g["vp_rows"]:
            r, _ph, s, d, _ = row
            if r not in ROUNDS:
                continue
            w = "net" if s == g["net"] else "rule"
            acc[w][(r, kind(row))] += d / (1 if w == "net" else 3)
    print("### VP per seat per round by source (mean over games alive in that round; rule = per rule bot)\n")
    print("| round | games | " + " | ".join(f"net {k}" for k in src) + " | net total | " + " | ".join(f"rule {k}" for k in src) + " | rule total | combined |")
    print("|" + "---|" * (2 * len(src) + 5))
    for r in ROUNDS:
        a = alive[r]
        if not a:
            continue
        nv = [acc["net"][(r, k)] / a for k in src]
        rv = [acc["rule"][(r, k)] / a for k in src]
        print(f"| {r} | {a} | " + " | ".join(f"{x:.2f}" for x in nv) + f" | {sum(nv):.2f} | " + " | ".join(f"{x:.2f}" for x in rv) + f" | {sum(rv):.2f} | {sum(nv)+3*sum(rv):.2f} |")
    print()

    # --- scoreable vs scored at the status phase
    print("### Status phase: scoreable vs scored (mean per seat; at the first status question)\n")
    print("| round | revealed I/II | net scoreable I | net scoreable II | net any public scoreable | net scored public | net secret scoreable | net secrets in hand | net secret scored | rule scoreable I | rule scoreable II | rule any public scoreable | rule scored public | rule secret scoreable | rule secrets in hand | rule secret scored |")
    print("|" + "---|" * 16)
    for r in ROUNDS:
        rows = []
        for g in games:
            st = [x for x in g["status"] if x[0] == r]
            if not st:
                continue
            _, per, rev = st[0][:3]
            scored = defaultdict(lambda: [0, 0])
            for row in g["vp_rows"]:
                if row[0] == r and row[1] == 2:
                    k = kind(row)
                    if k in ("pub_I", "pub_II"):
                        scored[row[2]][0] += 1
                    elif k == "secret":
                        scored[row[2]][1] += 1
            rows.append((g, per, rev, scored))
        if not rows:
            continue
        def agg(sel):
            v = defaultdict(float)
            c = 0
            for g, per, rev, scored in rows:
                for s, x in enumerate(per):
                    if sel(g, s):
                        c += 1
                        v["s1"] += x[0]
                        v["s2"] += x[1]
                        v["any"] += 1 if (x[0] + x[1] > 0 or scored[s][0] > 0) else 0
                        v["sc"] += scored[s][0]
                        v["sec"] += max(x[2], 0) + 0  # scoreable status secrets at the time of the look
                        v["hand"] += x[3]
                        v["ssc"] += scored[s][1]
            return {k: v[k] / max(c, 1) for k in ("s1", "s2", "any", "sc", "sec", "hand", "ssc")}
        nn = agg(lambda g, s: s == g["net"])
        rr = agg(lambda g, s: s != g["net"])
        rv = [sum(x[2][i] for x in rows) / len(rows) for i in (0, 1)]
        print(f"| {r} | {rv[0]:.1f}/{rv[1]:.1f} | " + " | ".join(f"{nn[k]:.2f}" for k in ("s1", "s2", "any", "sc", "sec", "hand", "ssc")) + " | " + " | ".join(f"{rr[k]:.2f}" for k in ("s1", "s2", "any", "sc", "sec", "hand", "ssc")) + " |")
    print()

    # --- per objective (status phases of rounds 3+)
    print("### Revealed public objectives at the status phase, rounds 3+ (share of seat-status-phases: already scored / scoreable now / open)\n")
    print("| objective | net scored before | net scoreable | rule scored before | rule scoreable | seat-phases net / rule |")
    print("|---|---|---|---|---|---|")
    d = defaultdict(lambda: defaultdict(lambda: [0, 0, 0]))
    for g in games:
        for st in g["status"]:
            r, per, _rv, rev = st
            if r < 3:
                continue
            for o in rev:
                if not o.startswith("Public("):
                    continue
                name = o[7:-1]
                for s, x in enumerate(per):
                    w = "net" if s == g["net"] else "rule"
                    if name in x[6]:
                        d[name][w][1] += 1
                    elif name in x[5]:
                        d[name][w][0] += 1
                    else:
                        d[name][w][2] += 1
    rows = []
    for name, v in d.items():
        N, R = sum(v["net"]), sum(v["rule"])
        rows.append((N + R, name, v["net"][1] / max(N, 1), v["net"][0] / max(N, 1), v["rule"][1] / max(R, 1), v["rule"][0] / max(R, 1), N, R))
    for t in sorted(rows, reverse=True):
        print(f"| {t[1]} | {t[2]:.2f} | {t[3]:.2f} | {t[4]:.2f} | {t[5]:.2f} | {t[6]} / {t[7]} |")
    print()

    # --- Imperial
    print("### Imperial strategy card per round\n")
    print("| round | games | held by net | held by rule | holder controls Mecatol | card exhausted (primary used) | Imperial point scored | Imperial extra public | Mecatol controlled by anyone | Mecatol by net |")
    print("|---|---|---|---|---|---|---|---|---|---|")
    for r in ROUNDS:
        c = defaultdict(int)
        a = 0
        for g in games:
            im = [x for x in g["imperial"] if x[0] == r]
            if not im:
                continue
            a += 1
            _, h, mec_h, ex, mec = im[0]
            if h is None:
                c["none"] += 1
            elif h == g["net"]:
                c["net"] += 1
            else:
                c["rule"] += 1
            c["mec_h"] += bool(mec_h)
            c["ex"] += bool(ex)
            c["mec"] += mec is not None
            c["mec_net"] += mec == g["net"]
            c["pt"] += sum(1 for row in g["vp_rows"] if row[0] == r and kind(row) == "imperial_pt")
            c["xpub"] += sum(1 for row in g["vp_rows"] if row[0] == r and kind(row) == "pub_imperial")
        if a:
            print(f"| {r} | {a} | {c['net']/a:.2f} | {c['rule']/a:.2f} | {c['mec_h']/a:.2f} | {c['ex']/a:.2f} | {c['pt']/a:.2f} | {c['xpub']/a:.2f} | {c['mec']/a:.2f} | {c['mec_net']/a:.2f} |")
    print()

    # --- tokens
    def seats_of(g, w):
        return [g["net"]] if w == "net" else [s for s in range(4) if s != g["net"]]

    cols = ["status", "lead_free", "lead_bought_primary", "lead_bought_secondary", "warfare", "gain_other",
            "spend_tactical", "spend_strategic", "spend_tactic_other", "fleet_net", "agenda_net"]
    tacc = {w: defaultdict(float) for w in ("net", "rule")}
    lead_windows = {w: defaultdict(int) for w in ("net", "rule")}  # bought count -> windows (per seat-round with Leadership gains)
    labels = defaultdict(int)
    for g in games:
        holder = {x[0]: {c: s for c, s in x[2]} for x in g["start"]}
        per = defaultdict(lambda: defaultdict(int))  # (round, seat) -> kind -> tokens
        for row in g["tok"]:
            r, ph, s, dt, df, ds, lab = row
            if lab == "start":
                continue
            tot = dt + df + ds
            k = None
            if ph == 2 or (ph == 1 and tot > 0 and "Turn(ActionMenu)" in lab and "Pass" in lab):
                k = "status" if tot != 0 else None
            elif ph == 3:
                k = "agenda_net"
            elif tot > 0:
                if "R52_" in lab:
                    k = "lead"
                elif "Warfare" in lab:
                    k = "warfare"
                else:
                    k = "gain_other"
                    labels[("gain", lab[:100])] += 1
            elif tot == 0:
                k = None
            else:
                if ds < 0:
                    per[(r, s)]["spend_strategic"] += ds
                if dt < 0:
                    if "Tactical(Activate" in lab or "SystemActivated" in lab:
                        per[(r, s)]["spend_tactical"] += dt
                    else:
                        per[(r, s)]["spend_tactic_other"] += dt
                        labels[("tactic_other", lab[:100])] += 1
                if df < 0:
                    per[(r, s)]["fleet_net"] += df
                for x, y in ((dt, "spend_tactical"), (df, "fleet_net"), (ds, "spend_strategic")):
                    if x > 0:
                        per[(r, s)]["gain_other"] += x
                continue
            if k:
                per[(r, s)][k] += tot
        for (r, s), d in per.items():
            if r not in ROUNDS:
                continue
            w = "net" if s == g["net"] else "rule"
            lead = d.pop("lead", 0)
            if lead:
                prim = holder.get(r, {}).get("Leadership") == s
                if prim:
                    d["lead_free"] += min(lead, 3)
                    d["lead_bought_primary"] += max(lead - 3, 0)
                    lead_windows[w][("primary", max(lead - 3, 0))] += 1
                else:
                    d["lead_bought_secondary"] += lead
                    lead_windows[w][("secondary", lead)] += 1
            for k, v in d.items():
                tacc[w][(r, k)] += v / (1 if w == "net" else 3)
    print("### Command tokens per seat per round (mean over games alive in that round; rule = per rule bot)\n")
    print("Income columns: status = status-phase gain (incl. +1 from faction effects); lead_free = Leadership primary's 3; lead_bought = tokens bought with influence (3 influence each). "
          "Spend columns: tactical = activations; strategic = strategic-pool spends (secondaries); tactic_other = tactic tokens lost elsewhere; fleet_net = fleet pool changes outside the status redistribution.\n")
    for w in ("net", "rule"):
        print(f"**{w}**\n")
        print("| round | start T/F/S | " + " | ".join(cols) + " | income total | actions (non-pass) | pass after actions | T/F/S left at pass |")
        print("|" + "---|" * (len(cols) + 6))
        for r in ROUNDS:
            a = alive[r]
            if not a:
                continue
            st = [0.0, 0.0, 0.0]
            sc = 0
            acts = 0.0
            ac = 0
            pa = [0.0] * 4
            pc = 0
            for g in games:
                seats = seats_of(g, w)
                for x in g["start"]:
                    if x[0] == r:
                        for s in seats:
                            for i in range(3):
                                st[i] += x[1][s][i]
                            sc += 1
                for x in g["acts"]:
                    if x[0] == r:
                        for s in seats:
                            acts += x[1][s]
                            ac += 1
                for x in g["pass"]:
                    if x[0] == r and x[1] in seats:
                        for i in range(4):
                            pa[i] += x[2 + i]
                        pc += 1
            sc, pc = max(sc, 1), max(pc, 1)
            inc = sum(tacc[w][(r, k)] for k in ("status", "lead_free", "lead_bought_primary", "lead_bought_secondary", "warfare", "gain_other")) / a
            print(f"| {r} | {st[0]/sc:.1f}/{st[1]/sc:.1f}/{st[2]/sc:.1f} | " + " | ".join(f"{tacc[w][(r, k)]/a:+.2f}" for k in cols)
                  + f" | {inc:.2f} | {acts/max(ac,1):.1f} | {pa[0]/pc:.1f} | {pa[1]/pc:.1f}/{pa[2]/pc:.1f}/{pa[3]/pc:.1f} |")
        print()
    print("Leadership windows (seat-rounds with a Leadership gain) by tokens bought:\n")
    for w in ("net", "rule"):
        items = sorted(lead_windows[w].items())
        print(f"- {w}: " + ", ".join(f"{side} bought {n}: {c}" for (side, n), c in items))
    print()
    print("<details><summary>other token labels (top 15)</summary>\n")
    for (k, l), c in sorted(labels.items(), key=lambda x: -x[1])[:15]:
        print(f"- {k} x{c}: `{l}`")
    print("\n</details>\n")

    # --- influence (dynamic only; the static map: docs/STUDY_MAP_ECONOMY.md)
    print("### Influence / resources per seat per round (mean)\n")
    print("start = first action-phase question (after agenda votes of the previous round); end = the last action-phase question (all passed); "
          "votes = influence owned minus ready influence at the last agenda question. Share = the seat's planet influence / all influence controlled by the 4 seats.\n")
    print("| round | seat | planets | influence owned | resources owned | ready inf at start | ready res at start | inf left ready at end of action | res left ready at end of action | inf exhausted in action | inf exhausted in agenda (votes) | inf-heavy planets | share of controlled inf | non-home inf | trade goods |")
    print("|" + "---|" * 15)
    for r in ROUNDS:
        for w in ("net", "rule"):
            v = defaultdict(float)
            c = 0
            for g in games:
                e = [x for x in g["econ"] if x[0] == r]
                if not e:
                    continue
                _, s0, sa, sg = e[0]
                tot_inf = sum(x[1] for x in s0) or 1
                for s in seats_of(g, w):
                    a0 = s0[s]
                    aa = sa[s] if sa else a0
                    c += 1
                    v["n"] += a0[0]
                    v["inf"] += a0[1]
                    v["res"] += a0[2]
                    v["r0"] += a0[3]
                    v["rr0"] += a0[4]
                    v["ra"] += aa[3]
                    v["rra"] += aa[4]
                    v["sa"] += max(a0[3] - aa[3], 0)
                    if sg:
                        v["sg"] += max(sg[s][1] - sg[s][3], 0)
                    v["heavy"] += a0[5]
                    v["share"] += a0[1] / tot_inf
                    v["nh"] += a0[6]
                    v["tg"] += a0[8]
            if c:
                f = lambda k: v[k] / c
                print(f"| {r} | {w} | {f('n'):.1f} | {f('inf'):.1f} | {f('res'):.1f} | {f('r0'):.1f} | {f('rr0'):.1f} | {f('ra'):.1f} | {f('rra'):.1f} | {f('sa'):.1f} | {f('sg'):.1f} | {f('heavy'):.1f} | {f('share'):.2f} | {f('nh'):.1f} | {f('tg'):.1f} |")
    print()


if __name__ == "__main__":
    main(sys.argv[1:])
