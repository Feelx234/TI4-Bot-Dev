#!/usr/bin/env python3
"""docs/MCTS_SHORTGAMES.md, stage T: one arm of the short-games test.

    train_sg.py S|C1|C2 [--threads 4]

Recipe = the loop's train step (train_reach.py W) with the v3 pool DROPPED (v5-family only, no end round in v3 data): warm start W5f (13 kinds, expanded
to 22 by load_net, TI4_TARGET_KINDS=22 as loop5d), feature version 5, self-play = the v5-family training dirs (prep.TRAIN, every dir once per pass,
new-repeat 1) filtered to the arm's games (TI4_KEEP_SEEDS = data/keep-ARM.txt), 4,000,000 samples (15,625 steps of 256) for every arm, lr 3e-4,
imitation 0.10 search / 0.05 keep (v7 rule-bot imitation shards, the same for every arm), recorded TD(0.95) value targets, seed 0, adaptive-half
minor-kind policy masked (TI4_ADAPT_SEEDS). Held-out report at the end on the v5d held games (the full split evaluation is held_split.py).
Output: /root/deploytmp/shortgames-target/nets/<ARM>/ (weights.t4w, train.json), <ARM>.log. Resumable (--resume, checkpoint every 12 minutes)."""
import os, subprocess, sys
from pathlib import Path
sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from shortgames.prep import O, TRAIN, D
T = str(Path(__file__).resolve().parents[1]); PY = "/root/mcts-venv/bin/python"
F = "/root/deploytmp/features-v3"; W5F = "/root/deploytmp/reach/nets/reach-w5f/weights.t4w"


def train(arm, threads):
    out = f"{O}/nets/{arm}"; os.makedirs(out, exist_ok=True)
    if os.path.exists(f"{out}/weights.t4w") and os.path.exists(f"{out}/train.json"):
        print("done already:", out); return 0
    env = dict(os.environ, PYTHONUNBUFFERED="1", OMP_NUM_THREADS=str(threads), TI4_FEATURE_VERSION="5", TI4_TARGET_KINDS="22",
               TI4_ADAPT_SEEDS=f"{O}/data/adaptive_seeds.txt", TI4_KEEP_SEEDS=f"{O}/data/keep-{arm}.txt")
    cmd = ["nice", "-n", "10", PY, "-m", "ti4mcts.selfplay_train", "--init", W5F, "--selfplay", *TRAIN,
           "--held-selfplay", f"{D}/data/v5dall-held", f"{O}/data/restd-held",
           "--imitation", f"{F}/data/v7-train", "--held-imitation", f"{F}/data/v7-held", "--out", out, "--samples", "4000000", "--ratio", "1000000000",
           "--new-repeat", "1", "--lr", "3e-4", "--threads", str(threads), "--imit-search-frac", "0.1", "--imit-keep-frac", "0.05",
           "--im-held-records", "0", "--im-held-shards", "1", "--seed", "0", "--ckpt-minutes", "12", "--resume"]
    return subprocess.run(cmd, cwd=T, stdout=open(f"{O}/nets/{arm}.log", "a"), stderr=subprocess.STDOUT, env=env).returncode


if __name__ == "__main__":
    sys.exit(train(sys.argv[1], int(sys.argv[sys.argv.index("--threads") + 1]) if "--threads" in sys.argv else 4))
