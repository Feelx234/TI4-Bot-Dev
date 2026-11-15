#!/usr/bin/env python3
"""Extra evaluations inside the diversity half of the box (user decision 2026-11-13): 960-seed paired benches of ck4 at 256/64 and te-s3 at 256/64
(seeds 1,000,000-1,000,959, 3 rule bots with leadership_multi on, Support knob on, lead=product), and the variety groups b, c (240 games each) for te-s3.
Runs 3 workers only while the loop is in a generation-only phase (5 + 3 = 8 cores); a running job is stopped (it resumes by table id) when the loop starts
a training or an evaluation. Results: loop/extras-results.json."""
import json, math, os, subprocess, sys, time
import re as _re
def hg(net):
    """home gate (core-mcts-homegate-1): `hgate=1` for the net seat of checkpoints ck10 and later (their training data carries gated features); te-s3 and ck<=9 stay ungated."""
    if "/reach/nets/" in net:  # v4/v5-header nets (v5 is the default net): hgate + reach columns
        return ",hgate=1,reach=1"
    m = _re.search(r"/ck(\d+)/", net)
    return ",hgate=1" if m and int(m.group(1)) >= 10 else ""
D = "/root/deploytmp/diversity"; L = f"{D}/loop"; T = "/root/TI4-Bot-Dev/.claude/worktrees/diversity-1/tools/mcts"; BIN = f"{D}/bin/mcts_tables"
TE = "/root/deploytmp/te-redo/nets/te-s3/weights.t4w"; CK4 = f"{D}/nets/ck4/weights.t4w"
CURRENT = [None]
def heavy():
    """Pause rule (user 2026-11-14): only the 1-minute load average above 16 pauses a job (it resumes by table id)."""
    return float(open("/proc/loadavg").read().split()[0]) > 16
def tables_b960(name, net, sims):
    pre = "" if name.startswith("b960-") else "x-"
    tb = f"{L}/{pre}{name}.tables.jsonl"
    rows = []
    for i in range(960):
        p = (i // 24) % 4; seats = ["rule"] * 4; seats[p] = f"mcts:net={net},sims={sims},m=8,gumbel=0,lead=product{hg(net)}"
        rows.append({"id": f"{pre}{name}-{i}", "seed": 1000000 + i, "place": p, "seats": seats, "players": ["x"] * 4, "group": "a", "mine": [p]})
    open(tb, "w").writelines(json.dumps(r) + "\n" for r in rows); return tb
CK5 = f"{D}/nets/ck5/weights.t4w"; CK7 = f"{D}/nets/ck7/weights.t4w"
CK9 = f"{D}/nets/ck9/weights.t4w"
JOBS = [("b960-ck9", (CK9, "64/16")), ("b960-ck7", (CK7, "64/16")), ("b960-ck5", (CK5, "64/16")), ("var-te", None), ("b256-ck4", (CK4, "256/64")), ("b256-te", (TE, "256/64"))]  # b960-ck5: the loop's own file names (the loop would only bench even checkpoints)
def run_job(name, spec):
    pre = "" if name.startswith("b960-") else "x-"
    res = f"{L}/{pre}{name}.jsonl"
    if os.path.exists(f"{L}/{pre}{name}.done"): return True
    if spec is None:
        tb = f"{L}/x-{name}.tables.jsonl"
        subprocess.run(["python3", f"{T}/diversity/make_eval.py", tb, TE, TE, "6000000", "120", "ev", "b:240,c:240"], check=True)
    else:
        tb = tables_b960(name, spec[0], spec[1])
    CURRENT[0] = tb
    p = subprocess.Popen(["nice", "-n", "5", BIN, "--tables", tb, "--out", res, "--workers", "4", "--bot-version", "7", "--no-support-trade", "--rule-leadership-multi"],
                         env=dict(os.environ, TI4_MCTS_CARD_SET="te"), stderr=open(f"{L}/x-{name}.log", "a"))
    while p.poll() is None:
        time.sleep(30)
        if heavy():
            p.terminate(); p.wait(60); return False
    open(f"{L}/{pre}{name}.done", "w").write("1"); return True
def pd(a, b):
    return json.loads(subprocess.run(["python3", f"{T}/diversity/paired_diff.py", a, b], capture_output=True, text=True).stdout)
def p_improve(d):
    m, se = d["win"]; return round(0.5 * (1 + math.erf(m / se / math.sqrt(2))), 3) if se else None
while True:
    pending = [j for j in JOBS if not os.path.exists(f"{L}/{'' if j[0].startswith('b960-') else 'x-'}{j[0]}.done")]
    if not pending: break
    ready = [j for j in pending if j[1] is None or os.path.exists(j[1][0])]  # a job whose net does not exist yet (ck9) waits
    if not ready or heavy(): time.sleep(120); continue
    run_job(*ready[0])
res = {}
res["variety_te"] = json.loads(subprocess.run(["python3", f"{T}/diversity/eval_summary.py", f"{L}/x-var-te.jsonl"], capture_output=True, text=True).stdout)
d = pd(f"{L}/x-b256-te.jsonl", f"{L}/x-b256-ck4.jsonl"); d["p_improve"] = p_improve(d); res["bench960_256_ck4_vs_te"] = d
json.dump(res, open(f"{L}/extras-results.json", "w"), indent=1); print(json.dumps(res))
