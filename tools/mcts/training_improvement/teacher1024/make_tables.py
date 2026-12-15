#!/usr/bin/env python3
"""Stronger-teacher window (docs: training-improvement LOG 2026-12-15). Picks 10,000 games at random from the 28,788-game pool window of the scheduled warm run
warm-start-20261213-0600 (the control data), re-plays their TABLES (same four pool nets, places, factions) at sims 1024/256 (+ TI4_MAX_NODES=8192 at run time) with
fresh seeds 14,000,000+, and writes (a) gen-1024/tables.jsonl (b) control/g*/group.json groups of 20 original games (the matched control data).
usage: make_tables.py [N=10000]"""
import json, os, random, re, shutil, sys
H = "/root/deploytmp/generation-improvement/training-improvement-lead/teacher1024"
RUN = "/root/deploytmp/scheduled-training/warm-start-20261213-0600"
N = int(sys.argv[1]) if len(sys.argv) > 1 else 10000
FIRST = 14_000_000
tables = {}
for l in open("/root/deploytmp/diversity/v5d/tables.jsonl"):
    r = json.loads(l)
    tables[r["id"]] = r
games = json.load(open(f"{RUN}/games.json"))["train"]   # [seed, id, shard dir]
random.Random(20261215).shuffle(games)
os.makedirs(f"{H}/nets", exist_ok=True); os.makedirs(f"{H}/gen-1024", exist_ok=True)


def localnet(m):
    p = m.group(1); name = p.split("/")[-2]; dst = f"{H}/nets/{name}.t4w"
    if not os.path.exists(dst):
        shutil.copy(p, dst)
    return "net=" + dst


rows, ctrl = [], []
for seed, gid, shard in games:
    r = tables.get(gid)
    if r is None or len(rows) >= N:
        continue
    try:
        seats = [re.sub(r"sims=\d+/\d+", "sims=1024/256", re.sub(r"net=([^,]+)", localnet, x)) for x in r["seats"]]
    except FileNotFoundError:
        continue
    r = json.loads(json.dumps(r)); s = FIRST + len(rows)
    r["seats"] = seats; r["cells"] = [c.rsplit(":", 1)[0] + ":1024/256" for c in r["cells"]]
    r["seed"] = s; r["id"] = f"tinp-hi-{s}"; r["source"] = "training-improvement-teacher1024"; r["arm"] = "teacher1024"; r["matched_seed"] = seed
    rows.append(r); ctrl.append(shard)
open(f"{H}/gen-1024/tables.jsonl", "w").writelines(json.dumps(r) + "\n" for r in rows)
# control groups: the original games of the same rows, in the order of the rows (so the first K rows match the first K generated games)
os.makedirs(f"{H}/control", exist_ok=True)
for i in range(0, len(ctrl), 20):
    d = f"{H}/control/g{i // 20:05d}"; os.makedirs(d, exist_ok=True)
    json.dump({"sources": ctrl[i:i + 20]}, open(f"{d}/group.json", "w"))
print(len(rows), "rows;", len(ctrl) // 20, "control groups; nets", len(os.listdir(f"{H}/nets")))
