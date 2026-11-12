import sys, json
from pathlib import Path
import numpy as np
sys.path.insert(0, str(Path(__file__).resolve().parent)); sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import gate, labels, scorer
from ti4mcts.export import load_net
from ti4mcts.data import Shard
kind, ftp = sys.argv[1], sys.argv[2]
dump = "/root/deploytmp/budget-build/dump2"
sh = Shard(next(Path(dump).glob("shards/held/*")))
base = load_net("/root/deploytmp/features-v3/nets/scratch-v3/weights.t4w", sh.schema)
ft = load_net(ftp, sh.schema)
if kind == "prod":
    sets = [{("prod",) + k: v for k, v in labels.load_stage0(["/root/deploytmp/mcts-data/production/oracle/eval"]).items()}, {("prod",) + k: v for k, v in labels.load_budget("/root/deploytmp/budget-study/out-prod", "prod").items()}]
else:
    sets = [{("lead",) + k: v for k, v in labels.load_budget("/root/deploytmp/budget-study/out-lead", "lead").items()}]
wins = []
for lab in sets:
    wins += scorer.load_windows(dump, "held", kind, lab, base, {"ft": ft})
sc = scorer.to_scores(wins, lambda w: w["vals"]["ft"][0])
for m in (0, 0.005, 0.01, 0.02, 0.03, 0.05, 0.08):
    rows = scorer.gate_rows(wins, sc, margin=m)
    s = gate.summarize(rows)
    print(f"{kind} margin {m}: n={s['windows']} gain {s['gain'][0]:+.3f} [{s['gain'][1]:+.3f},{s['gain'][2]:+.3f}] P(imp) {s['P_improve']:.2f} deviated {s['deviated']:.2f}")
