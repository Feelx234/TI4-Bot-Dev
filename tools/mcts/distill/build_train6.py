#!/usr/bin/env python3
"""build_train6.py: the stage-6 snapshot. train6/: every gen-a shard that was not held in stage 2 (the 5 held ones stay held) and every scaling shard
(one shard per game), the strong teachers weighted by repeating their symlinks (256/64 rows x1, 1024/256 x2, 4096/1024 x4; gen-a x1).
held6/: the stage-2 held shards plus every 20th shard (19th, 39th, ...) of each scaling row with at least 20 shards. Writes s6-data.json with the games and records
of every row, in the data and held, and the weights."""
import glob, json, os, sys
sys.path.insert(0, "/root/TI4-Bot-Dev/.claude/worktrees/agent-ab0adf5d94e573057/tools/mcts")
from ti4mcts.data import Shard

R = "/root/deploytmp/mcts-data/distill"
T, H = f"{R}/train6", f"{R}/held6"
for d in (T, H):
    os.makedirs(d, exist_ok=True)
    for f in glob.glob(d + "/*"):
        os.unlink(f)
man = json.load(open(f"{R}/scaling/manifest.json"))


def weight(spec):
    if "sims=4096/" in spec:
        return 4
    if "sims=1024/" in spec:
        return 2
    return 1


def n_records(p):
    try:
        return len(Shard(p))
    except Exception:
        return 0


old_held = {os.path.realpath(p) for p in glob.glob(f"{R}/held/*")}
rows = {}
for p in sorted(glob.glob(f"{R}/gen-a/s*")):
    if not os.path.isdir(p):
        continue
    held = os.path.realpath(p) in old_held
    rows.setdefault("gen-a", {"weight": 1, "games": 0, "records": 0, "held_games": 0, "held_records": 0, "teacher_net": "start net"})
    r = rows["gen-a"]
    n = n_records(p)
    games = 20  # shards of 20 games (the last ones fewer; counted from the manifest below)
    if held:
        os.symlink(p, f"{H}/gen-a__{os.path.basename(p)}")
        r["held_records"] += n
        r["held_games"] += 0
    else:
        os.symlink(p, f"{T}/gen-a__{os.path.basename(p)}")
        r["records"] += n
for row, m in sorted(man.items()):
    shards = sorted(p for p in glob.glob(f"{R}/scaling/{row}/s*") if os.path.isdir(p))
    if not shards:
        continue
    w = weight(m["spec"])
    r = rows[row] = {"weight": w, "spec": m["spec"], "teacher_net": m["net"], "games": 0, "records": 0, "held_games": 0, "held_records": 0, "table_n": m["n"]}
    for i, p in enumerate(shards):
        held = len(shards) >= 20 and i % 20 == 19
        n = n_records(p)
        if held:
            os.symlink(p, f"{H}/{row}__{os.path.basename(p)}")
            r["held_games"] += 1
            r["held_records"] += n
        else:
            for k in range(w):
                os.symlink(p, f"{T}/{row}__{os.path.basename(p)}" + (f"__x{k}" if k else ""))
            r["games"] += 1
            r["records"] += n
gm = json.load(open(f"{R}/gen-a/summary.json"))
rows["gen-a"]["games_total"] = gm["games"]
rows["gen-a"]["note"] = "shards of 20 games; the games counted are 3000 in total, 5 shards (about 100 games) held"
for k, r in rows.items():
    r["records_weighted"] = r["records"] * r["weight"]
json.dump(rows, open("/root/deploytmp/distill/s6-data.json", "w"), indent=1)
print(json.dumps({k: {x: v for x, v in r.items() if x in ("weight", "games", "records", "held_games", "held_records")} for k, r in rows.items()}))
print("train6 links", len(os.listdir(T)), "held6 links", len(os.listdir(H)))
