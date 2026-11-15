#!/usr/bin/env python3
"""v5b generation stream (user 2026-11-15): teacher = the reach net W4b (seat spec with hgate=1,reach=1 as tools/mcts/reach/bench_net.sh), the usual table mix
(goal/greedy/rule seats, waste/wmove, exploration), fresh seeds 4,200,000+, records v5 + the answer log into /root/deploytmp/diversity/v5b/ (shards/, results.jsonl,
answers.jsonl, MANIFEST.json). Workers: 5 baseline; 9-10 while the 1-minute load is < 12 at two checks (and no train_reach.py runs); back to 5 when the reach agent
trains. A change of workers restarts the generator (resume by table id) at most every 20 minutes."""
import json, os, subprocess, sys, time
D = "/root/deploytmp/diversity"; V = f"{D}/v5b"; BIN = f"{D}/bin/mcts_tables"
load = lambda: float(open("/proc/loadavg").read().split()[0])
def training():
    out = subprocess.run(["ps", "-eo", "args"], capture_output=True, text=True).stdout
    return any("train_reach.py" in l and not l.startswith("/bin/bash") for l in out.splitlines())
def want(cur, lo):
    if training(): return 5
    if load() < 12: lo += 1
    else: lo = 0
    return (9 if lo >= 2 else cur), lo
cur, lo, last = 5, 0, 0
p = None
def start(w):
    return subprocess.Popen(["nice", "-n", "3", BIN, "--tables", f"{V}/tables.jsonl", "--out", f"{V}/results.jsonl", "--workers", str(w), "--bot-version", "7", "--no-support-trade",
                             "--record", f"{V}/shards", "--answer-log", f"{V}/answers.jsonl"], env=dict(os.environ, TI4_MCTS_CARD_SET="te", MCTS_RECORD_FEATURES="5", TI4_REACH_CACHE="1"), stderr=open(f"{V}/gen.log", "a"))
p = start(cur); last = time.time(); print(time.strftime("%H:%M"), "start", cur, flush=True)
while p.poll() is None:
    time.sleep(60)
    if training(): w = 5
    else:
        lo = lo + 1 if load() < 12 else 0
        w = 9 if lo >= 2 else cur
        if load() > 20: w = 5
    if w != cur and time.time() - last > 1200:
        p.terminate(); p.wait(60); cur = w; p = start(cur); last = time.time(); print(time.strftime("%H:%M"), "workers", cur, flush=True)
print("done")
