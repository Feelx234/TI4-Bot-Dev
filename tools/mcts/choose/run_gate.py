"""Gate table: held windows (production: stage 0 eval 48 + budget-study 24; Leadership: 21) scored by net(s) in chooseoracle dump files.
usage: run_gate.py DUMP_DIR NETKEY [NETKEY...]  (NETKEY: substring of the net path in the 'values' dict; 'rule' = the rule option always)"""
import glob
import json
import sys
import numpy as np
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import gate, labels

dump = sys.argv[1]
nets = sys.argv[2:]
stage0 = labels.load_stage0(["/root/deploytmp/mcts-data/production/oracle/eval"])
bprod = labels.load_budget("/root/deploytmp/budget-study/out-prod", "prod")
blead = labels.load_budget("/root/deploytmp/budget-study/out-lead", "lead")
held = {"prod-stage0": list(stage0.values()), "prod-budget": list(bprod.values()), "lead": list(blead.values())}
# merged prod windows: stage0 + budget bundles on the same window (same seed, at) are different windows in practice; keep apart.
scores = {}
for f in glob.glob(f"{dump}/held-*.jsonl"):
    for l in open(f):
        r = json.loads(l)
        if r.get("kind") not in ("prod", "lead"):
            continue
        key = tuple(sorted(r["seq"])) if r["kind"] == "prod" else int(r["bought"])
        scores.setdefault((r["kind"], r["seed"], r["at"]), {})[key] = r
def pick(netkey, field):
    def fn(s, rule):
        if netkey == "rule":
            return 0.0
        v = [x for k, x in s["values"].items() if netkey in k]
        return v[0][field]
    return fn
def combo(netkey, w):
    def fn(s, rule):
        v = [x for k, x in s["values"].items() if netkey in k][0]
        return v["p"] + w * v["vp"] / 10
    return fn
for name, wins in held.items():
    have = [w for w in wins if (w["kind"], w["seed"], w["at"]) in scores]
    print(f"== {name}: {len(have)} of {len(wins)} windows dumped; mean options {np.mean([len(w['options']) for w in have]):.1f}" if have else f"== {name}: none")
    if not have:
        continue
    for nk in nets:
        for label, fn in (("p", pick(nk, "p")), ("vp", pick(nk, "vp")), ("p+vp", combo(nk, 1.0))):
            rows = gate.evaluate(have, scores, fn)
            print(f"  {nk[-24:]:>24} {label:5s}", json.dumps(gate.summarize(rows)))
