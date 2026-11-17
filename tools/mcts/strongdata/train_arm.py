#!/usr/bin/env python3
"""docs/MCTS_STRONGDATA.md: one training arm of the strong-data ablation (D1 of docs/STUDY_BOTTLENECK.md) and the scratch arms.

    train_arm.py ARM [--threads 4] [--samples N]

Warm arms (init W5f, the W recipe of train_reach.py: 4,000,000 samples, lr 3e-4, imitation 0.10 search / 0.05 keep on the v7 shards, recorded
TD(0.95) value targets, seed 0, 13-kind layout = W5f's; 21/22-kind records are narrowed, records of the 9 new kinds dropped):
  A  STRONG-ONLY   v5-family records of strong teachers only (W5-class net at 256/64 incl. the kb=@256/64 kinds), no v3 pool
  B  NO-V3         every v5-family record (all budgets, all teachers), no v3 pool
  C  POLICY-STRONG v3 pool + every v5-family record; policy loss only on strong records (others: value only)
  D  CONTROL       v3 pool + a random v5-family subset of the strong set's size (x2 per pass: v5 share about 0.26, the W5f recipe's 0.3)
  E  W5F-AGAIN     the W5f recipe itself again (init ck9, v3 pool + v5f-train x2), seed 1: retrain noise
Scratch arms (train_reach.py S recipe: random init in ck9's architecture, 13-kind, imitation 0.30 / 0.10, lr 3e-4):
  F  SCRATCH-STRONG   the strong set of A
  G  SCRATCH-MIXED    the random v5-family subset of D (no v3)
Output /root/deploytmp/strongdata-target/nets/<ARM>/ (weights.t4w, train.json), .log, .spec.json. Resumable (--resume, 12-minute checkpoints).
"""
import argparse, json, os, subprocess, sys
from pathlib import Path

T = str(Path(__file__).resolve().parents[1])
O = "/root/deploytmp/strongdata-target"; D = "/root/deploytmp/diversity"; R = "/root/deploytmp/reach"; TE = "/root/deploytmp/te-redo"; F = "/root/deploytmp/features-v3"
PY = "/root/mcts-venv/bin/python"; W5F = f"{R}/nets/reach-w5f/weights.t4w"; CK9 = f"{D}/nets/ck9/weights.t4w"
OLD = [f"{F}/data/gen-a-train", f"{TE}/data/genb-train", f"{TE}/data/te-train", f"{D}/data/div-train"]
V5 = [f"{D}/data/v5all-train", f"{D}/data/v5call-train", f"{D}/data/v5dall-train", f"{O}/data/v5dnew-train", "/root/deploytmp/u256gen/data/U-train"]
HELD = [f"{R}/data/v5-held"]   # the reach v5 held games only (the v3 held sets cost 10+ minutes per report on the crowded box; the arms are read with held_eval.py)
STRONG_TRAIN = 824781; ALL_TRAIN = 4990470          # counts.json (13-kind records with a policy target, train dirs)
SUBSET = round(STRONG_TRAIN / ALL_TRAIN, 4)


def rules(keep, policy="all", frac=1.0, v3_policy=None):
    r = [{"prefix": d + "/", "keep": keep, "policy": policy, "frac": frac, "salt": 7} for d in V5]
    if v3_policy is not None:
        r += [{"prefix": d + "/", "keep": "all", "policy": v3_policy} for d in OLD]
    return r


ARMS = {
    "A": dict(init=W5F, sp=V5, rules=rules(["strong"])),
    "B": dict(init=W5F, sp=V5, rules=rules("all")),
    "C": dict(init=W5F, sp=OLD + V5, rules=rules("all", policy=["strong"], v3_policy=[])),
    "D": dict(init=W5F, sp=OLD + V5 + V5, rules=rules("all", frac=SUBSET)),
    "E": dict(init=CK9, sp=OLD + [f"{R}/data/v5f-train"] * 2, rules=[], seed=1),
    "F": dict(init=f"scratch:{CK9}", sp=V5, rules=rules(["strong"]), scratch=True),
    "G": dict(init=f"scratch:{CK9}", sp=V5, rules=rules("all", frac=SUBSET), scratch=True),
}

ap = argparse.ArgumentParser()
ap.add_argument("arm", choices=sorted(ARMS)); ap.add_argument("--threads", type=int, default=4); ap.add_argument("--samples", type=int, default=None)
a = ap.parse_args()
cfg = ARMS[a.arm]; out = f"{O}/nets/{a.arm}"; os.makedirs(out, exist_ok=True)
if os.path.exists(f"{out}/weights.t4w") and os.path.exists(f"{out}/train.json"):
    print("done already:", out); sys.exit(0)
spec = {"seatmap": f"{O}/seatmap.npz", "kinds": 13, "rules": cfg["rules"]}
json.dump(spec, open(f"{O}/nets/{a.arm}.spec.json", "w"), indent=1)
samples = a.samples or (16_000_000 if cfg.get("scratch") else 4_000_000)
frac = (0.30, 0.10) if cfg.get("scratch") else (0.10, 0.05)
env = dict(os.environ, PYTHONUNBUFFERED="1", OMP_NUM_THREADS=str(a.threads), TI4_FEATURE_VERSION="5", TI4_SD_SELECT=f"{O}/nets/{a.arm}.spec.json")
env.pop("TI4_TARGET_KINDS", None); env.pop("TI4_ADAPT_SEEDS", None)
cmd = ["nice", "-n", "10", PY, "-m", "ti4mcts.selfplay_train", "--init", cfg["init"], "--selfplay", *cfg["sp"],
       "--held-selfplay", *HELD, "--imitation", f"{F}/data/v7-train", "--held-imitation", f"{F}/data/v7-held", "--out", out, "--samples", str(samples), "--ratio", "1000000000",
       "--new-repeat", "1", "--lr", "3e-4", "--threads", str(a.threads), "--imit-search-frac", str(frac[0]), "--imit-keep-frac", str(frac[1]),
       "--im-held-records", "0", "--im-held-shards", "2", "--seed", str(cfg.get("seed", 0)), "--ckpt-minutes", "12", "--resume"]
open(f"{O}/nets/{a.arm}.cmd", "w").write(" ".join(cmd) + "\n")
print(a.arm, "samples", samples, "subset frac", SUBSET, flush=True)
sys.exit(subprocess.run(cmd, cwd=T, stdout=open(f"{O}/nets/{a.arm}.log", "a"), stderr=subprocess.STDOUT, env=env).returncode)
