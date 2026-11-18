#!/usr/bin/env python3
"""docs/MCTS_NEXT_CHECKPOINT.md: one training arm of the next checkpoint (warm start W5f, the data snapshot of snapshot.py).

    train_arm.py ARM [--threads 3] [--strong-extra 2]

Recipe of every arm (the W recipe of train_reach.py / train_u256.py / strongdata train_arm.py): warm start W5f, feature version 5, 13-kind
layout (21/22-kind records narrowed, the 9 new kinds dropped: TI4_SD_SELECT, ti4mcts/sdselect.py), 4,000,000 samples (15,625 steps of
256), lr 3e-4, imitation 0.10 search / 0.05 keep (v7 shards), recorded TD(0.95) value targets, seed 0.

  strong-weighted-with-v3-pool  v3 pool x1 + every v5-family record x1 + the strong records `--strong-extra` more times per pass
  strong-weighted-v5-only       every v5-family record x1 + the strong records `--strong-extra` more times per pass (no v3 pool)
  continued-training-control    v3 pool x1 + every v5-family record x1, no strong weighting (continued training on the same snapshot)

Strong = acting seat searched at 256/64 by a W5-class net (tools/mcts/strongdata/seatmap.py, record sims >= 128). The extra visits are
symlinked views (views/strong-extra-<i>/<set> -> the source dir) whose prefix rule keeps only the strong records; the source dirs keep all.
Output /root/deploytmp/nextcp-target/nets/<ARM>/ (weights.t4w, train.json), <ARM>.{log,cmd,spec.json}. Resumable (--resume, 12-min checkpoints).
"""
import argparse, json, os, subprocess, sys
from pathlib import Path

T = str(Path(__file__).resolve().parents[1])
O = "/root/deploytmp/nextcp-target"; D = "/root/deploytmp/diversity"; R = "/root/deploytmp/reach"; TE = "/root/deploytmp/te-redo"; F = "/root/deploytmp/features-v3"
PY = "/root/mcts-venv/bin/python"; W5F = f"{R}/nets/reach-w5f/weights.t4w"
OLD = [f"{F}/data/gen-a-train", f"{TE}/data/genb-train", f"{TE}/data/te-train", f"{D}/data/div-train"]
# v5 family of the snapshot; U-train last (the trainer counts the newest dir's records by loading it: keep it the small one)
V5 = [f"{D}/data/v5all-train", f"{D}/data/v5call-train", f"{D}/data/v5dall-train", f"{O}/data/v5dsnap-train",
      "/root/deploytmp/u256gen/data/U-train"]   # v5c tail: 0 records with a 13-kind policy target (counts.json), left out
HELD = [f"{R}/data/v5-held"]


def views(extra):
    out = []
    for i in range(extra):
        for d in V5:
            v = f"{O}/views/strong-extra-{i}/{Path(d).parent.name}-{Path(d).name}"
            os.makedirs(os.path.dirname(v), exist_ok=True)
            if not os.path.islink(v): os.symlink(d, v)
            out.append(v)
    return out


ap = argparse.ArgumentParser()
ap.add_argument("arm", choices=["strong-weighted-with-v3-pool", "strong-weighted-v5-only", "continued-training-control"])
ap.add_argument("--threads", type=int, default=3); ap.add_argument("--strong-extra", type=int, default=2); ap.add_argument("--samples", type=int, default=4_000_000)
a = ap.parse_args()
extra = 0 if a.arm == "continued-training-control" else a.strong_extra
vw = views(extra)
sp = (OLD if a.arm != "strong-weighted-v5-only" else []) + vw + V5
rules = [{"prefix": f"{O}/views/", "keep": ["strong"], "policy": "all"}] + [{"prefix": d + "/", "keep": "all", "policy": "all"} for d in V5]
out = f"{O}/nets/{a.arm}"; os.makedirs(out, exist_ok=True)
if os.path.exists(f"{out}/weights.t4w") and os.path.exists(f"{out}/train.json"):
    print("done already:", out); sys.exit(0)
json.dump({"seatmap": f"{O}/seatmap.npz", "kinds": 13, "rules": rules}, open(f"{O}/nets/{a.arm}.spec.json", "w"), indent=1)
env = dict(os.environ, PYTHONUNBUFFERED="1", OMP_NUM_THREADS=str(a.threads), TI4_FEATURE_VERSION="5", TI4_SD_SELECT=f"{O}/nets/{a.arm}.spec.json")
env.pop("TI4_TARGET_KINDS", None); env.pop("TI4_ADAPT_SEEDS", None); env.pop("TI4_KEEP_SEEDS", None)
cmd = ["nice", "-n", "10", PY, "-m", "ti4mcts.selfplay_train", "--init", W5F, "--selfplay", *sp,
       "--held-selfplay", *HELD, "--imitation", f"{F}/data/v7-train", "--held-imitation", f"{F}/data/v7-held", "--out", out, "--samples", str(a.samples),
       "--ratio", "1000000000", "--new-repeat", "1", "--lr", "3e-4", "--threads", str(a.threads), "--imit-search-frac", "0.1", "--imit-keep-frac", "0.05",
       "--im-held-records", "0", "--im-held-shards", "2", "--seed", "0", "--ckpt-minutes", "12", "--resume"]
open(f"{O}/nets/{a.arm}.cmd", "w").write(" ".join(cmd) + "\n")
print(a.arm, "strong extra visits", extra, "dirs", len(sp), flush=True)
sys.exit(subprocess.run(cmd, cwd=T, stdout=open(f"{O}/nets/{a.arm}.log", "a"), stderr=subprocess.STDOUT, env=env).returncode)
