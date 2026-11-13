#!/usr/bin/env python3
"""Extra evaluations inside the diversity half of the box (user decision 2026-11-13): 960-seed paired benches of ck4 at 256/64 and te-s3 at 256/64
(seeds 1,000,000-1,000,959, 3 rule bots with leadership_multi on, Support knob on, lead=product), and the variety groups b, c (240 games each) for te-s3.
Runs 3 workers only while the loop is in a generation-only phase (5 + 3 = 8 cores); a running job is stopped (it resumes by table id) when the loop starts
a training or an evaluation. Results: loop/extras-results.json."""
import json, math, os, subprocess, sys, time
D = "/root/deploytmp/diversity"; L = f"{D}/loop"; T = "/root/TI4-Bot-Dev/.claude/worktrees/diversity-1/tools/mcts"; BIN = f"{D}/bin/mcts_tables"
TE = "/root/deploytmp/te-redo/nets/te-s3/weights.t4w"; CK4 = f"{D}/nets/ck4/weights.t4w"
def heavy():
    out = subprocess.run(["ps", "-eo", "args"], capture_output=True, text=True).stdout
    return "selfplay_train" in out or any(f"{L}/{x}" in out for x in ("eval-", "big-", "b960-", "arm", "eval-rot")) or f"{D}/eval-rot" in out
def tables_b960(name, net, sims):
    tb = f"{L}/x-{name}.tables.jsonl"
    rows = []
    for i in range(960):
        p = (i // 24) % 4; seats = ["rule"] * 4; seats[p] = f"mcts:net={net},sims={sims},m=8,gumbel=0,lead=product"
        rows.append({"id": f"x-{name}-{i}", "seed": 1000000 + i, "place": p, "seats": seats, "players": ["x"] * 4, "group": "a", "mine": [p]})
    open(tb, "w").writelines(json.dumps(r) + "\n" for r in rows); return tb
JOBS = [("var-te", None), ("b256-ck4", (CK4, "256/64")), ("b256-te", (TE, "256/64"))]
def run_job(name, spec):
    res = f"{L}/x-{name}.jsonl"
    if os.path.exists(f"{L}/x-{name}.done"): return True
    if spec is None:
        tb = f"{L}/x-{name}.tables.jsonl"
        subprocess.run(["python3", f"{T}/diversity/make_eval.py", tb, TE, TE, "6000000", "120", "ev", "b:240,c:240"], check=True)
    else:
        tb = tables_b960(name, spec[0], spec[1].replace("/", "/"))
    p = subprocess.Popen(["nice", "-n", "5", BIN, "--tables", tb, "--out", res, "--workers", "3", "--bot-version", "7", "--no-support-trade", "--rule-leadership-multi"],
                         env=dict(os.environ, TI4_MCTS_CARD_SET="te"), stderr=open(f"{L}/x-{name}.log", "a"))
    while p.poll() is None:
        time.sleep(30)
        if heavy():
            p.terminate(); p.wait(60); return False
    open(f"{L}/x-{name}.done", "w").write("1"); return True
def pd(a, b):
    return json.loads(subprocess.run(["python3", f"{T}/diversity/paired_diff.py", a, b], capture_output=True, text=True).stdout)
def p_improve(d):
    m, se = d["win"]; return round(0.5 * (1 + math.erf(m / se / math.sqrt(2))), 3) if se else None
while True:
    pending = [j for j in JOBS if not os.path.exists(f"{L}/x-{j[0]}.done")]
    if not pending: break
    if heavy(): time.sleep(60); continue
    run_job(*pending[0])
res = {}
res["variety_te"] = json.loads(subprocess.run(["python3", f"{T}/diversity/eval_summary.py", f"{L}/x-var-te.jsonl"], capture_output=True, text=True).stdout)
d = pd(f"{L}/x-b256-te.jsonl", f"{L}/x-b256-ck4.jsonl"); d["p_improve"] = p_improve(d); res["bench960_256_ck4_vs_te"] = d
json.dump(res, open(f"{L}/extras-results.json", "w"), indent=1); print(json.dumps(res))
