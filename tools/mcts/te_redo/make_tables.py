#!/usr/bin/env python3
"""Table list of the te redo (docs/MCTS_TE_REDO.md): mixed bots and budgets over seats and seatings.

usage: make_tables.py OUT.jsonl [N] [FIRST_SEED]
A table = seed (its seed % 24 is the seating: factions to seats), the seat specs, `cell` bookkeeping.
Types (drawn by the seed): solo (one search seat of a cell + 3 rule bots v7), mixed (four seats, each a cell drawn by weight, a rule bot
is a cell too), self (four seats of one cell). Order: a seeded shuffle, so stopping at any time leaves every cell at its planned share.
"""
import json, random, sys

NETS = {
    "start": "/root/deploytmp/mcts-selfplay/loop3-mean/gen2/net/weights.t4w",
    "d1": "/root/deploytmp/mcts-data/distill/net-d1/weights.t4w",
    "gb": "/root/deploytmp/mcts-data/distill/net-gb/weights.t4w",
    "s3": "/root/deploytmp/features-v3/nets/scratch-v3/weights.t4w",
}
BUD = {"16/4": "sims=16/4", "64/16": "sims=64/16", "256/64": "sims=256/64",
       "r64/16": "sims=64/16,mode=round", "r256/64": "sims=256/64,mode=round"}
# cell -> weight (relative share of the search seats)
W = {
    ("s3", "16/4"): 4, ("s3", "64/16"): 10, ("s3", "256/64"): 12, ("s3", "r64/16"): 8, ("s3", "r256/64"): 12,
    ("gb", "16/4"): 3, ("gb", "64/16"): 8, ("gb", "256/64"): 10, ("gb", "r64/16"): 5, ("gb", "r256/64"): 8,
    ("d1", "64/16"): 3, ("d1", "256/64"): 3, ("d1", "r256/64"): 3,
    ("start", "16/4"): 2, ("start", "64/16"): 2, ("start", "256/64"): 2, ("start", "r256/64"): 1,
}
RULE_SHARE = 0.04  # share of the tables that are four rule bots

def spec(cell, k):
    net, b = cell
    return f"mcts:net={NETS[net]},{BUD[b]},m=8,gumbel=1,full=0.25"

def main():
    out = sys.argv[1]
    n = int(sys.argv[2]) if len(sys.argv) > 2 else 14000
    first = int(sys.argv[3]) if len(sys.argv) > 3 else 2000000
    cells = list(W)
    ws = [W[c] for c in cells]
    rows = []
    for i in range(n):
        seed = first + i
        r = random.Random(seed * 7919 + 13)
        u = r.random()
        if u < RULE_SHARE:
            seats, cs, typ = ["rule"] * 4, ["rule"] * 4, "rule"
        else:
            t = r.random()
            if t < 0.5:
                c = r.choices(cells, ws)[0]
                p = r.randrange(4)
                seats = ["rule"] * 4
                seats[p] = spec(c, 0)
                cs = ["rule"] * 4
                cs[p] = "%s:%s" % c
                typ = "solo"
            elif t < 0.85:
                chosen = r.choices(cells + ["rule"], ws + [sum(ws) * 0.15], k=4)
                seats = ["rule" if c == "rule" else spec(c, 0) for c in chosen]
                cs = ["rule" if c == "rule" else "%s:%s" % c for c in chosen]
                typ = "mixed"
            else:
                c = r.choices(cells, ws)[0]
                seats = [spec(c, 0)] * 4
                cs = ["%s:%s" % c] * 4
                typ = "self"
        rows.append({"id": f"te-{seed}", "seed": seed, "place": 0, "seats": seats, "players": ["x"] * 4, "type": typ, "cells": cs})
    random.Random(1).shuffle(rows)
    with open(out, "w") as f:
        for row in rows:
            f.write(json.dumps(row) + "\n")

main()
