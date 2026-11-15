#!/usr/bin/env python3
"""One command per recipe of the reach nets (docs/MCTS_REACH_FEATURES.md, section 7).

  train_reach.py W NAME   warm start from ck9: zero-initialised new input weights, ALL data (old v3 shards zero-filled with reach_present = 0, plus the v5 shards
                          sliced to the net's feature version), the v5 records visited more often per pass (--v5-share of the samples)
  train_reach.py S NAME   from scratch (random init, ck9's architecture), same data, more samples, the imitation mix of scratchA
  train_reach.py C NAME   control: warm start from ck9 on the v3 VIEW of the same shards (no reach columns)

Options: --version 4|5 (the net's feature version; v5 shards are sliced to it), --samples N, --v5-share F, --threads 3, --init WEIGHTS.
Resumable (checkpoint every 12 minutes, `--resume`): re-running the same command continues. Output: /root/deploytmp/reach/nets/NAME(.log, .mix).
"""
import argparse, json, os, subprocess, sys
from pathlib import Path

T = str(Path(__file__).resolve().parents[1])
D = "/root/deploytmp/diversity"; R = "/root/deploytmp/reach"; TE = "/root/deploytmp/te-redo"; F = "/root/deploytmp/features-v3"
PY = "/root/mcts-venv/bin/python"
ap = argparse.ArgumentParser()
ap.add_argument("mode", choices=["W", "S", "C"]); ap.add_argument("name")
ap.add_argument("--version", type=int, default=4); ap.add_argument("--samples", type=int, default=None); ap.add_argument("--v5-share", type=float, default=0.3)
ap.add_argument("--threads", type=int, default=3); ap.add_argument("--init", default=f"{D}/nets/ck9/weights.t4w"); ap.add_argument("--lr", type=float, default=3e-4)
ap.add_argument("--max-repeat", type=int, default=10, help="cap of the v5 visits per pass (few games: no overfitting of a handful of records)")
ap.add_argument("--train-dir", default=None, help="v5 training shards to use instead of the whole v5-train (e.g. the snapshot a earlier run saw)")
ap.add_argument("--src", default=f"{D}/v5/shards")
ap.add_argument("--extra-train", nargs="*", default=[], help="more training shard dirs (the 21-kind layout dirs: needs TI4_TARGET_KINDS=21 in the environment, old dirs are padded by the loader)")
ap.add_argument("--extra-held", nargs="*", default=[], help="more held-out shard dirs")
a = ap.parse_args()
version = 3 if a.mode == "C" else a.version
out = f"{R}/nets/{a.name}"; os.makedirs(out, exist_ok=True); os.makedirs(f"{R}/data", exist_ok=True)
env = dict(os.environ, PYTHONUNBUFFERED="1", OMP_NUM_THREADS=str(a.threads), TI4_FEATURE_VERSION=str(version))

# 1. the v5 games: held-out = seed % 20 == 19, whole games, incremental
import fcntl
lock = open(f"{R}/data/reshard.lock", "w"); fcntl.flock(lock, fcntl.LOCK_EX)   # two recipes started together must not reshard at once
subprocess.run([PY, f"{T}/reach/reshard_v5.py", "--src", a.src, "--train", f"{R}/data/v5-train", "--held", f"{R}/data/v5-held", "--done", f"{R}/data/v5-done.json", "--workers", "2"],
               stdout=open(f"{R}/data/reshard.log", "a"), stderr=subprocess.STDOUT, check=True)
fcntl.flock(lock, fcntl.LOCK_UN)

def count(dirs):
    code = "import sys\nsys.path.insert(0,%r)\nfrom ti4mcts.data import Shard\nfrom ti4mcts.stream import find_shards\nprint(sum(len(Shard(p)) for p in find_shards(sys.argv[1:])))" % T
    return int(subprocess.run([PY, "-c", code, *dirs], capture_output=True, text=True).stdout.strip() or 0)

# 2. counts (the old v3 data is fixed: cached)
cache_f = f"{R}/data/counts.json"; cache = json.load(open(cache_f)) if os.path.exists(cache_f) else {}
old_dirs = [f"{F}/data/gen-a-train", f"{TE}/data/genb-train", f"{TE}/data/te-train", f"{D}/data/div-train"]
for d in old_dirs:
    if d not in cache: cache[d] = count([d])
json.dump(cache, open(cache_f, "w"))
old = sum(cache.values()); TR = a.train_dir or f"{R}/data/v5-train"
new = count([TR])
share = a.v5_share
repeat = min(a.max_repeat, max(1, round(share / (1 - share) * old / max(new, 1))))
samples = a.samples or (4_000_000 if a.mode in ("W", "C") else 16_000_000)
frac = (0.30, 0.10) if a.mode == "S" else (0.10, 0.05)   # imitation search / keep shares: scratchA's for the scratch net, the loop's otherwise
open(f"{R}/nets/{a.name}.mix", "w").write(f"mode {a.mode}, net feature version {version}, old v3 records {old}, v5 records {new}, v5 shards repeated x{repeat} per pass "
                                           f"(share about {repeat * new / (old + repeat * new):.2f}), samples {samples}, imitation {frac}\n")
init = f"scratch:{a.init}" if a.mode == "S" else a.init
cmd = ["nice", "-n", "5", PY, "-m", "ti4mcts.selfplay_train", "--init", init, "--selfplay", *old_dirs, TR, *a.extra_train,
       "--held-selfplay", f"{R}/data/v5-held", *a.extra_held, f"{D}/data/div-held", f"{TE}/data/te-held", f"{F}/data/gen-a-held", f"{TE}/data/genb-held",
       "--imitation", f"{F}/data/v7-train", "--held-imitation", f"{F}/data/v7-held", "--out", out, "--samples", str(samples), "--ratio", "1000000000",
       "--new-repeat", str(repeat), "--lr", str(a.lr), "--threads", str(a.threads), "--imit-search-frac", str(frac[0]), "--imit-keep-frac", str(frac[1]),
       "--im-held-records", "0", "--im-held-shards", "2", "--seed", "0", "--ckpt-minutes", "12", "--resume"]
if os.path.exists(f"{out}/weights.t4w") and os.path.exists(f"{out}/train.json"):
    print("done already:", f"{out}/weights.t4w"); sys.exit(0)
print(open(f"{R}/nets/{a.name}.mix").read().strip(), flush=True)
sys.exit(subprocess.run(cmd, cwd=T, stdout=open(f"{R}/nets/{a.name}.log", "a"), stderr=subprocess.STDOUT, env=env).returncode)
