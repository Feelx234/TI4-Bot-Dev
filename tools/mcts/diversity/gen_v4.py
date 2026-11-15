#!/usr/bin/env python3
"""v4 (reach features) generation stream, user priority 2026-11-14: ONE stream, 5 workers, every game records feature version 5 = v3 + v4 + the full reach columns (MCTS_RECORD_FEATURES=5; v5 contains v4 and v3 as column prefixes, slice for views; the
teacher nets play with their own v3 encoder, only the recorded shards carry the v4 columns), hgate=1 / waste / wmove as in the tables. Family: /root/deploytmp/diversity/v5/
  tables.jsonl (queue 9's not yet finished tables, then 4,000 more with the ck9 teacher, seeds 4,110,000+), results.jsonl, shards/ (one shard dir per game).
usage: gen_v4.py [WORKERS=5]; resumable by table id; pauses above load 22 (the box is shared)."""
import json, os, subprocess, sys, time
D = "/root/deploytmp/diversity"; V = f"{D}/v5"; W = sys.argv[1] if len(sys.argv) > 1 else "5"
os.makedirs(f"{V}/shards", exist_ok=True)
if not os.path.exists(f"{V}/tables.jsonl"):
    done = set()
    for l in open(f"{D}/gen-q9/results.jsonl"):
        try: done.add(json.loads(l)["id"])
        except Exception: pass
    rows = [l for l in open(f"{D}/gen-q9/tables.jsonl") if l.strip() and json.loads(l)["id"] not in done]
    ext = f"{V}/ext.tables.jsonl"
    nets = [n for n in json.load(open(f"{D}/loop/state.json"))["nets"] if n["name"] != "te"]
    t = [{"name": n["name"], "path": n["path"], "scale": 1.0 if n["name"] == nets[-1]["name"] else 0.5} for n in nets]
    json.dump(t, open(f"{V}/teachers.json", "w"))
    env = dict(os.environ, DIV_TEACHERS=f"{V}/teachers.json", DIV_LATEST=f"{nets[-1]['name']}:{nets[-1]['path']}", DIV_WASTE="1", DIV_HGATE="1", DIV_FB="1")
    subprocess.run(["python3", "/root/TI4-Bot-Dev/.claude/worktrees/diversity-1/tools/mcts/diversity/make_tables.py", ext, "4000", "4110000", f"{D}/loop/goals.json"], env=env, check=True, stderr=open(f"{V}/plan.txt", "w"))
    open(f"{V}/tables.jsonl", "w").writelines(rows + [l for l in open(ext) if l.strip()])
load = lambda: float(open("/proc/loadavg").read().split()[0])
while True:
    while load() > 22: time.sleep(60)
    p = subprocess.Popen(["nice", "-n", "3", f"{D}/bin/mcts_tables", "--tables", f"{V}/tables.jsonl", "--out", f"{V}/results.jsonl", "--workers", W, "--bot-version", "8", "--no-support-trade",
                          "--record", f"{V}/shards"] + (["--answer-log", f"{V}/answers.jsonl"] if os.environ.get("ANSWER_LOG") == "1" else []), env=dict(os.environ, TI4_MCTS_CARD_SET="te", MCTS_RECORD_FEATURES="5"), stderr=open(f"{V}/gen.log", "a"))
    while p.poll() is None:
        time.sleep(30)
        if load() > 26: p.terminate(); p.wait(60); break
    if p.returncode == 0: print("done"); break
