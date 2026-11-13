#!/usr/bin/env python3
"""From-scratch arm `scratchA` (docs/MCTS_DIVERSITY.md): random init (te-s3's architecture) -> joint training on ALL data with the imitation mix in the
same run -> fixed suite a-d + paired 480-game group (a) with ck2 and te-s3.  usage: arm.py NAME PASSES [IMIT_SEARCH IMIT_KEEP]"""
import json, os, subprocess, sys
D = "/root/deploytmp/diversity"; L = f"{D}/loop"; T = "/root/TI4-Bot-Dev/.claude/worktrees/diversity-1/tools/mcts"
R = "/root/deploytmp/te-redo"; F = "/root/deploytmp/features-v3"; PY = "/root/mcts-venv/bin/python"; BIN = f"{D}/bin/mcts_tables"
name, passes = sys.argv[1], float(sys.argv[2]); isf = sys.argv[3] if len(sys.argv) > 3 else "0.30"; ikf = sys.argv[4] if len(sys.argv) > 4 else "0.10"
out = f"{D}/nets/{name}"; os.makedirs(out, exist_ok=True)
def sh(cmd, log, **kw):
    with open(log, "a") as f: return subprocess.run(cmd, stdout=f, stderr=subprocess.STDOUT, **kw).returncode
# 1. all diversity games so far (incremental, same fixed holdout seed % 20 == 19)
sh([PY, f"{T}/diversity/reshard_div.py", "--src", *[x for x in [f"{D}/gen/shards", f"{D}/gen-q1/shards", f"{D}/gen-q2/shards"] + [f"{D}/eval-rot/ck{j}/shards" for j in (1, 2, 3)] if os.path.isdir(x)],
    "--train", f"{D}/data/div-train", "--held", f"{D}/data/div-held", "--done", f"{D}/data/div-done.json", "--workers", "2"], f"{out}/prep.log")
# 2. random init with te-s3's config
code = f"""
import sys, json, torch
sys.path.insert(0, '{T}')
from ti4mcts.export import read_weights, write_weights
from ti4mcts.model import Net, Config
from ti4mcts.data import Shard
from ti4mcts.stream import find_shards
hdr, _ = read_weights('{R}/nets/te-s3/weights.t4w')
cfg = Config(**hdr['config'])
sch = Shard(find_shards(['{D}/data/div-train'])[0]).schema
torch.manual_seed(0)
net = Net(sch, cfg)
write_weights(net, '{out}/init.t4w')
print(json.dumps(hdr['config']), sum(p.numel() for p in net.parameters()))
"""
sh([PY, "-c", code], f"{out}/prep.log")
def count(dirs):
    c = "import sys\nsys.path.insert(0,'%s')\nfrom ti4mcts.data import Shard\nfrom ti4mcts.stream import find_shards\nprint(sum(len(Shard(p)) for p in find_shards(sys.argv[1:])))" % T
    return int(subprocess.run([PY, "-c", c, *dirs], capture_output=True, text=True).stdout.strip() or 0)
nd = count([f"{D}/data/div-train"]); old = sum(count([x]) for x in (f"{R}/data/te-train", f"{F}/data/gen-a-train", f"{R}/data/genb-train"))
ratio = passes * (nd + old) / nd
open(f"{out}.mix", "w").write(f"div records {nd}, old {old}, ratio {ratio:.3f} ({passes} passes over every record), imitation search/keep {isf}/{ikf}\n")
if not os.path.exists(f"{out}/weights.t4w"):
    sh([PY, "-m", "ti4mcts.selfplay_train", "--init", f"{out}/init.t4w", "--selfplay", f"{F}/data/gen-a-train", f"{R}/data/genb-train", f"{R}/data/te-train", f"{D}/data/div-train",
        "--held-selfplay", f"{D}/data/div-held", f"{R}/data/te-held", f"{F}/data/gen-a-held", f"{R}/data/genb-held", "--imitation", f"{F}/data/v7-train", "--held-imitation", f"{F}/data/v7-held",
        "--out", out, "--samples", "1000000000", "--ratio", str(ratio), "--lr", "3e-4", "--threads", "3", "--imit-search-frac", isf, "--imit-keep-frac", ikf,
        "--im-held-records", "0", "--im-held-shards", "2", "--seed", "0", "--ckpt-minutes", "12", "--resume"], f"{D}/nets/{name}.log", cwd=T, env=dict(os.environ, OMP_NUM_THREADS="3", PYTHONUNBUFFERED="1"))
net = f"{out}/weights.t4w"
if not os.path.exists(net): print("TRAIN FAILED"); sys.exit(1)
# 3. fixed suite a-d (vs te-s3 as the head-to-head opponent) + paired group (a): scratchA, ck2, te-s3
tb = f"{L}/eval-{name}.tables.jsonl"; res = f"{L}/eval-{name}.jsonl"
subprocess.run(["python3", f"{T}/diversity/make_eval.py", tb, net], check=True)
sh(["nice", "-n", "5", BIN, "--tables", tb, "--out", res, "--workers", "3", "--bot-version", "7", "--no-support-trade", "--rule-leadership-multi"], f"{L}/eval-{name}.log", env=dict(os.environ, TI4_MCTS_CARD_SET="te"))
summ = subprocess.run(["python3", f"{T}/diversity/eval_summary.py", res], capture_output=True, text=True).stdout.strip()
def big(n, path):
    r = f"{L}/big-{n}.jsonl"
    if os.path.exists(f"{L}/big-{n}.done"): return r
    rows = []
    for i in range(480):
        p = i % 4; seats = ["rule"] * 4; seats[p] = f"mcts:net={path},sims=64/16,m=8,gumbel=0,lead=product"
        rows.append({"id": f"big-{n}-{i}", "seed": 6100000 + i, "place": p, "seats": seats, "players": ["x"] * 4, "group": "a", "mine": [p]})
    t = f"{L}/big-{n}.tables.jsonl"; open(t, "w").writelines(json.dumps(x) + "\n" for x in rows)
    sh(["nice", "-n", "5", BIN, "--tables", t, "--out", r, "--workers", "3", "--bot-version", "7", "--no-support-trade", "--rule-leadership-multi"], f"{L}/big-{n}.log", env=dict(os.environ, TI4_MCTS_CARD_SET="te"))
    open(f"{L}/big-{n}.done", "w").write("1"); return r
rs, r2, rt = big(name, net), big("ck2", f"{D}/nets/ck2/weights.t4w"), big("te", f"{R}/nets/te-s3/weights.t4w")
pd = lambda a, b: json.loads(subprocess.run(["python3", f"{T}/diversity/paired_diff.py", a, b], capture_output=True, text=True).stdout)
final = {"name": name, "mix": open(f"{out}.mix").read().strip(), "fixed": json.loads(summ), "paired_a": {f"{name}_vs_te": pd(rt, rs), f"{name}_vs_ck2": pd(r2, rs), "ck2_vs_te": pd(rt, r2)}}
json.dump(final, open(f"{L}/arm-{name}.json", "w"), indent=1); print(json.dumps(final))
