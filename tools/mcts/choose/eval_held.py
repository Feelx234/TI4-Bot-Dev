"""Score the held windows with a net (python forward on the dumped v3 afterstates) and print the gate table.
usage: eval_held.py DUMP WEIGHTS [WEIGHTS...]"""
import json
import sys
from pathlib import Path
import numpy as np
import torch

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
sys.path.insert(0, str(Path(__file__).resolve().parent))
import finetune as ft
import gate, labels
from ti4mcts.export import load_net

dump = sys.argv[1]
S0 = labels.load_stage0(["/root/deploytmp/mcts-data/production/oracle/eval"])
BP = labels.load_budget("/root/deploytmp/budget-study/out-prod", "prod")
BL = labels.load_budget("/root/deploytmp/budget-study/out-lead", "lead")
sets = {"prod-stage0 (48)": ("prod", {("prod",) + k: v for k, v in S0.items()}), "prod-budget (24)": ("prod", {("prod",) + k: v for k, v in BP.items()}), "lead (21)": ("lead", {("lead",) + k: v for k, v in BL.items()})}
for name, (kind, lab) in sets.items():
    items, shards = ft.collect(dump, "held", [kind], lab)
    byw = ft.split_wins(items)
    wins = [w for w in lab.values() if (w["kind"], w["seed"], w["at"]) in byw]
    print(f"== {name}: {len(byw)} windows, {len(items)} scored options; label spread: {json.dumps(labels.windows_stats(wins))}")
    for wp in sys.argv[2:]:
        net = load_net(wp, next(iter(shards.values())).schema)
        sc = ft.score_table(net, byw, shards)
        for lab_, fn in (("p", lambda s, r: s["p"]), ("vp", lambda s, r: s["vp"]), ("p+vp", lambda s, r: s["p"] + s["vp"] / 10)):
            rows = gate.evaluate(wins, sc, fn)
            print(f"  {Path(wp).parent.name:>12} {lab_:5s}", json.dumps(gate.summarize(rows)))
