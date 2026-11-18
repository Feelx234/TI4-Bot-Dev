#!/usr/bin/env python3
"""docs/MCTS_U256GEN.md, stage T: one arm of the u256 generation test.

    train_u256.py prep            reshard arm U (u256gen/shards) and arm C (the picked v5b games, control_ids.txt) into u256gen/data/{U,C}-train
    train_u256.py U|C [--threads 3]

Recipe = train_reach.py W (the loop's train step) with the arm's games as the newest generation: warm start W5f, feature version 5,
base data the old v3 generations (gen-a, genb, te, div; zero-filled reach columns, visited once per pass), the arm's records visited
`repeat` times per pass with repeat = min(10, round(0.3 / 0.7 x old / new)) (v5 share 0.3 as the loop), 4,000,000 samples, lr 3e-4,
imitation 0.10 search / 0.05 keep (v7 imitation shards), the recorded TD(0.95) value targets, seed 0, the loop's held-out sets.
TI4_ADAPT_SEEDS: arm C masks the minor-kind policy loss of its adaptive-half games exactly as the loop does (control_adaptive_seeds.txt);
arm U has no adaptive game (every 64/16 seat ran uniform 256/64), so nothing is masked. Both arms use the SAME repeat (the U count's).
Output: /root/deploytmp/u256gen/nets/<ARM>/ (weights.t4w, train.json), .mix, .log. Resumable (--resume, checkpoint every 12 minutes)."""
import json, os, subprocess, sys
from pathlib import Path
T = str(Path(__file__).resolve().parents[1])
U = "/root/deploytmp/u256gen"; D = "/root/deploytmp/diversity"; R = "/root/deploytmp/reach"; TE = "/root/deploytmp/te-redo"; F = "/root/deploytmp/features-v3"
PY = "/root/mcts-venv/bin/python"; W5F = f"{R}/nets/reach-w5f/weights.t4w"
OLD = [f"{F}/data/gen-a-train", f"{TE}/data/genb-train", f"{TE}/data/te-train", f"{D}/data/div-train"]


def count(dirs):
    code = "import sys\nsys.path.insert(0,%r)\nfrom ti4mcts.data import Shard\nfrom ti4mcts.stream import find_shards\nprint(sum(len(Shard(p)) for p in find_shards(sys.argv[1:])))" % T
    return int(subprocess.run([PY, "-c", code, *dirs], capture_output=True, text=True, env=dict(os.environ, TI4_FEATURE_VERSION="5")).stdout.strip() or 0)


def reshard(src, arm):
    subprocess.run([PY, f"{T}/reach/reshard_v5.py", "--src", src, "--train", f"{U}/data/{arm}-train", "--held", f"{U}/data/{arm}-held", "--done", f"{U}/data/{arm}-done.json",
                    "--workers", "2"], check=True, stdout=open(f"{U}/data/reshard.log", "a"), stderr=subprocess.STDOUT)


def prep():
    os.makedirs(f"{U}/data", exist_ok=True)
    src = f"{U}/control_src"; os.makedirs(src, exist_ok=True)
    seeds = {int(x) for x in open(f"{U}/control_seeds.txt").read().split()}
    found = set()
    for name in os.listdir(f"{D}/v5b/shards"):
        s = int(name[1:].split("-")[0])
        if s in seeds and s not in found:
            found.add(s)
            if not os.path.exists(f"{src}/{name}"): os.symlink(f"{D}/v5b/shards/{name}", f"{src}/{name}")
    print("control games with a shard:", len(found), "of", len(seeds))
    reshard(src, "C"); reshard(f"{U}/shards", "U")
    cache = json.load(open(f"{R}/data/counts.json"))
    old = sum(cache[d] for d in OLD); nu, nc = count([f"{U}/data/U-train"]), count([f"{U}/data/C-train"])
    repeat = min(10, max(1, round(0.3 / 0.7 * old / max(nu, 1))))
    json.dump({"old": old, "U_records": nu, "C_records": nc, "repeat": repeat}, open(f"{U}/data/counts.json", "w"), indent=1)
    open(f"{U}/data/U_adaptive_seeds.txt", "w").write("")
    print(open(f"{U}/data/counts.json").read())


def train(arm, threads):
    c = json.load(open(f"{U}/data/counts.json")); out = f"{U}/nets/{arm}"; os.makedirs(out, exist_ok=True)
    if os.path.exists(f"{out}/weights.t4w") and os.path.exists(f"{out}/train.json"):
        print("done already:", out); return 0
    new = c[f"{arm}_records"]; rep = c["repeat"]
    open(f"{U}/nets/{arm}.mix", "w").write(f"arm {arm}, warm start W5f, feature version 5, old v3 records {c['old']} (x1), arm records {new} x{rep} per pass "
                                          f"(share about {rep * new / (c['old'] + rep * new):.2f}), samples 4000000, lr 3e-4, imitation (0.1, 0.05)\n")
    adapt = f"{U}/control_adaptive_seeds.txt" if arm == "C" else f"{U}/data/U_adaptive_seeds.txt"
    env = dict(os.environ, PYTHONUNBUFFERED="1", OMP_NUM_THREADS=str(threads), TI4_FEATURE_VERSION="5", TI4_ADAPT_SEEDS=adapt)
    cmd = ["nice", "-n", "10", PY, "-m", "ti4mcts.selfplay_train", "--init", W5F, "--selfplay", *OLD, f"{U}/data/{arm}-train",
           "--held-selfplay", f"{R}/data/v5-held", f"{D}/data/div-held", f"{TE}/data/te-held", f"{F}/data/gen-a-held", f"{TE}/data/genb-held",
           "--imitation", f"{F}/data/v7-train", "--held-imitation", f"{F}/data/v7-held", "--out", out, "--samples", "4000000", "--ratio", "1000000000",
           "--new-repeat", str(rep), "--lr", "3e-4", "--threads", str(threads), "--imit-search-frac", "0.1", "--imit-keep-frac", "0.05",
           "--im-held-records", "0", "--im-held-shards", "2", "--seed", "0", "--ckpt-minutes", "12", "--resume"]
    print(open(f"{U}/nets/{arm}.mix").read().strip(), flush=True)
    return subprocess.run(cmd, cwd=T, stdout=open(f"{U}/nets/{arm}.log", "a"), stderr=subprocess.STDOUT, env=env).returncode


if __name__ == "__main__":
    if sys.argv[1] == "prep": prep()
    else: sys.exit(train(sys.argv[1], int(sys.argv[sys.argv.index("--threads") + 1]) if "--threads" in sys.argv else 3))
