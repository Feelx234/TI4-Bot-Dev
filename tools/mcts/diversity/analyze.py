#!/usr/bin/env python3
"""Analysis of a diversity run: python3 analyze.py results.jsonl [--json OUT]
Prints: games per type/sub; explored answers by class (and how often they differed from the rule bot); tallies (Leadership tokens,
token split, production spend per window); all-net tables: win share by cell (the net-vs-net ladder); per-bot win share at tables with
rule seats / goal seats; per-faction win share."""
import json, sys, collections

def load(p):
    return [json.loads(l) for l in open(p) if l.strip()]

def main():
    rows = [r for r in load(sys.argv[1]) if not r.get("error")]
    out = {}
    n = len(rows)
    print("games", n, "unfinished", sum(1 for r in rows if not r.get("finished")))
    by = collections.Counter((r["type"], r["sub"]) for r in rows)
    for k, v in sorted(by.items()):
        print("  %-8s %-8s %5d (%4.1f %%)" % (k[0], k[1], v, 100 * v / n))
    # explored answers
    ex = collections.Counter(); diff = collections.Counter()
    for r in rows:
        for e in r.get("xp_log", []):
            k = e["kind"]
            if k in ("tally", "prod_tally"): continue
            ex[k] += 1
            if k == "lead": diff[k] += e.get("tokens") != e.get("rule")
            elif k == "prod": diff[k] += 1
            else: diff[k] += e.get("alt") != e.get("rule")
    print("explored answers (drawn / differing from the rule bot's):", {k: (ex[k], diff[k]) for k in ex})
    # tallies
    lead = collections.defaultdict(lambda: [0] * 9); split = collections.defaultdict(collections.Counter); spend = collections.defaultdict(list)
    for r in rows:
        for e in r.get("xp_log", []):
            cell = r["cells"][e["seat"]] if "seat" in e else "?"
            grp = cell.split(":")[0] if not cell.startswith("rule") else cell
            if e["kind"] == "tally":
                for i, c in enumerate(e["lead_tokens"]): lead[grp][i] += c
                for k, c in e["split"].items(): split[grp][k] += c
            elif e["kind"] == "prod_tally":
                spend[grp] += [c for rd, c in e["windows"] if c > 0]
    print("Leadership tokens bought per purchase (0..8) by seat kind:")
    for g, h in sorted(lead.items()):
        t = sum(h) or 1; print("  %-14s n=%5d mean %.2f dist %s" % (g, sum(h), sum(i * c for i, c in enumerate(h)) / t, [round(c / t, 2) for c in h]))
    print("token split (share of answers):")
    for g, c in sorted(split.items()):
        t = sum(c.values()) or 1; print("  %-14s" % g, {k[:28]: round(v / t, 2) for k, v in c.most_common(4)})
    print("production spend per window (resources): mean, sd, n")
    for g, v in sorted(spend.items()):
        m = sum(v) / len(v); sd = (sum((x - m) ** 2 for x in v) / len(v)) ** .5; print("  %-14s %.2f %.2f %d" % (g, m, sd, len(v)))
    # all-net ladder: winner cell
    lad = collections.defaultdict(lambda: [0, 0.0, 0.0])
    for r in rows:
        if r["type"] == "allnet":
            for i, c in enumerate(r["cells"]):
                if c.startswith("greedy") or c.startswith("goal") or True:
                    lad[c][0] += 1; lad[c][1] += r["z"][i]; lad[c][2] += r["vp"][i]
    print("all-net tables: cell, seats, win share, mean VP (fair share 0.25):")
    for c, (k, z, vp) in sorted(lad.items(), key=lambda kv: -kv[1][1] / kv[1][0]):
        if k >= 20: print("  %-22s %5d %5.1f %% %5.2f" % (c, k, 100 * z / k, vp / k))
    # per cell at tables with rule seats
    pc = collections.defaultdict(lambda: [0, 0.0])
    for r in rows:
        if r["type"] in ("solo", "twoplus"):
            for i, c in enumerate(r["cells"]):
                if not c.startswith("rule"):
                    pc[c][0] += 1; pc[c][1] += r["z"][i]
    print("tables with rule seats: cell, seats, win share")
    for c, (k, z) in sorted(pc.items(), key=lambda kv: -kv[1][1] / kv[1][0]):
        if k >= 20: print("  %-22s %5d %5.1f %%" % (c, k, 100 * z / k))
    fac = collections.defaultdict(lambda: [0, 0.0])
    for r in rows:
        for i, f in enumerate(r["factions"]):
            fac[f][0] += 1; fac[f][1] += r["z"][i]
    print("faction win share:", {f: round(100 * z / k, 1) for f, (k, z) in sorted(fac.items())})
main()
