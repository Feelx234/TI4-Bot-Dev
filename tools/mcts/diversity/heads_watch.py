#!/usr/bin/env python3
"""Automatic retraining of the any-leaf time heads per checkpoint (user 2026-11-14): when a checkpoint net ckN (N >= 8; ck7 has RV7) has its final weights, run
tools/mcts/solo/retrain_time_heads.sh ckN/weights.t4w /root/deploytmp/solo/tt/RV<N> (3 threads, nice, about 65-90 minutes, in the background while the
evaluation and generation continue) and, when OUT/report.json exists, register the heads in loop/heads.json ({"ck8": ".../RV8/weights.t4w"}); make_tables.py
reads that file (NETHEADS). A queue built before the heads exist has no fallback seats for that net (noted in loop/fallback.json by make_tables).
The other generators pause themselves above load 16 (gen_ext 14/16, gen2 16); the training is never paused."""
import json, os, re, subprocess, time
D = "/root/deploytmp/diversity"; L = f"{D}/loop"; S = "/root/deploytmp/solo/tt"; SH = "/root/TI4-Bot-Dev/.claude/worktrees/diversity-1/tools/mcts/solo/retrain_time_heads.sh"
running = {}
def reg():
    p = f"{L}/heads.json"; h = json.load(open(p)) if os.path.exists(p) else {}
    return p, h
while True:
    for d in sorted(os.listdir(f"{D}/nets")):
        m = re.fullmatch(r"ck(\d+)", d)
        if not m or int(m.group(1)) < 8: continue
        n = int(m.group(1)); out = f"{S}/RV{n}"; ck = f"{D}/nets/{d}"
        if not (os.path.exists(f"{ck}/weights.t4w") and os.path.exists(f"{ck}/train.json")): continue
        if os.path.exists(f"{out}/report.json"):
            p, h = reg()
            if d not in h:
                h[d] = f"{out}/weights.t4w"; json.dump(h, open(p, "w"), indent=1); print(time.strftime("%H:%M"), "registered", d, flush=True)
            continue
        if d in running and running[d].poll() is None: continue
        os.makedirs(out, exist_ok=True)
        running[d] = subprocess.Popen(["bash", SH, f"{ck}/weights.t4w", out], env=dict(os.environ, THREADS="3", ALL_SEATS="1"), stdout=open(f"{out}/retrain.log", "a"), stderr=subprocess.STDOUT)
        print(time.strftime("%H:%M"), "started heads for", d, flush=True)
    time.sleep(60)
