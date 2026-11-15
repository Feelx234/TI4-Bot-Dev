#!/usr/bin/env python3
"""Table list of the diversity lane (docs/MCTS_DIVERSITY.md).

usage: make_tables.py OUT.jsonl [N] [FIRST_SEED]     (also prints the planned shares and the cost model)
A table line = seed, seats (specs), "xp" (per-seat exploration profile + rule knob variants), bookkeeping (type, cells, xprof).
Types (drawn by the seed, stable order = seeded shuffle, so any stop leaves every cell at its planned share):
  allnet  (35 %): no rule-bot seat: self (same cell x4), nets (4 cells), greedy (1-2 greedy bots + nets)
  twoplus (30 %): 1 or 2 rule seats, the others search / greedy cells
  solo    (28 %): 3 rule seats (variants) + one search or greedy cell
  rule    ( 7 %): four rule-bot seats (variants)
"""
import json, random, sys

NET = {
    "start": "/root/deploytmp/mcts-selfplay/loop3-mean/gen2/net/weights.t4w",
    "d1": "/root/deploytmp/mcts-data/distill/net-d1/weights.t4w",
    "gb": "/root/deploytmp/mcts-data/distill/net-gb/weights.t4w",
    "s3": "/root/deploytmp/features-v3/nets/scratch-v3/weights.t4w",
    "te": "/root/deploytmp/te-redo/nets/te-s3/weights.t4w",
}
G1 = "/root/deploytmp/greedy1/nets/g1/weights.t4w"
G1TE = "/root/deploytmp/greedy1/nets/g1te/weights.t4w"
BUD = {"16/4": "sims=16/4", "64/16": "sims=64/16", "256/64": "sims=256/64", "r64/16": "sims=64/16,mode=round", "r256/64": "sims=256/64,mode=round"}
COST = {"16/4": 1.5, "64/16": 5.4, "256/64": 21.0, "r64/16": 6.0, "r256/64": 21.0, "g1ply": 0.8, "hyb": 6.5, "s2": 5.5, "rule": 0.0}  # worker-seconds per search seat (te redo solo rows)
BASE = 1.3

import os
WASTE = {"on": os.environ.get("DIV_WASTE") == "1"}  # core-mcts-waste-1 (`waste=both,wpen=0.02`): the NET seats of plain cells only (not rule, greedy, goal seats)

# Time-head fallback (core-mcts-solo-1, user 2026-11-14): only on 256/64 seats (negative at 64/16), only for nets that have time heads (ck7 -> RV7 = ck7 policy+value
# plus any-leaf heads); about 25 % of those seats, from queue 8 on (seeds >= 4,080,000) or DIV_FB=1. For later teachers (ck8+) the heads must be retrained
# (tools/mcts/solo/retrain_time_heads.sh CKPT OUT, ~90 min at 3 threads) and listed here.
NETHEADS = {"ck7": "/root/deploytmp/solo/tt/RV7/weights.t4w"}
try:  # heads of later checkpoints, registered by heads_watch.py when their report.json exists
    NETHEADS.update(json.load(open("/root/deploytmp/diversity/loop/heads.json")))
except Exception:
    pass
FB = {"on": os.environ.get("DIV_FB") == "1", "share": 0.25}

HG = {"on": False}  # home gate (core-mcts-homegate-1): `hgate=1` on every plain net seat and the net inner of goal seats from queue 9 (seeds >= 4,090,000)

def fb_spec(net):
    w = (",waste=both,wpen=0.02,wmove=1" if WASTE["on"] else "") + (",hgate=1" if HG["on"] else "")
    return f"mcts:net={NETHEADS[net]},sims=256/64,m=8,gumbel=1,full=0.25,lead=product,time=neg,tw=0.0,fb=10,fbz=1.0{w}"

def net_spec(net, b):
    w = ",waste=both,wpen=0.02,wmove=1" if WASTE["on"] else ""
    w += ",hgate=1" if HG["on"] else ""
    w += ",reach=1" if ("/reach/nets/" in NET[net] or "-k21" in NET[net]) else ""  # a reach net (v4/v5 header): the seat spec of tools/mcts/reach/bench_net.sh (v5 is the default data and net)
    return f"mcts:net={NET[net]},{BUD[b]},m=8,gumbel=1,full=0.25,lead=product{w}"

GREEDY = {
    "g1ply": f"mcts:greedy={G1},from=3,early=rule,crit=max,lead=product",
    "hyb": f"mcts:net={NET['te']},greedy={G1TE},leaf=greedy,early=search,sims=64/16,m=8,gumbel=0,from=3,crit=max,winw=0.75,lead=product",
    "s2": f"mcts:net={NET['s3']},greedy={G1},leaf=greedy,early=search,sims=64/16,m=8,gumbel=0,from=3,crit=max,lead=product",
}
# search cells for solo / twoplus tables (net, budget) -> weight
W_SOLO = {("te", "64/16"): 10, ("te", "256/64"): 12, ("te", "r256/64"): 8, ("te", "16/4"): 3,
          ("s3", "64/16"): 8, ("s3", "256/64"): 8, ("s3", "r64/16"): 4, ("s3", "16/4"): 3,
          ("gb", "64/16"): 6, ("gb", "256/64"): 5, ("gb", "16/4"): 3,
          ("d1", "64/16"): 3, ("d1", "256/64"): 2, ("start", "64/16"): 2, ("start", "16/4"): 2}
# cheap-budget cells for the multi-search tables
W_MULTI = {("te", "16/4"): 4, ("te", "64/16"): 12, ("te", "256/64"): 9, ("s3", "16/4"): 3, ("s3", "64/16"): 8, ("s3", "256/64"): 6, ("s3", "r64/16"): 3, ("s3", "r256/64"): 2,
           ("gb", "16/4"): 2, ("gb", "64/16"): 6, ("gb", "256/64"): 3, ("d1", "64/16"): 3, ("d1", "256/64"): 2, ("start", "16/4"): 1, ("start", "64/16"): 2}
# a greedy bot is one of these seats in a share of the seats of the greedy and the mixed tables
import os
if os.environ.get("DIV_TEACHERS"):  # [{"name","path","scale"}]: retrained nets as teachers (latest scale 1, older checkpoints 0.5)
    for t in json.load(open(os.environ["DIV_TEACHERS"])):
        NET[t["name"]] = t["path"]
        for b, w in (("16/4", 3), ("64/16", 12), ("256/64", 8)):
            W_SOLO[(t["name"], b)] = w * t["scale"]
            W_MULTI[(t["name"], b)] = w * t["scale"]
# The LATEST checkpoint net (state.json nets[-1], read at table generation) is the default teacher of the generation seats (user 2026-11-13: ck4, then
# ck5: "the diversity heads should use ck5"): the former te-s3 cells are cells of that net at their old weights, te-s3 stays at a quarter of its old weight,
# the earlier checkpoint nets stay minor cells (teacher scale 0.5 from the loop), the hybrid greedy seat uses it as its net, the net INNER of goal seats
# draws from the same cells. Logged in loop/teacher.json by the loop's operator (queue N -> teacher).
def _latest():
    if os.environ.get("DIV_LATEST"):  # "name:path" override (extension tables with a newer net than the loop's state)
        n, pth = os.environ["DIV_LATEST"].split(":", 1); return n, pth
    try:
        st = json.load(open("/root/deploytmp/diversity/loop/state.json"))
        n = [x for x in st["nets"] if x["name"] != "te"][-1]
        return n["name"], n["path"]
    except Exception:
        return "ck4", "/root/deploytmp/diversity/nets/ck4/weights.t4w"
LATEST, LATEST_PATH = _latest()
NET[LATEST] = LATEST_PATH
for _b, _w in (("16/4", 3), ("64/16", 12), ("256/64", 8)):
    for _d in (W_SOLO, W_MULTI):
        if ("te", _b) in _d:
            _d[(LATEST, _b)] = _w
            _d[("te", _b)] = _d[("te", _b)] * 0.25
if ("te", "r256/64") in W_SOLO:
    W_SOLO[(LATEST, "r256/64")] = W_SOLO.pop(("te", "r256/64"))
# a greedy hybrid seat keeps a 13-kind net: with a 21-kind (k21) net it hung inside a decision (v5c, 2026-11-15); k21 latest -> the v5 reach net W5f
GREEDY["hyb"] = GREEDY["hyb"].replace(NET["te"], "/root/deploytmp/reach/nets/reach-w5f/weights.t4w" if "-k21" in LATEST_PATH else LATEST_PATH)
W_GREEDY = {"g1ply": 4, "hyb": 4, "s2": 3}
LM = "leadership_multi=true"
VARIANTS = {  # rule-bot variants (v7 + no_support_trade is the base; user 2026-11-12: leadership_multi is the DEFAULT, off in about 22 % of the rule seats)
    "off": (22, "leadership_multi=false"),
    "lm": (30, LM),
    "prod": (12, LM + ",prod_ground_cap=2,prod_slot_fill=true"),
    "tgpay": (8, LM + ",prod_tg_pay=true,prod_tg_round=2"),
    "dock": (8, LM + ",prod_dock_activation=true"),
    "bold": (8, LM + ",win_margin=0.2,retreat_margin=-1.0"),
    "careful": (6, LM + ",win_margin=1.0,retreat_margin=-0.2"),
    "tokens": (6, LM + ",fleet_tokens_wanted=5,enough_tokens=5"),
}
# Goal-bot seats (agents A and D: `goal=<head>,gp=..` seat keys): GOALS is read from a JSON file given as 4th argument (a list of
# {"name","spec","cost","weight"}; spec must carry lead=product), empty until the heads land. A goal seat replaces a search/greedy seat
# in `goal_share` of the non-rule seats.
GOALS = []
PROFILES = {  # exploration rates per class
    "off": None,
    "light": {"prod": 0.10, "lead": 0.15, "split": 0.10, "pay": 0.05, "retreat": 0.05, "vote": 0.10},
    "med": {"prod": 0.25, "lead": 0.35, "split": 0.25, "pay": 0.10, "retreat": 0.10, "vote": 0.25},
    "heavy": {"prod": 0.50, "lead": 0.60, "split": 0.50, "pay": 0.20, "retreat": 0.20, "vote": 0.50},
}
W_PROF = {"off": 40, "light": 30, "med": 20, "heavy": 10}
GOAL_SHARE = 0.25  # share of the non-rule seats that play a goal head (when GOALS is given)
TYPES = {"allnet": 35, "twoplus": 30, "solo": 28, "rule": 7}

def pick(r, d):
    ks = list(d)
    return r.choices(ks, [d[k] if not isinstance(d[k], tuple) else d[k][0] for k in ks])[0]

def seat(r, kind):
    """kind: 'rule' | 'net' (W_SOLO) | 'multi' (W_MULTI) | 'greedy' -> (spec, cell, cost, knobs)"""
    if kind == "rule":
        v = pick(r, VARIANTS)
        return "rule", "rule:" + v, 0.0, VARIANTS[v][1]
    if kind == "greedy":
        g = pick(r, W_GREEDY)
        return GREEDY[g], "greedy:" + g, COST[g], ""
    if kind == "goal":
        # goal(HEAD,gp=..,gfrom=2|3,guntil=5|6|7,ghand=8):INNER (agent A's grammar); INNER = rule | mcts:... (net or greedy base) | another goal(...)
        # GOALS entries: {"name": head, "gp": 0.5, "weight": w, "cost": extra worker-s}. Base: rule 25 %, cheap net 50 %, greedy 15 %, net 10 %; stacked in 8 %.
        def wrapper(g, on_rule=False):
            gf, gu = r.choice([2, 3]), r.choice([5, 6, 7])
            gp = g.get("gp_rule", 1.0) if on_rule else g.get("gp", 0.5)
            return f"goal({g['name']},gp={gp},gfrom={gf},guntil={gu},ghand=8{g.get('extra', '')})", "%s:gfrom%d:guntil%d" % (g["name"], gf, gu)
        g = r.choices(GOALS, [x["weight"] for x in GOALS])[0]
        u = r.random()
        waste_was, WASTE["on"] = WASTE["on"], False  # goal seats stay unchanged
        gk = ""
        if u < 0.25: base, bcell, bcost, gk = "rule", "rule", 0.0, "leadership_multi=true"
        elif u < 0.75:
            WASTE["on"] = waste_was and r.random() < 0.30  # 30 % of the goal seats over a net play the waste flag in the inner net spec
            base, bcell, bcost, _ = seat(r, "multi")
            WASTE["on"] = False
        elif u < 0.90: base, bcell, bcost, _ = seat(r, "greedy")
        else:
            WASTE["on"] = waste_was and r.random() < 0.30
            base, bcell, bcost, _ = seat(r, "net")
            WASTE["on"] = False
        WASTE["on"] = waste_was
        w1, c1 = wrapper(g, base == "rule")
        spec, cell = f"{w1}:{base}", c1
        if r.random() < 0.08 and len(GOALS) > 1:
            g2 = r.choice([x for x in GOALS if x is not g]); w2, c2 = wrapper(g2)
            spec, cell = f"{w2}:{spec}", c2 + "+" + c1
        return spec, "goal:%s:base=%s" % (cell, bcell), g["cost"] + bcost, gk
    cell = pick(r, W_SOLO if kind == "net" else W_MULTI)
    if FB["on"] and cell[1] == "256/64" and cell[0] in NETHEADS and r.random() < FB["share"]:
        return fb_spec(cell[0]), "%s:%s:fb" % cell, COST[cell[1]], ""
    return net_spec(*cell), "%s:%s" % cell, COST[cell[1]], ""

def build(seed):
    r = random.Random(seed * 7919 + 13)
    typ = pick(r, TYPES)
    seats, cells, costs, knobs = [], [], [], []
    def add(kind):
        if GOALS and kind != "rule" and r.random() < GOAL_SHARE:
            kind = "goal"
        s, c, k, kn = seat(r, kind)
        seats.append(s); cells.append(c); costs.append(k); knobs.append(kn)
    sub = ""
    if typ == "allnet":
        u = r.random()
        if u < 0.25:  # self: one cell four times (the ladder against itself; budgets differ across tables)
            sub = "self"
            s, c, k, kn = seat(r, "multi")
            seats, cells, costs, knobs = [s] * 4, [c] * 4, [k] * 4, [""] * 4
        elif u < 0.70:
            sub = "nets"
            for _ in range(4): add("multi")
        else:
            sub = "greedy"
            ng = r.choice([1, 1, 2])
            kinds = ["greedy"] * ng + ["multi"] * (4 - ng)
            r.shuffle(kinds)
            for k in kinds: add(k)
    elif typ == "twoplus":
        nr = r.choice([1, 2])
        sub = f"{nr}rule"
        kinds = ["rule"] * nr + [r.choice(["multi", "multi", "multi", "greedy"]) for _ in range(4 - nr)]
        r.shuffle(kinds)
        for k in kinds: add(k)
    elif typ == "solo":
        kinds = ["rule"] * 3 + [r.choice(["net"] * 7 + ["greedy"])]
        r.shuffle(kinds)
        for k in kinds: add(k)
    else:
        for _ in range(4): add("rule")
    xp, prof = [], []
    for i in range(4):
        p = pick(r, W_PROF)
        prof.append(p)
        x = dict(PROFILES[p]) if PROFILES[p] else {}
        x["tally"] = True  # per-game tally of the seat's answers (Leadership tokens, token split, production spend) in the result line
        if knobs[i]:
            x["knobs"] = knobs[i]
        xp.append(x or None)
    cost = BASE + sum(costs)
    return {"id": f"dv-{seed}", "seed": seed, "place": 0, "seats": seats, "players": ["x"] * 4, "xp": xp, "type": typ, "sub": sub,
            "cells": cells, "xprof": prof, "est": round(cost, 1), "waste": [("waste=both" in x) for x in seats], "hgate": [("hgate=1" in x) for x in seats]}

def main():
    out = sys.argv[1]
    n = int(sys.argv[2]) if len(sys.argv) > 2 else 4000
    first = int(sys.argv[3]) if len(sys.argv) > 3 else 4000000
    if len(sys.argv) > 4:
        GOALS.extend(json.load(open(sys.argv[4])))
    if first >= 4080000 or os.environ.get("DIV_FB") == "1":  # queue 8 on: the fallback on ck7's 256/64 seats; ck7 keeps full weight there so the fallback seats exist
        FB["on"] = True
        for _d in (W_SOLO, W_MULTI):
            if ("ck7", "256/64") in _d: _d[("ck7", "256/64")] = 8
    if FB["on"] and LATEST not in NETHEADS:  # the latest teacher has no heads yet: no fallback seats for it in this queue; noted
        try:
            fp = "/root/deploytmp/diversity/loop/fallback.json"; fj = json.load(open(fp)); fj.setdefault("queues_without_heads_for_latest", []).append({"first_seed": first, "latest": LATEST}); json.dump(fj, open(fp, "w"), indent=1)
        except Exception:
            pass
    if first >= 4090000 or os.environ.get("DIV_HGATE") == "1":
        HG["on"] = True
    if first >= 4050000:  # queue 5 onward (seeds 4,000,000 + 10,000 q): the net seats play with the waste flag
        WASTE["on"] = True
    rows = [build(first + i) for i in range(n)]
    random.Random(1).shuffle(rows)
    with open(out, "w") as f:
        for row in rows:
            f.write(json.dumps(row) + "\n")
    import collections
    by = collections.defaultdict(lambda: [0, 0.0])
    for row in rows:
        k = (row["type"], row["sub"]); by[k][0] += 1; by[k][1] += row["est"]
    tot = sum(v[1] for v in by.values())
    for k, v in sorted(by.items()):
        print("%-8s %-8s games %5d (%4.1f %%)  est worker-s %8.0f (%4.1f %%)  mean %5.1f" % (k[0], k[1], v[0], 100 * v[0] / n, v[1], 100 * v[1] / tot, v[1] / v[0]), file=sys.stderr)
    print("total est worker-s %.0f, mean %.1f per game" % (tot, tot / n), file=sys.stderr)

main()
