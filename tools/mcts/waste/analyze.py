#!/usr/bin/env python3
"""Waste meter tables from mcts_tables --waste-trace result lines (docs/MCTS_WASTE.md).

analyze.py ROW.jsonl [BASE.jsonl]   -> markdown on stdout (BASE: paired win/VP difference on the same seeds)
"""
import json, sys, math, random
from collections import defaultdict, Counter

MOVE, PRODUCE, SHOOT, INVADE, CARD = 1, 2, 4, 8, 16


def load(path):
    out = {}
    for line in open(path):
        g = json.loads(line)
        if g.get("error") or "z" not in g:
            continue
        out[g["seed"]] = g
    return out


def kind_of(g, s):
    return "net" if s in g.get("mine", []) else "rule"


def act_label(e):
    live, why = e["live"], e["why"]
    if live == 0:
        if why == 0:
            return "no reason at all" + (" (every system dead)" if e["nl"] == 0 else " (a live system existed)")
        parts = []
        if why & PRODUCE:
            parts.append("dock, no money")
        if why & SHOOT:
            parts.append("PDS range, no enemy ship")
        if why & MOVE:
            parts.append("move?")
        return "provably dead: " + " + ".join(parts)
    parts = []
    if live & MOVE:
        parts.append("could move in")
    if live & PRODUCE:
        parts.append("could produce")
    if live & SHOOT:
        parts.append("could shoot")
    if live & INVADE:
        parts.append("units there could act")
    if live & CARD:
        parts.append("an action card it enables")
    return "live, nothing done: " + " + ".join(parts)


def main():
    games = load(sys.argv[1])
    base = load(sys.argv[2]) if len(sys.argv) > 2 else None
    n = len(games)
    seatgames = Counter()
    acts = defaultdict(lambda: Counter())
    by_round = defaultdict(lambda: Counter())
    labels = defaultdict(Counter)
    examples = {}
    folc = defaultdict(Counter)
    pric = defaultdict(Counter)
    fq = defaultdict(Counter)
    dsp = defaultdict(Counter)
    spend = defaultdict(lambda: defaultdict(float))
    rand = defaultdict(lambda: [0.0, 0, 0])  # sum of nkd/nk, decisions, chosen static dead
    menu = defaultdict(Counter)
    for seed, g in games.items():
        w = g.get("waste")
        if not w:
            continue
        for s in range(4):
            seatgames[kind_of(g, s)] += 1
        for e in w["ev"]:
            k = kind_of(g, e["s"])
            t = e["t"]
            if t == "act":
                a = acts[k]
                a["n"] += 1
                a["dead"] += e["dead"]
                a["static"] += e["live"] == 0
                a["te"] += e["te"]
                r = min(e["r"], 6)
                by_round[(k, r)]["n"] += 1
                by_round[(k, r)]["dead"] += e["dead"]
                if e["nk"] > 0:
                    rd = rand[k]
                    rd[0] += e["nkd"] / e["nk"]
                    rd[1] += 1
                    rd[2] += e["live"] == 0 and e["why"] != 0
                if e["dead"]:
                    lab = act_label(e)
                    if e["te"]:
                        lab = "Warfare(te) free action: " + lab
                    lab += " | others all passed" if e["unp"] == 0 else ""
                    labels[k][lab] += 1
                    examples.setdefault((k, lab), f"seed {seed} r{e['r']} seat {e['s']} {e['sys']} (mine {e['mine']}, enemy {e['enemy']}, live {e['nl']}/{e['no']})")
                    a["dead_alldead"] += e["nl"] == 0
                    a["dead_noothers"] += e["unp"] == 0
            elif t == "fol":
                c = folc[(k, e["card"])]
                c["n"] += 1
                c["paid"] += e["ct"]
                dead = e["yield"] <= 0
                c["dead"] += dead
                c["dead_paid"] += dead and e["ct"]
                c["sd"] += e["sd"] is not None
                if dead and e["ct"]:
                    lab = f"follow {e['card']} (token) yielded nothing" + (f" [{e['sd']}]" if e["sd"] else "")
                    if e["card"] == "Imperial":
                        lab = "follow Imperial: secret drawn and one returned at the limit (a swap, not provably dead)"
                    labels[k][lab] += 1
                    examples.setdefault((k, lab), f"seed {seed} r{e['r']} seat {e['s']}")
            elif t == "pri":
                c = pric[(k, e["card"])]
                c["n"] += 1
                c["dead"] += e["yield"] <= 0
                if e["yield"] <= 0:
                    examples.setdefault((k, "pri " + e["card"]), f"seed {seed} r{e['r']} seat {e['s']}")
            elif t == "fq":
                c = fq[(k, e["card"])]
                c["n"] += 1
                c["y"] += e["y"]
                c["sd"] += e["sd"] is not None
                c["sd_y"] += e["sd"] is not None and e["y"]
            elif t == "dspend":
                c = dsp[(k, "pri" if e["pri"] else "fol")]
                c["n"] += 1
                c["readied"] += e["readied"]
                c["spent"] += e["spent"]
                c["none_spent"] += e["spent"] == 0
                if e["spent"] == 0 and not e["pri"]:
                    lab = "follow Diplomacy: readied planets never spent this round"
                    labels[k][lab] += 1
                    examples.setdefault((k, lab), f"seed {seed} r{e['r']} seat {e['s']} readied {e['readied']}")
            elif t == "menu":
                menu[k][e["pick"]] += 1
                if e["pick"] == "tactical":
                    menu[k]["tactical_pass_ok"] += e["pass_ok"]
                    if e.get("live") is False:
                        menu[k]["tactical_no_live"] += 1
                if e.get("live") is False:
                    menu[k]["menus_no_live"] += 1
        for key, v in w["spend"].items():
            s, kind = key.split("|", 1)
            spend[kind_of(g, int(s))][kind] += sum(v)

    print(f"## {sys.argv[1].split('/')[-1]}: {n} games\n")
    # outcome
    zs = [g["z"][g["mine"][0]] for g in games.values()]
    vps = [g["vp"][g["mine"][0]] for g in games.values()]
    secs = [g.get("seconds", 0) for g in games.values()]
    m = sum(zs) / n
    print(f"net seat: win {100*m:.1f} % (+-{196*math.sqrt(m*(1-m)/n):.1f}), VP {sum(vps)/n:.2f}, {sum(secs)/n:.1f} s/game")
    if base:
        common = [s for s in games if s in base]
        dz = [games[s]["z"][games[s]["mine"][0]] - base[s]["z"][base[s]["mine"][0]] for s in common]
        dv = [games[s]["vp"][games[s]["mine"][0]] - base[s]["vp"][base[s]["mine"][0]] for s in common]
        def ms(x):
            mu = sum(x) / len(x)
            sd = math.sqrt(sum((y - mu) ** 2 for y in x) / (len(x) - 1))
            return mu, sd / math.sqrt(len(x))
        (a, ase), (b, bse) = ms(dz), ms(dv)
        # P(improve) of the mean: normal approximation of the paired difference
        pz = 0.5 * (1 + math.erf(a / ase / math.sqrt(2))) if ase > 0 else 0.5
        pv = 0.5 * (1 + math.erf(b / bse / math.sqrt(2))) if bse > 0 else 0.5
        same = sum(1 for s in common if games[s]["vp"] == base[s]["vp"] and games[s]["round"] == base[s]["round"])
        print(f"paired vs base ({len(common)}): d win {100*a:+.1f} (SE {100*ase:.1f}) P(improve) {100*pz:.0f} %; d VP {b:+.2f} (SE {bse:.2f}) P(improve) {100*pv:.0f} %; identical games {same}")
    ctr = defaultdict(float)
    for g in games.values():
        for s, c in enumerate(g.get("waste_ctr") or []):
            if s in g["mine"]:
                for kk, vv in c.items():
                    ctr[kk] += vv
    if ctr:
        print("waste counters per game (net seat): " + ", ".join(f"{k} {v/n:.1f}" for k, v in ctr.items()))
    print()
    print("| seat kind | seat-games | activations /game | dead /game | dead share | provably dead (static) /game | dead with every system dead | dead after all others passed | random-choice static-dead rate | chosen static-dead rate |")
    print("|---|---|---|---|---|---|---|---|---|---|")
    for k in ("net", "rule"):
        a, sg = acts[k], max(seatgames[k], 1)
        rd = rand[k]
        print(f"| {k} | {sg} | {a['n']/sg:.2f} | {a['dead']/sg:.3f} | {100*a['dead']/max(a['n'],1):.1f} % | {a['static']/sg:.3f} | {a['dead_alldead']/sg:.3f} | {a['dead_noothers']/sg:.3f} | {100*rd[0]/max(rd[1],1):.1f} % | {100*rd[2]/max(rd[1],1):.2f} % |")
    print("\nDead activations by round (share of activations):\n")
    print("| kind | " + " | ".join(f"r{r}" for r in range(1, 7)) + " |")
    print("|---|" + "---|" * 6)
    for k in ("net", "rule"):
        print(f"| {k} | " + " | ".join(f"{100*by_round[(k,r)]['dead']/max(by_round[(k,r)]['n'],1):.1f} % ({by_round[(k,r)]['n']})" for r in range(1, 7)) + " |")
    print("\nSecondaries (follows; dead = yielded nothing; sd = the static detector says dead):\n")
    print("| kind | card | follow questions /game | followed | static dead questions | followed when static dead | follows | token-paid | dead | dead token-paid /game |")
    print("|---|---|---|---|---|---|---|---|---|---|")
    cards = sorted({c for (_, c) in list(fq) + list(folc)})
    for k in ("net", "rule"):
        sg = max(seatgames[k], 1)
        for c in cards:
            q, f = fq[(k, c)], folc[(k, c)]
            if q["n"] == 0 and f["n"] == 0:
                continue
            print(f"| {k} | {c} | {q['n']/sg:.2f} | {100*q['y']/max(q['n'],1):.0f} % | {q['sd']} | {q['sd_y']} | {f['n']} | {f['paid']} | {f['dead']} | {f['dead_paid']/sg:.3f} |")
    print("\nPrimaries that yielded nothing:\n")
    print("| kind | card | primaries | dead |")
    print("|---|---|---|---|")
    for (k, c), v in sorted(pric.items()):
        print(f"| {k} | {c} | {v['n']} | {v['dead']} |")
    print("\nDiplomacy: readied planets spent before the end of the action phase:\n")
    print("| kind | primary/follow | uses | planets readied | spent | uses with nothing spent |")
    print("|---|---|---|---|---|---|")
    for (k, w), v in sorted(dsp.items()):
        print(f"| {k} | {w} | {v['n']} | {v['readied']} | {v['spent']} | {v['none_spent']} |")
    print("\nAction menu picks per seat-game:\n")
    for k in ("net", "rule"):
        sg = max(seatgames[k], 1)
        print(f"* {k}: " + ", ".join(f"{p} {v/sg:.2f}" for p, v in sorted(menu[k].items())))
    print("\nToken spends per seat-game by question kind (all pools):\n")
    for k in ("net", "rule"):
        sg = max(seatgames[k], 1)
        top = sorted(spend[k].items(), key=lambda x: -x[1])[:10]
        print(f"* {k}: " + ", ".join(f"{q} {v/sg:.2f}" for q, v in top))
    print("\nTop dead scenarios (count per seat-game, share of that kind's dead spends):\n")
    for k in ("net", "rule"):
        sg = max(seatgames[k], 1)
        tot = sum(labels[k].values())
        print(f"\n**{k}** ({tot/sg:.3f} dead spends per seat-game)\n")
        print("| scenario | /seat-game | share | example |")
        print("|---|---|---|---|")
        for lab, c in labels[k].most_common(15):
            print(f"| {lab} | {c/sg:.3f} | {100*c/max(tot,1):.1f} % | {examples[(k, lab)]} |")


if __name__ == "__main__":
    main()
