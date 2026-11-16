#!/usr/bin/env python3
"""Tables of the v5d stream (22-kind layout, rule-bot version 9): make_v5d.py OUT.jsonl N FIRST_SEED TEACHER_NAME TEACHER_K21_WEIGHTS
Same plan as make_tables.py (goal/greedy/rule seats, waste/wmove, exploration, hgate) with the own-net teacher seats on the k21 expansion; the adaptive half (even seeds)
gets the search schedule of docs/MCTS_NEWKINDS.md: kb=menu+activate+jolnar_hero@256/64 and the cheap kinds (the 8 minor + target + window + legendary_use) @16/4;
jolnar_agent stays >= 64/16 and retreat / retreat_announce / diplomacy plain 64/16 (their defaults). Tables carry sched=adaptive|base, teacher, layout=k21."""
import json, os, subprocess, sys
out, n, first, name, w = sys.argv[1], sys.argv[2], sys.argv[3], sys.argv[4], sys.argv[5]
D = "/root/deploytmp/diversity"; T = "/root/TI4-Bot-Dev/.claude/worktrees/diversity-1/tools/mcts/diversity"
st = json.load(open(f"{D}/loop5k/state.json")); nets = [x for x in st["nets"] if x["name"] != "te"]
tj = f"{D}/v5d/teachers.json"; os.makedirs(f"{D}/v5d", exist_ok=True)
json.dump([{"name": x["name"], "path": x["path"], "scale": 0.5} for x in nets] + [{"name": name, "path": w, "scale": 1.0}], open(tj, "w"))
tmp = out + ".plain"
subprocess.run(["python3", f"{T}/make_tables.py", tmp, n, first, f"{D}/loop/goals.json"], check=True, stderr=open(f"{D}/v5d/plan.txt", "a"),
               env=dict(os.environ, DIV_TEACHERS=tj, DIV_LATEST=f"{name}:{w}", DIV_WASTE="1", DIV_HGATE="1", DIV_FB="1"))
MINOR = "secondary+score+imperial+peace+agent_planet+agent_infantry+research+construct+target+window+legendary_use"
KB = f",kb=menu+activate+jolnar_hero@256/64,kb={MINOR}@16/4"
rows = []
for l in open(tmp):
    t = json.loads(l); t["teacher"] = name; t["layout"] = "k22"
    if t["seed"] % 2 == 0:
        t["sched"] = "adaptive"
        t["seats"] = [(s + KB) if ((s.startswith("mcts:net") and "sims=64/16" in s and "greedy=" not in s) or (s.startswith("goal(") and ":mcts:net" in s and "sims=64/16" in s and "greedy=" not in s.split("):", 1)[1])) else s for s in t["seats"]]
    else:
        t["sched"] = "base"
    rows.append(json.dumps(t) + "\n")
open(out, "w").writelines(rows); os.remove(tmp)
