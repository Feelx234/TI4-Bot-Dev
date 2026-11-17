#!/usr/bin/env python3
"""Rule-bot v10 item benches (docs/MCTS_RB_V10.md): W5f 64/16 net seat (lead=product, own_split ON = the default) vs 3 rule bots, S2 flags
(te cards, --no-support-trade --rule-leadership-multi), the b960-w5f seeds/places (1,000,000 + i, place (i // 24) % 4). One arm per run:
the reference is bot version 9; an item arm is version 9 plus that item's knobs (`--bot-set`, global like a shipped v10: the rule seats,
the net seat's delegated answers and the forks' opponent model); `v10` is `--bot-version 10`.
usage: bench.py <arm> <workers> [n] [first]   arm: ref | i1 | i2 | i3 | i4 | i34 | i5 | v10
Output /root/deploytmp/rbv10/<arm>-<n>.jsonl (+ .answers.jsonl for the vp_pace replays)."""
import json, os, subprocess, sys

O = "/root/deploytmp/rbv10"
BIN = os.environ.get("RBV10_BIN", f"{O}/bin/mcts_tables")
NET = "/root/deploytmp/reach/nets/reach-w5f/weights.t4w"
ITEMS = {
    1: "close_first=true",
    2: "reserve_round=true,lead_reserve_fix=true",
    3: "mecatol_imperial_priority=true,imperial_ready_bonus=6,imperial_yield=true,mecatol_retake=true",
    4: "mecatol_guard=true,mecatol_camp=true",
    5: "marvel_flagship=true,raise_fleet_pool=5",
}
ARMS = {"ref": None, "i1": ITEMS[1], "i2": ITEMS[2], "i3": ITEMS[3], "i4": ITEMS[4], "i34": ITEMS[3] + "," + ITEMS[4], "i5": ITEMS[5],
        "v10": "VERSION",
        # item 3 without the weaker Imperial draft bonus (the +12 stays, no yield): the Imperial priority and the retake only
        "i3b": "mecatol_imperial_priority=true,mecatol_retake=true"}
# The v10 candidates after the item arms (items 3 and 4 as specified lowered the rule bots' VP: dropped), as overrides on version 9.
ARMS["v10a"] = ",".join([ITEMS[1], ITEMS[2], ITEMS[5]])
ARMS["v10b"] = ",".join([ITEMS[1], ITEMS[2], ITEMS[5], ARMS["i3b"]])
arm, workers = sys.argv[1], sys.argv[2]
n = int(sys.argv[3]) if len(sys.argv) > 3 else 480
first = int(sys.argv[4]) if len(sys.argv) > 4 else 0
os.makedirs(O, exist_ok=True)
tag = f"{arm}-{n}" if first == 0 else f"{arm}-{n}-{first}"
tb, res = f"{O}/{tag}.tables.jsonl", f"{O}/{tag}.jsonl"
rows = []
for i in range(first, first + n):
    p = (i // 24) % 4; seats = ["rule"] * 4; seats[p] = f"mcts:net={NET},sims=64/16,m=8,gumbel=0,lead=product,hgate=1,reach=1"
    rows.append({"id": f"b960-w5f-{i}", "seed": 1000000 + i, "place": p, "seats": seats, "players": ["x"] * 4, "group": "a", "mine": [p]})
open(tb, "w").writelines(json.dumps(r) + "\n" for r in rows)
version = "10" if ARMS[arm] == "VERSION" else "9"
cmd = ["nice", "-n", "10", BIN, "--tables", tb, "--out", res, "--workers", workers, "--bot-version", version, "--no-support-trade",
       "--game-timeout", "1200", "--max-decisions", "15000", "--rule-leadership-multi", "--answer-log", f"{O}/{tag}.answers.jsonl"]
if ARMS[arm] and ARMS[arm] != "VERSION":
    cmd += ["--bot-set", ARMS[arm]]
subprocess.run(cmd, env=dict(os.environ, TI4_MCTS_CARD_SET="te", TI4_REACH_CACHE="1"), stderr=open(res + ".log", "a"), check=True)
open(f"{O}/{tag}.done", "w").write("1")
