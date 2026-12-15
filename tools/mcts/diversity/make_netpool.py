#!/usr/bin/env python3
"""Four-net tables (docs/MCTS_GENERATOR_NETPOOL.md): every table is one 4-seat game where ALL FOUR seats are searching nets drawn independently,
WITH replacement (the same net may sit twice), from a pool; no rule, greedy, goal or turn-horizon seats, no alt-share. All four seats are recorded.

usage: make_netpool.py OUT.jsonl N FIRST_SEED|--after TABLES.jsonl [--manifest /root/deploytmp/diversity/nets/netpool.json] [--id-prefix dvn] [--uniform] [--est 40]

* Pool: the SLOTS of the manifest (netpool_manifest.py): one slot per (net, group) membership, drawn uniformly, so a net that is in two groups
  (e.g. a latest warm start that is also a top net) is drawn twice as often.
* Seat recipe = the live W5f seat of the v5d u256 stream (make_v5e.py): `sims=256/64,m=8,gumbel=1,full=0.25,lead=product,waste=both,wpen=0.02,wmove=1,hgate=1,reach=1`
  and, as in the recipe, the adaptive schedule on EVEN seeds (`kb=menu+activate+jolnar_hero@256/64,kb=<11 minor kinds>@16/4`: the minor kinds search at 16/4);
  odd seeds plain 256/64. --uniform: every kind at 256/64 on every seed (no kb). All pool nets use the W5f reach layout, so hgate=1,reach=1.
* New tables add `qnorm=floor0.1` to the seat recipe (--no-qnorm: the old key).
* The draw of table SEED depends only on (SEED, manifest slots), not on N or FIRST_SEED. Faction/seat assignment is the game's (by seed), as in the other tables
  (place 0, all seats iid from the same pool: no seat/net correlation).
* Row fields: the usual table fields (xp tally, cells `<net>:256/64`, hgate/waste per seat, recorded [true x4], th_seat null, ...) plus source=`netpool-4net`,
  type=allnet, sub=netpool, types (net name per place), netpool_groups (group list per place)."""
import argparse, collections, json, os, random
ap = argparse.ArgumentParser()
ap.add_argument("out"); ap.add_argument("n", type=int); ap.add_argument("first", type=int, nargs="?", default=None)
ap.add_argument("--after", help="TABLES.jsonl: FIRST_SEED = its highest seed + 1 (continue an existing table file; refills in batches)")
ap.add_argument("--manifest", default="/root/deploytmp/diversity/nets/netpool.json")
ap.add_argument("--id-prefix", default="dvn"); ap.add_argument("--uniform", action="store_true")
ap.add_argument("--no-qnorm", action="store_true", help="the old seat key without qnorm=floor0.1 (tables before 2026-12 are keyed so; default: new tables carry it)")
ap.add_argument("--est", type=float, default=40.0, help="estimated worker-seconds per table (queue-time estimates only)")
a = ap.parse_args()
if a.after: a.first = max(json.loads(l)["seed"] for l in open(a.after)) + 1
assert a.first is not None, "FIRST_SEED or --after"
man = json.load(open(a.manifest)); nets = man["nets"]
for n, e in nets.items(): assert os.path.exists(e["path"]), (n, e["path"])
slots = [n for n, e in nets.items() for _ in e["groups"]]
assert slots, "empty pool"
MINOR = "secondary+score+imperial+peace+agent_planet+agent_infantry+research+construct+target+window+legendary_use"
KB = f",kb=menu+activate+jolnar_hero@256/64,kb={MINOR}@16/4"
BASE = "sims=256/64,m=8,gumbel=1,full=0.25,lead=product,waste=both,wpen=0.02,wmove=1,hgate=1,reach=1"
# Completed-Q rescale floor 0.1 (bench: 52.5% +-2.2 over 1,920 fresh games at 0.98x cost): part of the seat key of NEW tables; recorded data format unchanged.
if not a.no_qnorm: BASE += ",qnorm=floor0.1"
rows = []
for seed in range(a.first, a.first + a.n):
    rng = random.Random(seed * 1000003 + 17)
    pick = [rng.choice(slots) for _ in range(4)]
    adaptive = seed % 2 == 0 and not a.uniform
    rows.append({"id": f"{a.id_prefix}-{seed}", "seed": seed, "place": 0,
                 "seats": [f"mcts:net={nets[p]['path']},{BASE}" + (KB if adaptive else "") for p in pick], "players": ["x"] * 4,
                 "xp": [{"tally": True}] * 4, "type": "allnet", "sub": "netpool", "cells": [f"{p}:256/64" for p in pick], "xprof": ["off"] * 4,
                 "est": a.est, "waste": [True] * 4, "hgate": [True] * 4, "teacher": "netpool", "layout": "k22", "sched": "adaptive" if adaptive else "base",
                 "budget": "u256", "net_tag": "netpool", "alt_seats": 0, "th_seat": None, "th_record": False, "th_recorded": False, "recorded": [True] * 4,
                 "warm_mode": None, "warm_seats": [], "warm_nets": [], "source": "netpool-4net", "types": pick,
                 "netpool_groups": [nets[p]["groups"] for p in pick]})
open(a.out, "w").writelines(json.dumps(t) + "\n" for t in rows)
c = collections.Counter(p for t in rows for p in t["types"])
import sys
print(f"{len(rows)} tables, seeds {a.first}..{a.first + a.n - 1}, slots {len(slots)} ({len(nets)} nets), adaptive {sum(t['sched'] == 'adaptive' for t in rows)}", file=sys.stderr)
for n, k in c.most_common(): print(f"  {n:28s} {k:6d} seats ({100 * k / (4 * len(rows)):.1f} %, expected {100 * sum(s == n for s in slots) / len(slots):.1f} %)", file=sys.stderr)
