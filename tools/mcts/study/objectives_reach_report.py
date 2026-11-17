#!/usr/bin/env python3
"""Tables for docs/STUDY_OBJECTIVES.md from the `objectives_reach` replay lines (one JSON line per game).

usage: objectives_reach_report.py OUT1.jsonl [OUT2.jsonl ...]

Classifies every public objective a seat had revealed, not scored and NOT met at a status phase:
  a  = closable within that round with its own tokens / units / resources (from the action-phase start)
       aP = still closable at its pass (subset of a)
  b  = closable with one more round of planning (3 tiles of its units, +3 tokens; one more research / structure; etc.)
  c  = structurally out of reach for that seat in that round
and the Imperial point for every round the Imperial holder did not score it.
"""
import json
import sys
from collections import defaultdict

REQ = {
    "ExpandBorders": "6 non-home planets", "SubdueTheGalaxy": "11 non-home planets",
    "PopulateTheOuterRim": "units in 3 edge systems", "ControlTheBorderlands": "units in 5 edge systems",
    "CornerTheMarket": "4 planets of one trait", "UnifyTheColonies": "6 planets of one trait",
    "FoundResearchOutposts": "3 planets with tech specialties", "FormGalacticBrainTrust": "5 planets with tech specialties",
    "DevelopWeaponry": "2 unit upgrades", "RevolutionizeWarfare": "3 unit upgrades",
    "DiversifyResearch": "2 techs in 2 colours", "MasterTheSciences": "2 techs in 4 colours",
    "BuildDefenses": "4 structures", "ConstructMassiveCities": "7 structures",
    "ImproveInfrastructure": "structures on 3 planets outside home", "ProtectTheBorder": "structures on 5 planets outside home",
    "RaiseAFleet": "5 non-fighter ships in 1 system", "CommandAnArmada": "8 non-fighter ships in 1 system",
    "ExploreDeepSpace": "units in 3 systems without planets", "PatrolVastTerritories": "units in 5 systems without planets",
    "DiscoverLostOutposts": "2 planets with attachments", "ReclaimAncientMonuments": "3 planets with attachments",
    "MakeHistory": "units in 2 systems with legendary/Mecatol/anomaly", "BecomeALegend": "units in 4 such systems",
    "EngineerAMarvel": "flagship or war sun on the board", "AchieveSupremacy": "flagship/war sun in rival home or Mecatol",
    "IntimidateCouncil": "ships in 2 systems adjacent to Mecatol", "PushBoundaries": "more planets than 2 neighbours",
    "RuleDistantLands": "planets in/next to 2 rival homes", "ConquerTheWeak": "1 rival home planet",
    "ErectAMonument": "spend 8 resources", "FoundAGoldenAge": "spend 16 resources",
    "SwayTheCouncil": "spend 8 influence", "ManipulateGalacticLaw": "spend 16 influence",
    "NegotiateTradeRoutes": "spend 5 trade goods", "CentralizeGalacticTrade": "spend 10 trade goods",
    "LeadFromTheFront": "spend 3 command tokens", "GalvanizeThePeople": "spend 6 command tokens",
    "AmassWealth": "spend 3 inf + 3 res + 3 TG", "HoldVastReserves": "spend 6 inf + 6 res + 6 TG",
}
KIT = ["tactic", "fleet", "strat", "ready_res", "ready_inf", "own_res", "own_inf", "tg", "ships", "max_fleet", "docks", "techs", "planets"]


def cls(o):
    a = o["fixA"] is not None or o["rA"] is True
    ap = o["fixP"] is not None or o["rP"] is True
    b = o["fixB"] is not None or o["rB"] is True
    if a or ap:
        return "aP" if ap else "a"
    return "b" if b else "c"


def kind(o):
    f = o["fam"]
    if f.startswith("Cost"):
        return "keep the spend (bought objective affordable at action start)"
    if f in ("UnitUpgrades", "Colours { per_colour: 2 }"):
        return "research (Technology primary/secondary)"
    if f.startswith("Structures"):
        return "structures (Construction)"
    if f == "FleetInOneSystem":
        return "gather/build a fleet"
    if f == "CapitalShipSystems":
        return "build the flagship"
    return "activations (move/expand)"


def who(g, s):
    return "net" if s == g["net"] else "rule"


def pct(x, n):
    return f"{x / n:.2f}" if n else "-"


def main(paths):
    games = [json.loads(l) for p in paths for l in open(p) if l.strip()]
    games = [g for g in games if g.get("ok")]
    print(f"games: {len(games)}\n")

    # ---- misses by objective
    per = defaultdict(lambda: defaultdict(list))  # obj -> side -> [(cls, shortS, shortA, shortP)]
    by_round = defaultdict(lambda: defaultdict(lambda: defaultdict(int)))
    zero = defaultdict(lambda: defaultdict(lambda: defaultdict(float)))  # side -> round -> counts
    kits = defaultdict(lambda: defaultdict(list))
    stage = {}
    akinds = defaultdict(lambda: defaultdict(int))
    aobjs = defaultdict(lambda: defaultdict(int))
    acts = defaultdict(list)
    for g in games:
        for R in g["rounds"]:
            r = R["r"]
            for st in R["seats"]:
                side = who(g, st["seat"])
                objs = st["objs"]
                met_any = [o for o in objs if o["met"]]
                if st["kitA"]:
                    kits[side][r].append((st["kitA"], st["kitP"]))
                best = None
                order = {"aP": 0, "a": 1, "b": 2, "c": 3}
                for o in objs:
                    stage[o["o"]] = o["st"]
                    if o["met"]:
                        continue
                    c = cls(o)
                    sS = o["thr"] - o["hS"]
                    sA = o["thr"] - o["hA"] if o["hA"] >= 0 else None
                    sP = o["thr"] - o["hP"] if o["hP"] >= 0 else None
                    if r >= 2:
                        per[o["o"]][side].append((c, sS, sA, sP))
                    by_round[side][r][c] += 1
                    by_round[side][r]["n"] += 1
                    pts = 2 if o["st"] == 2 else 1
                    if best is None or (order[c], -pts) < (order[best[0]], -best[1]):
                        best = (c, pts)
                z = zero[side][r]
                z["phases"] += 1
                if not met_any and r >= 3:
                    ks = {kind(o) for o in objs if not o["met"] and cls(o) in ("a", "aP")}
                    for k_ in ks:
                        akinds[side][k_] += 1
                    if not ks:
                        akinds[side]["(none)"] += 1
                    for o in objs:
                        if not o["met"] and cls(o) in ("a", "aP"):
                            aobjs[side][o["o"]] += 1
                            if o["fixA"]:
                                acts[side].append(o["fixA"])
                if not met_any:
                    z["zero"] += 1
                    if best:
                        z[best[0]] += 1
                        z["vp_" + best[0]] += best[1]
                    else:
                        z["none_open"] += 1

    print("#### Unmet public objectives at the status phase, rounds 2+: share closable (a = that round from its start, aP = still at its pass, b = one more round, c = out of reach)\n")
    print("| objective | stage | requirement | side | misses | aP | a (incl. aP) | b | c | mean shortfall at status | at action start |")
    print("|---|---|---|---|---|---|---|---|---|---|---|")
    rows = sorted(per.items(), key=lambda kv: (stage.get(kv[0]) or 1, -len(kv[1]["rule"])))
    for obj, sides in rows:
        for side in ("rule", "net"):
            L = sides[side]
            n = len(L)
            if n == 0:
                continue
            cnt = defaultdict(int)
            for c, *_ in L:
                cnt[c] += 1
            sS = sum(x[1] for x in L) / n
            sA = [x[2] for x in L if x[2] is not None]
            print(f"| {obj} | {stage.get(obj)} | {REQ.get(obj, '')} | {side} | {n} | {pct(cnt['aP'], n)} | {pct(cnt['aP'] + cnt['a'], n)} | {pct(cnt['b'], n)} | {pct(cnt['c'], n)} | {sS:.2f} | {sum(sA) / len(sA) if sA else 0:.2f} |")
    print()

    print("#### Unmet objective-instances by round (share per class)\n")
    print("| round | side | unmet objective-instances per seat | aP | a (incl. aP) | b | c |")
    print("|---|---|---|---|---|---|---|")
    for r in range(1, 9):
        for side in ("rule", "net"):
            d = by_round[side][r]
            n = d["n"]
            if not n:
                continue
            ph = zero[side][r]["phases"]
            print(f"| {r} | {side} | {n / ph:.2f} | {pct(d['aP'], n)} | {pct(d['aP'] + d['a'], n)} | {pct(d['b'], n)} | {pct(d['c'], n)} |")
    print()

    print("#### Status phases with NO public objective met (the VP that is actually lost: one public per status phase), best class of that seat's open objectives\n")
    print("| round | side | seat-status phases | share with nothing met | best aP | best a (incl aP) | best b | best c | no open objective | VP/seat-round recoverable (a) | (a+b) |")
    print("|---|---|---|---|---|---|---|---|---|---|---|")
    tot = defaultdict(lambda: defaultdict(float))
    for r in range(1, 9):
        for side in ("rule", "net"):
            z = zero[side][r]
            ph = z["phases"]
            if not ph:
                continue
            nz = z["zero"]
            va = z["vp_aP"] + z["vp_a"]
            vb = va + z["vp_b"]
            if r >= 3:
                for k_, v in z.items():
                    tot[side][k_] += v
            print(f"| {r} | {side} | {int(ph)} | {pct(nz, ph)} | {pct(z['aP'], nz)} | {pct(z['aP'] + z['a'], nz)} | {pct(z['b'], nz)} | {pct(z['c'], nz)} | {pct(z['none_open'], nz)} | {va / ph:.2f} | {vb / ph:.2f} |")
    for side in ("rule", "net"):
        z = tot[side]
        ph = z["phases"]
        print(f"| 3+ | {side} | {int(ph)} | {pct(z['zero'], ph)} | {pct(z['aP'], z['zero'])} | {pct(z['aP'] + z['a'], z['zero'])} | {pct(z['b'], z['zero'])} | {pct(z['c'], z['zero'])} | {pct(z['none_open'], z['zero'])} | {(z['vp_aP'] + z['vp_a']) / ph:.2f} | {(z['vp_aP'] + z['vp_a'] + z['vp_b']) / ph:.2f} |")
    print()

    print("#### Status phases with nothing met, rounds 3+: which fix of kind (a) was available (multi-label share of those phases)\n")
    print("| fix kind | rule | net |")
    print("|---|---|---|")
    nz = {side: tot[side]["zero"] for side in ("rule", "net")}
    for k_ in sorted(set(akinds["rule"]) | set(akinds["net"]), key=lambda k: -akinds["rule"][k]):
        print(f"| {k_} | {pct(akinds['rule'][k_], nz['rule'])} | {pct(akinds['net'][k_], nz['net'])} |")
    for side in ("rule", "net"):
        a_ = acts[side]
        print(f"\n{side}: activations needed when a move fix exists: mean {sum(a_) / max(1, len(a_)):.2f} (n={len(a_)}); objectives closable (a) in those phases: " + ", ".join(f"{o} {v}" for o, v in sorted(aobjs[side].items(), key=lambda kv: -kv[1])[:10]))
    print()

    print("#### What the seat had (mean, rounds 3+): action start / pass\n")
    print("| side | " + " | ".join(KIT) + " |")
    print("|---|" + "---|" * len(KIT))
    for side in ("rule", "net"):
        A = [ka for r in kits[side] if r >= 3 for ka, _ in kits[side][r]]
        P = [kp for r in kits[side] if r >= 3 for _, kp in kits[side][r] if kp]
        cells = [f"{sum(x[i] for x in A) / len(A):.1f} / {sum(x[i] for x in P) / max(1, len(P)):.1f}" for i in range(len(KIT))]
        print(f"| {side} | " + " | ".join(cells) + " |")
    print()

    # ---- Imperial / Mecatol
    print("#### Imperial point per round\n")
    print("| round | side of holder | rounds | point scored | holder on Mecatol at action start | Mecatol held by another seat | Mecatol empty | missed: a (reachable + beats defence this round) | missed: b (<= 2 tiles) | missed: c | mean tiles to Mecatol (missed) | Mecatol controller drafted after Imperial was gone |")
    print("|---|---|---|---|---|---|---|---|---|---|---|---|")
    agg = defaultdict(lambda: defaultdict(float))
    for g in games:
        pts = {(r, s) for r, s in g["imp_points"]}
        mec = {r: c for r, c in g["mec_ctrl"]}
        for R in g["rounds"]:
            r, imp = R["r"], R["imp"]
            if not imp:
                continue
            h = imp["holder"]
            side = who(g, h)
            d = agg[(r, side)]
            d["n"] += 1
            scored = (r, h) in pts
            d["scored"] += scored
            d["on"] += imp["ctrl"] == h
            d["other"] += imp["ctrl"] is not None and imp["ctrl"] != h
            d["empty"] += imp["ctrl"] is None
            if not scored:
                a = imp["activatable"] and imp["reach_ships"] > imp["def_ships"] and imp["reach_ground"] > imp["def_ground"] and imp["tactic"] >= 1
                b = imp["dist"] is not None and imp["dist"] <= 2
                d["miss"] += 1
                d["a"] += a
                d["b"] += (not a) and b
                d["c"] += (not a) and (not b)
                if imp["dist"] is not None:
                    d["dist"] += imp["dist"]
                    d["distn"] += 1
            # pick order: the Mecatol controller at the draft (other than the holder) picked first after Imperial was taken
            ctrl = mec.get(r)
            if ctrl is not None and ctrl != h:
                order = [p[0] for p in R["picks"]]
                cards = [p[1] for p in R["picks"]]
                if "Imperial" in cards and ctrl in order:
                    d["ctrl_after"] += order.index(ctrl) > cards.index("Imperial")
                    d["ctrl_n"] += 1
    for r in range(1, 9):
        for side in ("rule", "net"):
            d = agg[(r, side)]
            n = d["n"]
            if not n:
                continue
            m = d["miss"]
            print(f"| {r} | {side} | {int(n)} | {pct(d['scored'], n)} | {pct(d['on'], n)} | {pct(d['other'], n)} | {pct(d['empty'], n)} | {pct(d['a'], m)} | {pct(d['b'], m)} | {pct(d['c'], m)} | {d['dist'] / d['distn'] if d['distn'] else 0:.1f} | {int(d['ctrl_after'])}/{int(d['ctrl_n'])} |")
    print()

    # ---- Mecatol control at the draft and changes
    print("#### Mecatol controller at the strategy phase (share of games) and changes of hand\n")
    ctrl = defaultdict(lambda: defaultdict(int))
    trans = defaultdict(int)
    for g in games:
        prev = None
        for r, c in g["mec_ctrl"]:
            k = "none" if c is None else who(g, c)
            ctrl[r][k] += 1
            ctrl[r]["n"] += 1
            if prev is not None and c != prev:
                trans[(("none" if prev is None else who(g, prev)), k)] += 1
            prev = c
    print("| round | net | rule | none |")
    print("|---|---|---|---|")
    for r in sorted(ctrl):
        n = ctrl[r]["n"]
        print(f"| {r} | {pct(ctrl[r]['net'], n)} | {pct(ctrl[r]['rule'], n)} | {pct(ctrl[r]['none'], n)} |")
    print()
    print("changes of hand between drafts: " + ", ".join(f"{a}->{b}: {v}" for (a, b), v in sorted(trans.items())))
    print()


if __name__ == "__main__":
    main(sys.argv[1:])
