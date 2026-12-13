#!/usr/bin/env python3
"""Tables for the high-search-teacher experiment: the SAME rows (nets per seat, places, seeds) for both arms; only sims differ.
Templates: the last 3000 rows of the live v5d pool tables (type allnet/netpool). Seeds 6,400,000+ (fresh: sched blocks end ~6.15M, v5d at 5.63M).
usage: make_tables.py N   (re-running with a larger N appends the new rows; existing rows are kept)"""
import json, random, shutil, os, re, sys
H = "/root/deploytmp/generation-improvement/high-search-teacher"
N = int(sys.argv[1]); FIRST = 6_400_000
rows = [json.loads(l) for l in open("/root/deploytmp/diversity/v5d/tables.jsonl").readlines()[-3000:]]
random.Random(20261210).shuffle(rows)
rows = rows[:N]


def localnet(m):
    p = m.group(1)
    name = p.split("/")[-2]
    dst = f"{H}/nets/{name}.t4w"
    if not os.path.exists(dst):
        shutil.copy(p, dst)
    return "net=" + dst


for arm, sims, d in (("hst-sims-256-64-control", "256/64", "gen-256"), ("hst-sims-1024-256-high-search", "1024/256", "gen-1024")):
    out = []
    for i, r in enumerate(rows):
        r = json.loads(json.dumps(r))
        s = FIRST + i
        r["seats"] = [re.sub(r"sims=\d+/\d+", f"sims={sims}", re.sub(r"net=([^,]+)", localnet, x)) for x in r["seats"]]
        r["cells"] = [c.rsplit(":", 1)[0] + ":" + sims for c in r["cells"]]
        r["seed"] = s; r["id"] = f"{arm}-{s}"; r["source"] = arm; r["arm"] = arm
        out.append(r)
    open(f"{H}/{d}/tables.jsonl", "w").writelines(json.dumps(r) + "\n" for r in out)
print(N, "rows; nets:", sorted(os.listdir(f"{H}/nets")))
