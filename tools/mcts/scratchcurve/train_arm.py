#!/usr/bin/env python3
"""docs/MCTS_SCRATCH_LEARNING_CURVE.md: one scratch arm of the learning curve (the strong-data lane's F SCRATCH-STRONG recipe on a nested
whole-game share of the next-checkpoint snapshot's strong records).

    train_arm.py ARM [--samples N] [--threads 1]      ARM: scratch-strong-25pct | scratch-strong-50pct | scratch-strong-100pct

Recipe = F (docs/MCTS_STRONGDATA.md): random init in ck9's architecture (13-kind layout, d 48, 2+2 blocks, mean pool, 3 heads, ff 96), feature
version 5, lr 3e-4, imitation 0.30 search / 0.10 keep (v7 shards), recorded value targets, seed 0, batch 256; data = the strong records only
(acting seat searched at 256/64 by a W5-class net) of the next-checkpoint snapshot's v5 family (tools/mcts/nextcp/train_arm.py V5), of the
games whose seed hash is below the share (frac_unit game, salt 7: the 25 % games are inside the 50 % games inside all). Samples default
to 16M x share (same passes in every arm). Output /root/deploytmp/scratchcurve-target/nets/<ARM>/ (+ .cmd, .spec.json, .log); resumable.
"""
import argparse, json, os, subprocess, sys
from pathlib import Path

T = str(Path(__file__).resolve().parents[1])
O = "/root/deploytmp/scratchcurve-target"; N = "/root/deploytmp/nextcp-target"; D = "/root/deploytmp/diversity"
R = "/root/deploytmp/reach"; F = "/root/deploytmp/features-v3"; PY = "/root/mcts-venv/bin/python"
V5 = [f"{D}/data/v5all-train", f"{D}/data/v5call-train", f"{D}/data/v5dall-train", f"{N}/data/v5dsnap-train", "/root/deploytmp/u256gen/data/U-train"]
ARMS = {"scratch-strong-25pct": 0.25, "scratch-strong-50pct": 0.5, "scratch-strong-100pct": 1.0}
FRACS = (0.25, 0.5, 1.0); SALT = 7


def game_hash(seed):
    """sdselect.apply's hash with frac_unit game (decision = actor = 0), as a uniform [0, 1)."""
    import numpy as np
    s = np.asarray(seed).astype(np.uint64)
    h = (s * np.uint64(0x9E3779B97F4A7C15) + np.uint64(SALT)) >> np.uint64(11)
    return h.astype(np.float64) / float(1 << 53)


if __name__ == "__main__":
    ap = argparse.ArgumentParser()
    ap.add_argument("arm", choices=list(ARMS)); ap.add_argument("--samples", type=int); ap.add_argument("--threads", type=int, default=1)
    ap.add_argument("--out-root", default=f"{O}/nets")
    a = ap.parse_args(); frac = ARMS[a.arm]; samples = a.samples or int(round(16_000_000 * frac))
    out = f"{a.out_root}/{a.arm}"; os.makedirs(out, exist_ok=True)
    if os.path.exists(f"{out}/weights.t4w") and os.path.exists(f"{out}/train.json"):
        print("done already:", out); sys.exit(0)
    rule = {"keep": ["strong"], "policy": "all", "salt": SALT}
    if frac < 1.0: rule.update(frac=frac, frac_unit="game")
    spec = f"{a.out_root}/{a.arm}.spec.json"
    json.dump({"seatmap": f"{N}/seatmap.npz", "kinds": 13, "rules": [{"prefix": d + "/", **rule} for d in V5]}, open(spec, "w"), indent=1)
    env = dict(os.environ, PYTHONUNBUFFERED="1", OMP_NUM_THREADS=str(a.threads), MKL_NUM_THREADS=str(a.threads), TI4_FEATURE_VERSION="5", TI4_SD_SELECT=spec)
    for k in ("TI4_TARGET_KINDS", "TI4_ADAPT_SEEDS", "TI4_KEEP_SEEDS"): env.pop(k, None)
    cmd = ["nice", "-n", "5", PY, "-m", "ti4mcts.selfplay_train", "--init", f"scratch:{D}/nets/ck9/weights.t4w", "--selfplay", *V5,
           "--held-selfplay", f"{R}/data/v5-held", "--imitation", f"{F}/data/v7-train", "--held-imitation", f"{F}/data/v7-held", "--out", out,
           "--samples", str(samples), "--ratio", "1000000000", "--new-repeat", "1", "--lr", "3e-4", "--threads", str(a.threads),
           "--imit-search-frac", "0.3", "--imit-keep-frac", "0.1", "--im-held-records", "0", "--im-held-shards", "2", "--seed", "0",
           "--ckpt-minutes", "12", "--resume"]
    open(f"{a.out_root}/{a.arm}.cmd", "w").write(" ".join(cmd) + "\n")
    print(a.arm, "share", frac, "samples", samples, flush=True)
    sys.exit(subprocess.run(cmd, cwd=T, stdout=open(f"{a.out_root}/{a.arm}.log", "a"), stderr=subprocess.STDOUT, env=env).returncode)
