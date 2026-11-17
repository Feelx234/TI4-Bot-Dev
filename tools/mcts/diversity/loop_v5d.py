#!/usr/bin/env python3
"""The v5 diversity loop (user 2026-11-15: v5 is the default data and net): NO generation here (the v5b stream, gen_v5b.py, is the generator); a checkpoint every CK new
v5b games: reshard the v5 shards (held-out seed % 20 == 19, whole games) -> train_reach.py W (the reach recipe: warm start from the best v5 net, version 5, old v3 shards
zero-filled with reach_present = 0, v5 records visited more often, 3 threads) -> evaluate (fixed groups b, c 240 / d 120, paired group (a) 480, rotating recorded set
recorded as v5, every second checkpoint the 960 bench) with hgate=1,reach=1 on the net seat -> the new net is the teacher of the NEXT tables appended to the generator.
The v3 loop (loop.py) stays as the explicit control. usage: loop_v5.py [CK=2500] [--consumed N]   state: /root/deploytmp/diversity/loop5/state.json (resumable)"""
import json, os, re, subprocess, sys, time, shutil, datetime
D = "/root/deploytmp/diversity"; L = f"{D}/loop5d"; V = f"{D}/v5d"; VB = f"{D}/v5b"; VC = f"{D}/v5c"; R = "/root/deploytmp/reach"; T = "/root/TI4-Bot-Dev/.claude/worktrees/diversity-1/tools/mcts"
BIN = os.environ.get("LOOP_BIN", f"{D}/bin-int2/mcts_tables"); PY = "/root/mcts-venv/bin/python"; TD = f"{T}/diversity"
RB = os.environ.get("LOOP_BOT_VERSION", "10")  # rule bot v10 = the default since 2026-11-17 (docs/MCTS_INT_V10.md); 9 = the old -S files
SFX = "" if RB == "9" else f"v{RB}"  # bench files b960/big-<name>-S<SFX>: a v10 bench never reuses a v9 file (reference and arm share the version)
CK = int(sys.argv[1]) if len(sys.argv) > 1 and sys.argv[1].isdigit() else 2500
os.makedirs(L, exist_ok=True); ST = f"{L}/state.json"
def nlines(p):
    try: return sum(1 for _ in open(p))
    except Exception: return 0
st = json.load(open(ST)) if os.path.exists(ST) else {"ck": int(os.environ.get("K21_CK", "10")), "consumed": (int(sys.argv[sys.argv.index("--consumed") + 1]) if "--consumed" in sys.argv else nlines(f"{V}/results.jsonl")),
     "nets": [{"name": "te", "path": "/root/deploytmp/te-redo/nets/te-s3/weights.t4w"}, {"name": os.environ.get("K21_NAME", "ck10k22"), "path": os.environ.get("K21_NET", "/root/deploytmp/tokensplit/ck10-k22.t4w")}], "curve": []}
def save(): json.dump(st, open(ST, "w"), indent=1)
def log(*a): print(datetime.datetime.now(datetime.UTC).strftime("%H:%M:%S"), *a, flush=True)
def free_gb(): s = os.statvfs("/root"); return s.f_bavail * s.f_frsize / 1e9
def link_baselines():
    # (leaders switch 2026-11-15: the old bench references b960-*/big-* are leaders-off and are NOT linked; the loop recomputes its references with leaders on, files named *-L)
    pass
def hg(net):
    return ",hgate=1,reach=1" if ("/reach/nets/" in net or f"{D}/nets/" in net or "/newkinds/" in net or "-k2" in net or "/tokensplit/" in net) else ""
def run_tables(tb, res, workers="4", extra=(), env=None):
    subprocess.run(["nice", "-n", "5", BIN, "--tables", tb, "--out", res, "--workers", workers, "--bot-version", RB, "--no-support-trade", "--rule-leadership-multi", "--game-timeout", "1800", "--max-decisions", "15000", *extra],
                   env=dict(os.environ, TI4_MCTS_CARD_SET="te", TI4_REACH_CACHE="1", **(env or {})), stderr=open(res + ".log", "a"))
def evaluate(name, net, prev):
    tb = f"{L}/eval-{name}.tables.jsonl"; res = f"{L}/eval-{name}.jsonl"
    if os.path.exists(f"{L}/eval-{name}.done"): return json.loads(open(f"{L}/eval-{name}.summary").read())
    subprocess.run(["python3", f"{TD}/make_eval.py", tb, net, prev, "6000000", "120", "ev", "b:240,c:240,d:120"], check=True)
    run_tables(tb, res)
    s = subprocess.run(["python3", f"{TD}/eval_summary.py", res], capture_output=True, text=True).stdout.strip()
    open(f"{L}/eval-{name}.summary", "w").write(s); open(f"{L}/eval-{name}.done", "w").write("1"); return json.loads(s)
def evaluate_rot(k, net, prev):
    d = f"{D}/eval-rot-v5d/ck{k}"; os.makedirs(f"{d}/shards", exist_ok=True); tb = f"{d}/tables.jsonl"; res = f"{d}/results.jsonl"
    if os.path.exists(f"{d}/done"): return json.loads(open(f"{d}/summary").read())
    subprocess.run(["python3", f"{TD}/make_eval.py", tb, net, prev, str(7000000 + 10000 * k), "60", f"evr{k}"], check=True)
    run_tables(tb, res, extra=("--record", f"{d}/shards"), env={"MCTS_RECORD_FEATURES": "5", "MCTS_RECORD_KINDS": "22"})
    s = subprocess.run(["python3", f"{TD}/eval_summary.py", res], capture_output=True, text=True).stdout.strip()
    open(f"{d}/summary", "w").write(s); open(f"{d}/done", "w").write("1"); return json.loads(s)
def bench(kind, name, net, n):
    res = f"{L}/{kind}-{name}-S{SFX}.jsonl"; tb = f"{L}/{kind}-{name}-S{SFX}.tables.jsonl"   # -H: heuristics + leaders on (bot version RB)
    if os.path.exists(f"{L}/{kind}-{name}-S{SFX}.done"): return res
    rows = []
    for i in range(n):
        p = (i // 24) % 4 if kind == "b960" else i % 4; seats = ["rule"] * 4; seats[p] = f"mcts:net={net},sims=64/16,m=8,gumbel=0,lead=product{hg(net)}"
        rows.append({"id": f"{kind}-{name}-{i}", "seed": (1000000 if kind == "b960" else 6100000) + i, "place": p, "seats": seats, "players": ["x"] * 4, "group": "a", "mine": [p]})
    open(tb, "w").writelines(json.dumps(r) + "\n" for r in rows); run_tables(tb, res)
    open(f"{L}/{kind}-{name}-S{SFX}.done", "w").write("1"); return res
def pd(a, b): return json.loads(subprocess.run(["python3", f"{TD}/paired_diff.py", a, b], capture_output=True, text=True).stdout)
def reshard():
    old = [f"{VB}/shards", f"{D}/v5/shards"]
    rot = f"{D}/eval-rot-v5"
    old += [f"{rot}/{x}/shards" for x in (sorted(os.listdir(rot)) if os.path.isdir(rot) else [])]
    subprocess.run([PY, f"{T}/reach/reshard_v5.py", "--src", *[x for x in old if os.path.isdir(x)], "--train", f"{D}/data/v5all-train", "--held", f"{D}/data/v5all-held", "--done", f"{D}/data/v5all-done.json", "--workers", "2"],
                   stdout=open(f"{L}/reshard.log", "a"), stderr=subprocess.STDOUT, check=True)
    mid = [f"{VC}/shards"]; rot = f"{D}/eval-rot-v5k"
    mid += [f"{rot}/{x}/shards" for x in (sorted(os.listdir(rot)) if os.path.isdir(rot) else [])]
    subprocess.run([PY, f"{T}/reach/reshard_v5.py", "--src", *[x for x in mid if os.path.isdir(x)], "--train", f"{D}/data/v5call-train", "--held", f"{D}/data/v5call-held", "--done", f"{D}/data/v5call-done.json", "--workers", "2"],
                   stdout=open(f"{L}/reshard.log", "a"), stderr=subprocess.STDOUT, check=True)
    new = [f"{V}/shards"]; rot = f"{D}/eval-rot-v5d"
    new += [f"{rot}/{x}/shards" for x in (sorted(os.listdir(rot)) if os.path.isdir(rot) else [])]
    subprocess.run([PY, f"{T}/reach/reshard_v5.py", "--src", *[x for x in new if os.path.isdir(x)], "--train", f"{D}/data/v5dall-train", "--held", f"{D}/data/v5dall-held", "--done", f"{D}/data/v5dall-done.json", "--workers", "2"],
                   stdout=open(f"{L}/reshard.log", "a"), stderr=subprocess.STDOUT, check=True)
def adaptive_seeds():
    # games of tables tagged sched=adaptive (the cheap 16/4 minor kinds): their policy loss for those kinds is masked by selfplay_train (TI4_ADAPT_SEEDS)
    seeds = []
    for tf in (f"{VB}/tables.jsonl", f"{VC}/tables.jsonl", f"{V}/tables.jsonl"):
      for l in open(tf):
        t = json.loads(l)
        if t.get("sched") == "adaptive": seeds.append(t["seed"])
    open(f"{V}/adaptive_seeds.txt", "w").write(" ".join(map(str, seeds)))
    return f"{V}/adaptive_seeds.txt"
def train(k, init):
    name = f"ck{k}"; out = f"{R}/nets/{name}"
    if not (os.path.exists(f"{out}/weights.t4w") and os.path.exists(f"{out}/train.json")):
        subprocess.run([PY, f"{T}/reach/train_reach.py", "W", name, "--version", "5", "--threads", "3", "--init", init, "--train-dir", f"{D}/data/v5all-train", "--extra-train", f"{D}/data/v5call-train", f"{D}/data/v5dall-train", "--extra-held", f"{D}/data/v5call-held", f"{D}/data/v5dall-held"],
                       stdout=open(f"{L}/train-{name}.log", "a"), stderr=subprocess.STDOUT, env=dict(os.environ, TI4_ADAPT_SEEDS=adaptive_seeds(), TI4_TARGET_KINDS="22"))
    if os.path.exists(f"{out}/weights.t4w") and not os.path.exists(f"{D}/nets/{name}"): os.symlink(out, f"{D}/nets/{name}")
    return f"{out}/weights.t4w"
def next_tables(k, net):
    # 4,000 v5c tables with the new net as teacher (make_v5d.py: k21 layout, adaptive half with the new-kind schedule), appended to the v5c generator's list
    out = f"{V}/tables-ck{k}.jsonl"
    subprocess.run(["python3", f"{TD}/make_v5d.py", out, "4000", str(4900000 + 10000 * k), f"ck{k}", net], check=True)
    open(f"{V}/tables.jsonl", "a").writelines(open(out).readlines())   # gen_v5c.py restarts itself when the file changes (resume by table id)
link_baselines()
def checkpoint():
    k = st["ck"] + 1; st["consumed"] = nlines(f"{V}/results.jsonl"); log("checkpoint", k, "v5b games", st["consumed"])
    init = st["nets"][-1]["path"]; prev = init; prev_name = st["nets"][-1]["name"]
    log("stage reshard"); reshard()
    log("stage train", init)
    new = train(k, init)
    if not os.path.exists(new): raise RuntimeError(f"training of ck{k} produced no weights: see {L}/train-ck{k}.log")
    log("stage evaluate")
    ev = evaluate(f"ck{k}", new, prev); evr = evaluate_rot(k, new, prev)
    rn, rp, rt = bench("big", f"ck{k}", new, 480), bench("big", prev_name, prev, 480), bench("big", "te", st["nets"][0]["path"], 480)
    big = {"ck_vs_prev": pd(rp, rn), "ck_vs_te": pd(rt, rn)}
    b960 = None
    if k % 2 == 0:
        a, b, c = bench("b960", f"ck{k}", new, 960), bench("b960", prev_name, prev, 960), bench("b960", "te", st["nets"][0]["path"], 960)
        b960 = {"ck_vs_te": pd(c, a), "ck_vs_prev": pd(b, a)}
    st["curve"].append({"ck": k, "net": f"ck{k}", "v5b_games": st["consumed"], "eval": ev, "eval_rotating": evr, "big_a": big, "bench960": b960})
    st["nets"].append({"name": f"ck{k}", "path": new}); st["ck"] = k; save()
    log("stage next tables"); next_tables(k, new); log("checkpoint", k, "done", ev)
import traceback
last_hb = 0; pending = False
while True:
    try:
        if time.time() - last_hb > 600:
            log("heartbeat: ck", st["ck"], "v5b games", nlines(f"{V}/results.jsonl"), "consumed", st["consumed"], "free GB", round(free_gb()))
            last_hb = time.time()
        if free_gb() < 40: open(f"{L}/DISK_LOW", "w").write(str(free_gb())); log("DISK LOW"); time.sleep(300); continue
        if not pending and nlines(f"{V}/results.jsonl") - st["consumed"] < CK: time.sleep(120); continue
        pending = True            # a failed stage is retried (training resumes from its checkpoint, finished evaluations are cached)
        checkpoint(); pending = False
    except Exception as e:
        log("ERROR in the checkpoint cycle (retry in 5 minutes):", repr(e)); traceback.print_exc()
        open(f"{L}/ALERT", "a").write(f"{datetime.datetime.now(datetime.UTC)} {e!r}\n"); time.sleep(300)
