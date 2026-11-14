#!/usr/bin/env python3
"""Extension generation while the loop is in a checkpoint phase and its queue is finished (user: keep the box busy): the tables of gen-q5ext (seeds
4,054,000.., teacher ck6) write their results and shards into the CURRENT queue's files (gen-q5), so the loop's reshard picks the shards up for the
next checkpoint. Paused (terminated, resumable by table id) while the 1-minute load average is above 16. usage: gen_ext.py WORKERS [TABLES_DIR=gen-q5ext [OUT_QUEUE_DIR=gen-q5]]"""
import os, subprocess, sys, time
D = "/root/deploytmp/diversity"; W = sys.argv[1]
TD = sys.argv[2] if len(sys.argv) > 2 else "gen-q5ext"; OD = sys.argv[3] if len(sys.argv) > 3 else "gen-q5"
load = lambda: float(open("/proc/loadavg").read().split()[0])
while True:
    while load() > 14: time.sleep(60)
    p = subprocess.Popen(["nice", "-n", "3", f"{D}/bin/mcts_tables", "--tables", f"{D}/{TD}/tables.jsonl", "--out", f"{D}/{OD}/results.jsonl", "--workers", W,
                          "--bot-version", "7", "--no-support-trade", "--record", f"{D}/{OD}/shards"], env=dict(os.environ, TI4_MCTS_CARD_SET="te", MCTS_RECORD_FEATURES="3"), stderr=open(f"{D}/{TD}/gen.log", "a"))
    while p.poll() is None:
        time.sleep(30)
        if load() > 16: p.terminate(); p.wait(60); break
    if p.returncode == 0: print("done"); break
