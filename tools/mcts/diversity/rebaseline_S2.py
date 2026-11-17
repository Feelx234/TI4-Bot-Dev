#!/usr/bin/env python3
"""Re-baseline with heuristics + leader fixes ON (bot version 9, files *-H, loop5d/; user 2026-11-15): 960 paired seeds (1,000,000.., place (i/24)%4, 3 rule bots with leadership_multi on, Support knob
on, net at 64/16 lead=product + hgate/reach by hg()) for ck9 and the best v5 net W5e (te-s3 too when asked), files loop5/b960-<name>-S2.jsonl (the names loop_v5.py
reuses). 4 workers, resumable by table id, runs only while the 1-minute load is below 12. usage: rebaseline_L.py [names...]  (default ck9 w5e)"""
import json, os, subprocess, sys, time
D = "/root/deploytmp/diversity"; L = f"{D}/loop5d"; BIN = os.environ.get("REB_BIN", f"{D}/bin-int2/mcts_tables")
RB = os.environ.get("REB_BOT_VERSION", "10")  # v10 default since 2026-11-17 (docs/MCTS_INT_V10.md): files b960-<name>-S2v10; REB_BOT_VERSION=9 + REB_BIN=.../bin/mcts_tables = the old -S2 files
TAG = "S2" if RB == "9" else f"S2v{RB}"
NETS = {"ck13": "/root/deploytmp/reach/nets/ck13/weights.t4w", "ck14": "/root/deploytmp/reach/nets/ck14/weights.t4w", "ck10k22": "/root/deploytmp/tokensplit/ck10-k22.t4w", "ck10": "/root/deploytmp/reach/nets/ck10/weights.t4w", "ck10k21": "/root/deploytmp/newkinds/ck10-k21.t4w", "ck9": f"{D}/nets/ck9/weights.t4w", "w5e": "/root/deploytmp/reach/nets/reach-w5e/weights.t4w", "w5f": "/root/deploytmp/reach/nets/reach-w5f/weights.t4w", "te": "/root/deploytmp/te-redo/nets/te-s3/weights.t4w"}
def hg(net): return ",hgate=1,reach=1" if ("/reach/nets/" in net or "-k2" in net) else (",hgate=1" if "/nets/ck" in net and int(net.split("/nets/ck")[1].split("/")[0]) >= 10 else "")
os.makedirs(L, exist_ok=True)
for name in (sys.argv[1:] or ["w5f", "ck9", "ck13"]):
    net = NETS[name]; res = f"{L}/b960-{name}-{TAG}.jsonl"; tb = f"{L}/b960-{name}-{TAG}.tables.jsonl"
    if os.path.exists(f"{L}/b960-{name}-{TAG}.done"): continue
    rows = []
    for i in range(960):
        p = (i // 24) % 4; seats = ["rule"] * 4; seats[p] = f"mcts:net={net},sims=64/16,m=8,gumbel=0,lead=product{hg(net)}"
        rows.append({"id": f"b960-{name}-{i}", "seed": 1000000 + i, "place": p, "seats": seats, "players": ["x"] * 4, "group": "a", "mine": [p]})
    open(tb, "w").writelines(json.dumps(r) + "\n" for r in rows)
    while True:
        while float(open("/proc/loadavg").read().split()[0]) > 22: time.sleep(120)
        p = subprocess.Popen(["nice", "-n", "10", BIN, "--tables", tb, "--out", res, "--workers", "4", "--bot-version", RB, "--no-support-trade", "--game-timeout", "1200", "--max-decisions", "15000", "--rule-leadership-multi"],
                             env=dict(os.environ, TI4_MCTS_CARD_SET="te", TI4_REACH_CACHE="1"), stderr=open(res + ".log", "a"))
        while p.poll() is None:
            time.sleep(60)
            if float(open("/proc/loadavg").read().split()[0]) > 26: p.terminate(); p.wait(60); break
        if p.returncode == 0: break
    open(f"{L}/b960-{name}-{TAG}.done", "w").write("1")
