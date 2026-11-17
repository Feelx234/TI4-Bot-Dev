#!/usr/bin/env python3
"""Rule-bot Leadership token benches (docs/MCTS_RB_TOKENS.md): W5f 64/16 net seat (split on, the default) vs 3 rule bots v9, S2 flags,
the first 480 b960-w5f seeds/places; one rule-bot tuning arm per run (`--bot-set`, global: the rule seats, the net seat's lead=product
count and the forks' opponent model alike). Answer logs feed vp_pace (token/action/planet tables).
usage: bench.py <arm> <workers> [n]   arm: default | et10 | et14 | all | nores | min3. Output /root/deploytmp/rbtokens/<arm>.jsonl (+ .answers.jsonl)."""
import json, os, subprocess, sys
O = "/root/deploytmp/rbtokens"; BIN = "/root/deploytmp/rbtokens-target/release/mcts_tables"
NET = "/root/deploytmp/reach/nets/reach-w5f/weights.t4w"
ARMS = {
    "default": None,
    "et10": "enough_tokens=10",
    "et14": "enough_tokens=14",
    # as many as the influence pays (pools up to 16, the token supply), the Mecatol reserve kept only while it could still pay the custodians
    "all": "enough_tokens=16,lead_reserve_fix=true",
    # no Mecatol reserve at all, pools up to 16
    "nores": "enough_tokens=16,lead_mecatol_reserve=0",
    # always at least three per purchase while the influence pays (the primary's "three"), the rest as default
    "min3": "lead_min_buy=3",
}
arm, workers = sys.argv[1], sys.argv[2]
n = int(sys.argv[3]) if len(sys.argv) > 3 else 480
os.makedirs(O, exist_ok=True)
tb, res = f"{O}/{arm}.tables.jsonl", f"{O}/{arm}.jsonl"
rows = []
for i in range(n):
    p = (i // 24) % 4; seats = ["rule"] * 4; seats[p] = f"mcts:net={NET},sims=64/16,m=8,gumbel=0,lead=product,hgate=1,reach=1"
    rows.append({"id": f"b960-w5f-{i}", "seed": 1000000 + i, "place": p, "seats": seats, "players": ["x"] * 4, "group": "a", "mine": [p]})
open(tb, "w").writelines(json.dumps(r) + "\n" for r in rows)
cmd = ["nice", "-n", "10", BIN, "--tables", tb, "--out", res, "--workers", workers, "--bot-version", "9", "--no-support-trade", "--game-timeout", "1200",
       "--max-decisions", "15000", "--rule-leadership-multi", "--answer-log", f"{O}/{arm}.answers.jsonl"]
if ARMS[arm]:
    cmd += ["--bot-set", ARMS[arm]]
subprocess.run(cmd, env=dict(os.environ, TI4_MCTS_CARD_SET="te", TI4_REACH_CACHE="1"), stderr=open(res + ".log", "a"), check=True)
open(f"{O}/{arm}.done", "w").write("1")
