#!/usr/bin/env python3
"""Continuous diversity loop (docs/MCTS_DIVERSITY.md): generate -> checkpoint every CK games -> retrain (warm start, 3 threads) -> evaluate
(fixed paired suite, 3 workers) -> the new net becomes a teacher of the next queue. Worker budget: generation 5 workers alone, 2 while a
training or an evaluation runs. Stops starting new work after the deadline (UTC) and when disk is low.
usage: loop.py DEADLINE_UTC_HHMM [CK=1250]      state in /root/deploytmp/diversity/loop/state.json (resumable)"""
import json, os, subprocess, sys, time, shutil, datetime
import re as _re
def hg(net):
    """home gate (core-mcts-homegate-1): `hgate=1` for the net seat of checkpoints ck10 and later (their training data carries gated features); te-s3 and ck<=9 stay ungated."""
    if "/reach/nets/" in net:  # v4/v5-header nets (v5 is the default net): hgate + reach columns
        return ",hgate=1,reach=1"
    m = _re.search(r"/ck(\d+)/", net)
    return ",hgate=1" if m and int(m.group(1)) >= 10 else ""
D = "/root/deploytmp/diversity"; L = f"{D}/loop"; T = "/root/TI4-Bot-Dev/.claude/worktrees/diversity-1/tools/mcts"
BIN = f"{D}/bin/mcts_tables"; PY = "/root/mcts-venv/bin/python"
DEADLINE = sys.argv[1]; CK = int(sys.argv[2]) if len(sys.argv) > 2 else 1250
os.makedirs(L, exist_ok=True)
ST = f"{L}/state.json"
st = json.load(open(ST)) if os.path.exists(ST) else {"ck": 0, "queue": 0, "consumed": 0, "nets": [{"name": "te", "path": "/root/deploytmp/te-redo/nets/te-s3/weights.t4w"}], "curve": []}
def save(): json.dump(st, open(ST, "w"), indent=1)
def log(*a):
    print(datetime.datetime.utcnow().strftime("%H:%M:%S"), *a, flush=True)
def free_gb(): return shutil.disk_usage("/root").free / 1e9
def past_deadline():
    h, m = int(DEADLINE[:2]), int(DEADLINE[2:]); n = datetime.datetime.utcnow(); return (n.hour, n.minute) >= (h, m) and n.hour < 12
def max_w(default=6):
    try: return min(default, int(open(f"{L}/GEN_WORKERS").read()))  # cap set by hand while a from-scratch arm trains
    except Exception: return default
def qdir(q): return f"{D}/gen" if q == 0 else f"{D}/gen-q{q}"
gen = None; gen_workers = 0
def stop_gen():
    global gen, gen_workers
    if gen and gen.poll() is None:
        gen.terminate()
        try: gen.wait(30)
        except Exception: gen.kill()
    gen, gen_workers = None, 0
def start_gen(w):
    global gen, gen_workers
    if gen and gen.poll() is None and gen_workers == w: return
    stop_gen()
    if w == 0 or free_gb() < 40: return
    d = qdir(st["queue"]); os.makedirs(f"{d}/shards", exist_ok=True)
    env = dict(os.environ, TI4_MCTS_CARD_SET="te", MCTS_RECORD_FEATURES="3")
    gen = subprocess.Popen(["nice", "-n", "3", BIN, "--tables", f"{d}/tables.jsonl", "--out", f"{d}/results.jsonl", "--workers", str(w), "--bot-version", "7", "--no-support-trade", "--record", f"{d}/shards"],
                           env=env, stderr=open(f"{d}/gen.log", "a")); gen_workers = w
    log("gen queue", st["queue"], "workers", w)
def make_queue(q):
    d = qdir(q); os.makedirs(d, exist_ok=True)
    if os.path.exists(f"{d}/tables.jsonl"): return
    tj = f"{L}/teachers-{q}.json"; nets = st["nets"]
    json.dump([{"name": n["name"], "path": n["path"], "scale": 1.0 if i == len(nets) - 1 else 0.5} for i, n in enumerate(nets) if n["name"] != "te"], open(tj, "w"))
    env = dict(os.environ, DIV_TEACHERS=tj)
    gj = f"{L}/goals.json"; args = ["python3", f"{T}/diversity/make_tables.py", f"{d}/tables.jsonl", "4000", str(4000000 + 10000 * q)] + ([gj] if os.path.exists(gj) else [])
    subprocess.run(args, env=env, check=True, stderr=open(f"{d}/plan.txt", "w"))
def recorded():  # games finished in the current queue
    p = f"{qdir(st['queue'])}/results.jsonl"
    return sum(1 for _ in open(p)) if os.path.exists(p) else 0
def run(cmd, out, env=None):
    with open(out, "a") as f: return subprocess.run(cmd, stdout=f, stderr=subprocess.STDOUT, env=dict(os.environ, **(env or {}))).returncode
def evaluate(name, net, prev):
    tb = f"{L}/eval-{name}.tables.jsonl"; res = f"{L}/eval-{name}.jsonl"
    if os.path.exists(f"{L}/eval-{name}.done"): return json.loads(open(f"{L}/eval-{name}.summary").read())
    subprocess.run(["python3", f"{T}/diversity/make_eval.py", tb, net, prev, "6000000", "120", "ev", "b:240,c:240,d:120"], check=True)
    # resumable: done ids are skipped by the harness
    subprocess.run(["nice", "-n", "5", BIN, "--tables", tb, "--out", res, "--workers", "4", "--bot-version", "7", "--no-support-trade", "--rule-leadership-multi"],
                   env=dict(os.environ, TI4_MCTS_CARD_SET="te"), stderr=open(f"{L}/eval-{name}.log", "a"))
    s = subprocess.run(["python3", f"{T}/diversity/eval_summary.py", res], capture_output=True, text=True).stdout.strip()
    open(f"{L}/eval-{name}.summary", "w").write(s); open(f"{L}/eval-{name}.done", "w").write("1"); return json.loads(s)
def evaluate_rot(k, net, prev):
    # rotating evaluation: fresh seeds 7,000,000 + 10,000 k, 240 games, RECORDED (shards enter the next checkpoint's training pool)
    d = f"{D}/eval-rot/ck{k}"; os.makedirs(f"{d}/shards", exist_ok=True); tb = f"{d}/tables.jsonl"; res = f"{d}/results.jsonl"
    if os.path.exists(f"{d}/done"): return json.loads(open(f"{d}/summary").read())
    subprocess.run(["python3", f"{T}/diversity/make_eval.py", tb, net, prev, str(7000000 + 10000 * k), "60", f"evr{k}"], check=True)
    subprocess.run(["nice", "-n", "5", BIN, "--tables", tb, "--out", res, "--workers", "4", "--bot-version", "7", "--no-support-trade", "--rule-leadership-multi", "--record", f"{d}/shards"],
                   env=dict(os.environ, TI4_MCTS_CARD_SET="te", MCTS_RECORD_FEATURES="3"), stderr=open(f"{d}/log", "a"))
    s = subprocess.run(["python3", f"{T}/diversity/eval_summary.py", res], capture_output=True, text=True).stdout.strip()
    open(f"{d}/summary", "w").write(s); open(f"{d}/done", "w").write("1"); return json.loads(s)
def evaluate_big(name, net):
    # paired larger suite, group (a) only: 480 games, seeds 6,100,000+ (inside the never-trained range), net at 64/16 + 3 rule bots (leadership_multi on)
    res = f"{L}/big-{name}.jsonl"; tb = f"{L}/big-{name}.tables.jsonl"
    if os.path.exists(f"{L}/big-{name}.done"): return res
    rows = []
    for i in range(480):
        p = i % 4; seats = ["rule"] * 4; seats[p] = f"mcts:net={net},sims=64/16,m=8,gumbel=0,lead=product{hg(net)}"
        rows.append({"id": f"big-{name}-{i}", "seed": 6100000 + i, "place": p, "seats": seats, "players": ["x"] * 4, "group": "a", "mine": [p]})
    open(tb, "w").writelines(json.dumps(r) + "\n" for r in rows)
    subprocess.run(["nice", "-n", "5", BIN, "--tables", tb, "--out", res, "--workers", "4", "--bot-version", "7", "--no-support-trade", "--rule-leadership-multi"],
                   env=dict(os.environ, TI4_MCTS_CARD_SET="te"), stderr=open(f"{L}/big-{name}.log", "a"))
    open(f"{L}/big-{name}.done", "w").write("1"); return res
def big_suite(k, new, prev, prev_name):
    rn, rp, rt = evaluate_big(f"ck{k}", new), evaluate_big(prev_name, prev), evaluate_big("te", st["nets"][0]["path"])
    out = {}
    for lab, (x, y) in {"ck_vs_prev": (rp, rn), "ck_vs_te": (rt, rn), "prev_vs_te": (rt, rp)}.items():
        out[lab] = json.loads(subprocess.run(["python3", f"{T}/diversity/paired_diff.py", x, y], capture_output=True, text=True).stdout)
    return out
def evaluate_960(name, net):
    # standard bench seeds 1,000,000-1,000,959, place = (i/24)%4, net at 64/16 lead=product vs 3 rule bots (leadership_multi on); cached per net
    res = f"{L}/b960-{name}.jsonl"; tb = f"{L}/b960-{name}.tables.jsonl"
    if os.path.exists(f"{L}/b960-{name}.done"): return res
    rows = []
    for i in range(960):
        p = (i // 24) % 4; seats = ["rule"] * 4; seats[p] = f"mcts:net={net},sims=64/16,m=8,gumbel=0,lead=product{hg(net)}"
        rows.append({"id": f"b960-{name}-{i}", "seed": 1000000 + i, "place": p, "seats": seats, "players": ["x"] * 4, "group": "a", "mine": [p]})
    open(tb, "w").writelines(json.dumps(r) + "\n" for r in rows)
    subprocess.run(["nice", "-n", "5", BIN, "--tables", tb, "--out", res, "--workers", "4", "--bot-version", "7", "--no-support-trade", "--rule-leadership-multi"],
                   env=dict(os.environ, TI4_MCTS_CARD_SET="te"), stderr=open(f"{L}/b960-{name}.log", "a"))
    open(f"{L}/b960-{name}.done", "w").write("1"); return res
def bench_suite(k, new, prev, prev_name):
    rn, rp, rt = evaluate_960(f"ck{k}", new), evaluate_960(prev_name, prev), evaluate_960("te", st["nets"][0]["path"])
    out = {}
    for lab, (x, y) in {"ck_vs_te": (rt, rn), "ck_vs_prev": (rp, rn)}.items():
        out[lab] = json.loads(subprocess.run(["python3", f"{T}/diversity/paired_diff.py", x, y], capture_output=True, text=True).stdout)
    return out
def reshard():
    srcs = [f"{qdir(q)}/shards" for q in range(st["queue"] + 1) if os.path.isdir(f"{qdir(q)}/shards")] + [f"{D}/eval-rot/ck{j}/shards" for j in range(1, st["ck"] + 1) if os.path.isdir(f"{D}/eval-rot/ck{j}/shards")]
    run([PY, f"{T}/diversity/reshard_div.py", "--src", *srcs, "--train", f"{D}/data/div-train", "--held", f"{D}/data/div-held", "--done", f"{D}/data/div-done.json", "--workers", "2"], f"{L}/reshard.log")
def count_records(dirs):
    code = "import sys\nsys.path.insert(0,'%s')\nfrom ti4mcts.data import Shard\nfrom ti4mcts.stream import find_shards\nprint(sum(len(Shard(p)) for p in find_shards(sys.argv[1:])))" % T
    return int(subprocess.run([PY, "-c", code, *dirs], capture_output=True, text=True).stdout.strip() or 0)
def train(k, init):
    R = "/root/deploytmp/te-redo"; F = "/root/deploytmp/features-v3"; out = f"{D}/nets/ck{k}"
    nd = count_records([f"{D}/data/div-train"]); old = sum(count_records([x]) for x in (f"{R}/data/te-train", f"{F}/data/gen-a-train", f"{R}/data/genb-train"))
    ratio = 3 * (nd + old) / max(nd, 1)
    open(f"{D}/nets/ck{k}.mix", "w").write(f"div records {nd}, old (te redo + gen-a + gen-b) {old}, ratio {ratio:.3f} (3 passes over every record)\n")
    cmd = [PY, "-m", "ti4mcts.selfplay_train", "--init", init, "--selfplay", f"{F}/data/gen-a-train", f"{R}/data/genb-train", f"{R}/data/te-train", f"{D}/data/div-train",
           "--held-selfplay", f"{D}/data/div-held", f"{R}/data/te-held", f"{F}/data/gen-a-held", f"{R}/data/genb-held", "--imitation", f"{F}/data/v7-train", "--held-imitation", f"{F}/data/v7-held",
           "--out", out, "--samples", "1000000000", "--ratio", str(ratio), "--lr", "3e-4", "--threads", "3", "--imit-search-frac", "0.10", "--imit-keep-frac", "0.05",
           "--im-held-records", "0", "--im-held-shards", "2", "--seed", "0", "--ckpt-minutes", "12", "--resume"]
    if os.path.exists(f"{out}/weights.t4w") and os.path.exists(f"{out}/train.json"): return f"{out}/weights.t4w"
    subprocess.run(cmd, cwd=T, stdout=open(f"{D}/nets/ck{k}.log", "a"), stderr=subprocess.STDOUT, env=dict(os.environ, OMP_NUM_THREADS="3", PYTHONUNBUFFERED="1"))
    return f"{out}/weights.t4w"
os.makedirs(f"{D}/nets", exist_ok=True)
make_queue(st["queue"]); save()
base_eval_done = False
while True:
    if past_deadline(): log("deadline"); stop_gen(); break
    if free_gb() < 40:
        log("DISK LOW", free_gb()); stop_gen(); open(f"{L}/DISK_LOW", "w").write(str(free_gb())); time.sleep(300); continue
    start_gen(max_w())
    n = recorded() - st["consumed"]
    if not base_eval_done and st["ck"] == 0 and not os.path.exists(f"{L}/eval-te.done"):
        start_gen(6); r = evaluate("te", st["nets"][0]["path"], st["nets"][0]["path"]); log("baseline eval te-s3", r); base_eval_done = True
        st["curve"].append({"ck": 0, "net": "te-s3", "eval": r}); save(); continue
    pending = st["ck"] > len(st["nets"]) - 1  # a checkpoint whose training did not finish (resume)
    if n < CK and not pending: time.sleep(60); continue
    if not pending:
        st["ck"] += 1; log("checkpoint", st["ck"], "games in queue", recorded())
        st["consumed"] = recorded()  # games of this queue consumed by the checkpoint
    k = st["ck"]; log("checkpoint", k, "resume" if pending else "start")
    start_gen(6)
    init = st["nets"][-1]["path"]; prev = init; new = f"{D}/nets/ck{k}/weights.t4w"
    for attempt in (1, 2):
        reshard()
        new = train(k, init)
        if os.path.exists(new): break
        log("TRAIN FAILED", k, "attempt", attempt); open(f"{L}/ALERT", "a").write(f"train ck{k} attempt {attempt} failed {datetime.datetime.utcnow()}\n")
    if not os.path.exists(new):
        log("TRAIN FAILED TWICE", k, "- ALERT file written; generation continues"); st["ck"] -= 1; save(); start_gen(max_w()); continue
    ev = evaluate(f"ck{k}", new, prev)
    evr = evaluate_rot(k, new, prev)
    prev_name = st["nets"][-1]["name"]
    big = big_suite(k, new, prev, prev_name) if k >= 3 else None
    b960 = bench_suite(k, new, prev, prev_name) if k % 2 == 0 else None  # every second checkpoint: the standard 960-seed paired bench  # from checkpoint 3: 480-game paired group (a) for the new net, the previous net, te-s3
    held = None
    try: held = json.load(open(f"{D}/nets/ck{k}/train.json")).get("before"), json.load(open(f"{D}/nets/ck{k}/train.json")).get("after")
    except Exception: pass
    st["curve"].append({"ck": k, "net": f"ck{k}", "games": st["consumed"], "queue": st["queue"], "eval": ev, "eval_rotating": evr, "big_a": big, "bench960": b960, "train": held, "mix": open(f"{D}/nets/ck{k}.mix").read().strip()})
    st["nets"].append({"name": f"ck{k}", "path": new}); st["queue"] += 1; st["consumed"] = 0
    stop_gen(); make_queue(st["queue"]); save(); log("checkpoint", k, "done", ev)
