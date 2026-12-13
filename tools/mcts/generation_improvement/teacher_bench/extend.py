#!/usr/bin/env python3
"""extend.py ARM ... [--root DIR] [--all]: for every listed arm whose h2h screen (stat.json) is beyond +2 s.e. (share - 0.5 >= 2 s.e.; --all: every
listed arm), append 2,880 h2h tables (to 3,840 games) on the next free extension block (8,020,000 + 3,000 k, counter ROOT/ext_blocks.json; never
reused), same seat keys, binary and env as the arm's h2h part, not recorded. Prints the names of the extended arms (for queue.sh)."""
import argparse, json, os, subprocess, sys

ap = argparse.ArgumentParser(); ap.add_argument("arms", nargs="+"); ap.add_argument("--root", default="/root/deploytmp/generation-improvement/teacher-bench")
ap.add_argument("--all", action="store_true")
ap.add_argument("--to", type=int, default=3840, help="target games; a screen cut from a 960-seed block (h2h/tables-960.jsonl) is first restored to 960 from its own block")
a = ap.parse_args()
T = os.path.dirname(os.path.abspath(__file__))
cp = os.path.join(a.root, "ext_blocks.json")
blocks = json.load(open(cp)) if os.path.exists(cp) else {"next": 8020000, "arms": {}}
out = []
for arm in a.arms:
    sp = os.path.join(a.root, arm, "stat.json")
    if not os.path.exists(sp):
        print(f"{arm}: no stat.json, skipped", file=sys.stderr); continue
    h = json.load(open(sp))["summary"].get("h2h")
    if not h or h["n"] >= a.to or arm in blocks["arms"]:
        continue
    if not a.all and h["share"] - 0.5 < 2 * h["se"]:
        continue
    meta = json.load(open(os.path.join(a.root, arm, "arm.json"))); part = meta["parts"]["h2h"]
    hd = os.path.join(a.root, arm, "h2h"); full = os.path.join(hd, "tables-960.jsonl")
    if os.path.exists(full):
        cur = open(os.path.join(hd, "tables.jsonl")).readlines(); rows = open(full).readlines()
        if len(cur) < min(960, a.to):
            open(os.path.join(hd, "tables.jsonl"), "w").writelines(rows[:min(960, a.to)])
            part["games"] = min(960, a.to); json.dump(meta, open(os.path.join(a.root, arm, "arm.json"), "w"), indent=1)
        if a.to <= 960:
            blocks["arms"][arm] = "restored to 960 from its own block"; json.dump(blocks, open(cp, "w"), indent=1)
            out.append(arm); continue
    first = blocks["next"]; blocks["next"] += 3000; blocks["arms"][arm] = [first, first + 2879]
    json.dump(blocks, open(cp, "w"), indent=1)
    cmd = [sys.executable, os.path.join(T, "mk_tables.py"), "--arm", arm, "--candidate", part["candidate"], "--baseline", part["baseline"],
           "--seeds", str(first), "2880", "--mode", "h2h", "--bin", meta["bin"], "--record", "off", "--root", a.root]
    for k, v in meta.get("env", {}).items(): cmd += ["--env", f"{k}={v}"]
    subprocess.run(cmd, check=True)
    out.append(arm)
print(" ".join(out))
