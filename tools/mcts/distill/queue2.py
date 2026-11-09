#!/usr/bin/env python3
"""queue2.py QUEUE.json [WORKERS]: queue.py plus training-data recording (lane distill-1).
Rows whose spec has 256/64 or 1024/256 (or larger) record shards to /root/deploytmp/mcts-data/distill/scaling/ROW via mcts_tables --record.
Rows already complete in results/ are skipped. Writes distill/scaling/manifest.json (one entry per row)."""
import json, subprocess, sys, os, datetime
D = "/root/deploytmp/mcts-scaling"
BIN = "/root/deploytmp/distill/bin/mcts_tables"
R = "/root/deploytmp/mcts-data/distill/scaling"
NETS = {
    "mean": "/root/deploytmp/mcts-selfplay/loop3-mean/gen2/net/weights.t4w",
    "attn": "/root/deploytmp/mcts-selfplay/loop3-attn/gen2/net/weights.t4w",
    "v3": "/root/deploytmp/mcts-data/run-v3/mean/weights.t4w",
}
os.makedirs(R, exist_ok=True)
man_path = f"{R}/manifest.json"
man = json.load(open(man_path)) if os.path.exists(man_path) else {}
q = json.load(open(sys.argv[1]))
workers = sys.argv[2] if len(sys.argv) > 2 else "2"

def nlines(p):
    return sum(1 for _ in open(p)) if os.path.exists(p) else 0

for r in q:
    spec = r["spec"]
    for k, v in NETS.items():
        spec = spec.replace("net=" + k, "net=" + v)
    if "gumbel=" not in spec:
        spec += ",gumbel=0"
    row, n = r["row"], r["n"]
    first = r.get("first", 1_000_000)
    res = f"{D}/results/{row}.jsonl"
    if nlines(res) >= n:
        continue
    record = any(t in spec for t in ("sims=256/64", "sims=1024/256", "sims=4096/1024")) and not r.get("vs")
    out = open(f"{D}/tables/{row}.jsonl", "w")
    for i in range(n):
        p = (i // 24) % 4
        seats = ["rule"] * 4
        seats[p] = spec
        if r.get("vs"):
            vs = r["vs"]
            for k, v in NETS.items():
                vs = vs.replace("net=" + k, "net=" + v)
            if "gumbel=" not in vs:
                vs += ",gumbel=0"
            seats = [vs] * 4
            seats[p] = spec
            seats[(p + 2) % 4] = spec
        out.write(json.dumps({"id": f"{row}-{i}", "seed": first + i, "place": p, "seats": seats, "players": ["x"] * 4}) + "\n")
    out.close()
    cmd = [BIN, "--tables", f"{D}/tables/{row}.jsonl", "--out", res, "--workers", workers, "--bot-version", "7"]
    if record:
        before = nlines(res)
        man[row] = {"spec": spec, "net": spec.split("net=")[1].split(",")[0], "seeds": [first, first + n - 1], "n": n,
                    "table_file": f"{D}/tables/{row}.jsonl", "results": res, "shards": f"{R}/{row}", "rule_bot_version": 7,
                    "recorded_from_table_index": before,
                    "note": "tables with index < recorded_from_table_index were played before recording existed; replay them from table_file (same seed/place/seats) to add them",
                    "restarted": datetime.datetime.now().astimezone().isoformat()}
        json.dump(man, open(man_path, "w"), indent=1)
        cmd += ["--record", f"{R}/{row}"]
    subprocess.run(cmd, stderr=open(f"{D}/logs/{row}.log", "a"))
    print("done", row, "recorded" if record else "", flush=True)
