#!/usr/bin/env python3
"""Aggregate the JSON lines of `leader_usage` (docs/MCTS_LEADERS.md): faction x {agent, commander, hero}.

usage: leader_usage_report.py GAMES.jsonl
"""
import collections
import json
import statistics
import sys

SHORT = {"TheUniversitiesOfJolNar": "jolnar", "TheFederationOfSol": "sol", "TheBaronyOfLetnev": "letnev", "TheXxchaKingdom": "xxcha"}

games = [json.loads(l) for l in open(sys.argv[1]) if l.strip()]
# (faction, kind) -> stats
n = collections.Counter()
unl = collections.Counter()
unl_round = collections.defaultdict(list)
uses = collections.Counter()  # agent exhausts / hero purges, in games where unlocked
unl_games = collections.Counter()
by_decider = collections.defaultdict(collections.Counter)
d_uses = collections.Counter()
d_unl = collections.Counter()
offers = collections.defaultdict(lambda: [0, 0])  # (faction, label) -> [offers, accepted]
seat_unl = collections.defaultdict(collections.Counter)
seat_n = collections.Counter()
for g in games:
    fac = [SHORT.get(f, f) for f in g["factions"]]
    seats = g["seats"]
    first = {}
    exh = collections.Counter()
    for rnd, seat, leader, frm, to, kind in g["changes"]:
        key = (seat, kind)
        if key not in first:
            first[key] = (rnd, to, leader)
        if kind == "Agent" and frm == "Readied" and to == "Exhausted":
            exh[key] += 1
        if kind == "Hero" and to == "Purged":
            exh[key] += 1
        if kind in ("Commander", "Hero") and frm == "Locked" and to == "Unlocked":
            unl_round[(fac[seat], kind)].append(rnd)
            unl[(fac[seat], kind)] += 1
            seat_unl[(seat, kind)][fac[seat]] += 1
            d_unl[(fac[seat], kind, seats[seat] if seat < len(seats) else "?")] += 1
    for (seat, kind), (rnd, to, leader) in first.items():
        n[(fac[seat], kind)] += 1
        who = seats[seat] if seat < len(seats) else "?"
        if kind == "Agent":
            unl[(fac[seat], kind)] += 1
        by_decider[(fac[seat], kind)][who] += 1
    for (seat, kind), c in exh.items():
        uses[(fac[seat], kind)] += c
        who = seats[seat] if seat < len(seats) else "?"
        d_uses[(fac[seat], kind, who)] += c
    for key in exh:
        pass
    for rnd, seat, label, picked, nopts in g["offers"]:
        who = seats[seat] if seat < len(seats) else "?"
        lab = label.split("(")[0] if label.startswith("menu") else label
        if label.startswith("react"):
            lab = "react:" + label.split("event: ")[-1].split(",")[0]
        elif label.startswith("origin"):
            lab = label
        elif label.startswith("menu"):
            lab = "menu:" + label.split("Leader(")[-1].rstrip(")")
        accepted = not picked.startswith(("Decline", "Turn(Tactical", "Turn(Open", "Turn(Pass", "Turn(End", "Leaders(Keep"))
        if label.startswith("menu"):
            accepted = picked == label.split(":", 1)[1]
        o = offers[(fac[seat], lab, who)]
        o[0] += 1
        o[1] += accepted

print(f"games {len(games)}")
print("\nfaction kind | games unlocked/total | median unlock round | uses per game (agent exhausts, hero purges) | decider")
for (f, k) in sorted(n):
    med = statistics.median(unl_round[(f, k)]) if unl_round[(f, k)] else "-"
    tot = len(games)
    u = unl[(f, k)]
    per = uses[(f, k)] / max(1, u) if k != "Commander" else "-"
    print(f"{f:8} {k:9} | {u}/{tot} = {100*u/tot:.0f}% | {med} | {per if isinstance(per, str) else f'{per:.2f}'} | {dict(by_decider[(f, k)])}")
print("\noffers: faction, label, decider -> offers, accepted")
for (f, lab, who), (o, a) in sorted(offers.items()):
    print(f"{f:8} {lab:70} {who:5} {o:7} {a:7} {100*a/max(1,o):5.1f}%")

print("\nby seat controller: faction kind controller | seat-games | unlocked (commander/hero) | uses (agent exhausts / hero purges) per seat-game")
for (f, k), d in sorted(by_decider.items()):
    for who, c in sorted(d.items()):
        print(f"{f:8} {k:9} {who:5} | {c} | {d_unl[(f, k, who)]} | {d_uses[(f, k, who)]/max(1, c):.2f}")
