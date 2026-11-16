#!/usr/bin/env python3
"""Re-baseline with heuristics + leader fixes ON (bot version 9, files *-H, loop5d/; user 2026-11-15): 960 paired seeds (1,000,000.., place (i/24)%4, 3 rule bots with leadership_multi on, Support knob
on, net at 64/16 lead=product + hgate/reach by hg()) for ck9 and the best v5 net W5e (te-s3 too when asked), files loop5/b960-<name>-S.jsonl (the names loop_v5.py
reuses). 4 workers, resumable by table id, runs only while the 1-minute load is below 12. usage: rebaseline_L.py [names...]  (default ck9 w5e)"""
import json, os, subprocess, sys, time
D = "/root/deploytmp/diversity"; L = f"{D}/loop5d"; BIN = f"{D}/bin/mcts_tables"
NETS = {"ck10k22": "/root/deploytmp/tokensplit/ck10-k22.t4w", "ck10": "/root/deploytmp/reach/nets/ck10/weights.t4w", "ck10k21": "/root/deploytmp/newkinds/ck10-k21.t4w", "ck9": f"{D}/nets/ck9/weights.t4w", "w5e": "/root/deploytmp/reach/nets/reach-w5e/weights.t4w", "w5f": "/root/deploytmp/reach/nets/reach-w5f/weights.t4w", "te": "/root/deploytmp/te-redo/nets/te-s3/weights.t4w"}
def hg(net): return ",hgate=1,reach=1" if ("/reach/nets/" in net or "-k2" in net) else (",hgate=1" if "/nets/ck" in net and int(net.split("/nets/ck")[1].split("/")[0]) >= 10 else "")
os.makedirs(L, exist_ok=True)
for name in (sys.argv[1:] or ["ck9", "w5f", "ck10", "ck10k22"]):
    net = NETS[name]; res = f"{L}/b960-{name}-S.jsonl"; tb = f"{L}/b960-{name}-S.tables.jsonl"
    if os.path.exists(f"{L}/b960-{name}-S.done"): continue
    rows = []
    for i in range(960):
        p = (i // 24) % 4; seats = ["rule"] * 4; seats[p] = f"mcts:net={net},sims=64/16,m=8,gumbel=0,lead=product{hg(net)}"
        rows.append({"id": f"b960-{name}-{i}", "seed": 1000000 + i, "place": p, "seats": seats, "players": ["x"] * 4, "group": "a", "mine": [p]})
    open(tb, "w").writelines(json.dumps(r) + "\n" for r in rows)
    while True:
        while float(open("/proc/loadavg").read().split()[0]) > 12: time.sleep(120)
        p = subprocess.Popen(["nice", "-n", "10", BIN, "--tables", tb, "--out", res, "--workers", "4", "--bot-version", "9", "--no-support-trade", "--game-timeout", "1200", "--max-decisions", "15000", "--rule-leadership-multi"],
                             env=dict(os.environ, TI4_MCTS_CARD_SET="te", TI4_REACH_CACHE="1"), stderr=open(res + ".log", "a"))
        while p.poll() is None:
            time.sleep(60)
            if float(open("/proc/loadavg").read().split()[0]) > 16: p.terminate(); p.wait(60); break
        if p.returncode == 0: break
    open(f"{L}/b960-{name}-S.done", "w").write("1")
