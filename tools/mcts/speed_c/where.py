#!/usr/bin/env python3
"""where.py OUT.jsonl [...]: where the simulations of the MCTS seats go (mcts_tables with TI4_MCTS_SPEED=1), per tree kind:
searches per game, simulation share, search CPU share (wall of the searches), the share of searches (and their simulations) whose choice
is the net's top-prior option, sharp priors (top >= 0.95), tree reuse (searches on a kept subtree, inherited root visits per reused search),
evaluator share of the search time, and per round the simulations. Also repeated evaluations (evals_rep) and CPU per game."""
import json, sys, collections
F = ["searches", "attempted", "sims", "agree", "agree_sims", "sharp", "sharp_agree", "sharp_sims", "reused", "reused_n", "evals", "cands", "wall_ns", "eval_ns", "engine_ns", "share_pm", "qgap_m", "qgap_n"]
kinds = collections.defaultdict(lambda: collections.Counter())
rounds = collections.Counter(); rsearch = collections.Counter()
games = 0; cpu = []; ev = [0, 0, 0]
for p in sys.argv[1:]:
    for l in open(p):
        g = json.loads(l)
        if not g.get("speed"): continue
        games += 1; cpu.append(g.get("cpu_s", 0))
        for i, x in enumerate(g.get("evals_rep", [0, 0, 0])): ev[i] += x
        for sp in g["speed"]:
            if not sp: continue
            for k, v in sp["kinds"].items():
                name, mode = k.split(":")
                for kk in (name, "ALL", f"{name}:{mode}"):
                    for f, x in zip(F, v): kinds[kk][f] += x
            for r, (s, a) in enumerate(sp["rounds"]):
                rounds[r] += a; rsearch[r] += s
tot = kinds["ALL"]
print(f"{games} games, CPU per game median {sorted(cpu)[len(cpu)//2]:.2f} s; evaluations per game {ev[0]/games:.0f}, repeated within a search {100*ev[1]/max(1,ev[0]):.1f} %, within the game {100*ev[2]/max(1,ev[0]):.1f} %\n")
print("| kind | searches/game | sims/game | sim share % | search time share % | choice = top prior % | sims on those % | top prior >= .95 % | reused % | inherited visits / reused search | eval share of search time % | mean Q gap pp |")
print("|---|---|---|---|---|---|---|---|---|---|---|---|")
order = sorted([k for k in kinds if ":" not in k and k != "ALL"], key=lambda k: -kinds[k]["attempted"]) + ["ALL"]
for k in order:
    c = kinds[k]; s = max(1, c["searches"])
    print(f"| {k} | {c['searches']/games:.1f} | {c['attempted']/games:.0f} | {100*c['attempted']/tot['attempted']:.1f} | {100*c['wall_ns']/tot['wall_ns']:.1f} | {100*c['agree']/s:.0f} | {100*c['agree_sims']/max(1,c['attempted']):.0f} | {100*c['sharp']/s:.0f} | {100*c['reused']/s:.0f} | {c['reused_n']/max(1,c['reused']):.1f} | {100*c['eval_ns']/max(1,c['wall_ns']):.0f} | {c['qgap_m']/max(1,c['qgap_n'])/10:.2f} |")
print("\n| round | searches/game | sims/game | sim share % |\n|---|---|---|---|")
ta = sum(rounds.values())
for r in sorted(rounds):
    if rounds[r]: print(f"| {r} | {rsearch[r]/games:.1f} | {rounds[r]/games:.0f} | {100*rounds[r]/ta:.1f} |")
