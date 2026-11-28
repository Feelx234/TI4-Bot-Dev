#!/usr/bin/env python3
"""docs/MCTS_STRONGDATA.md step 3a: held-out policy / value of nets against deep references, by decision kind.

    held_eval.py OUT.json NAME=WEIGHTS.t4w ...   [--threads 2]

Sets (all 13-kind views, games never trained on: seed % 20 == 19):
  ref4    /root/deploytmp/reanalyse/relabel/held4: 79 held v5 games, rows relabelled by 4 W5f searches at 256/64 (averaged policy; rows with rl > 0)
  strong  the strong-teacher records (W5-class net at 256/64, one search) of the held v5d games (v5dall-held + the v5dnew held groups),
          mostly ck10-k22 / ck13 / W5f teachers incl. the dvu- games: a deep reference of another net family than W5f alone
  mixed   every 13-kind record of the same held v5d games (all teachers / budgets): the loop's usual metric, for scale
Metrics: policy CE vs the target (natural log, no smoothing), top-1 (argmax = target argmax), value CE vs the 4-seat outcome `zo`, the
actor's win Brier and BSS (1 - Brier / Brier of the set's base rate), by tree kind for the policy.
"""
import json, os, sys
from pathlib import Path

O = "/root/deploytmp/strongdata-target"
SPEC = {"seatmap": f"{O}/seatmap.npz", "kinds": 13, "rules": [
    {"prefix": "/root/deploytmp/diversity/data/v5dall-held/", "keep": "all", "policy": "all"},
    {"prefix": f"{O}/data/v5dnew-held/", "keep": "all", "policy": "all"},
    {"prefix": "/root/deploytmp/diversity/v5d/shards/", "keep": "all", "policy": "all"}]}
SPEC_OUT = os.environ.get("HELD_SPEC_OUT", f"{O}/held-spec.json")   # docs/MCTS_SCHEDULED_TRAINING.md: per-run copy of the (fixed) spec
json.dump(SPEC, open(SPEC_OUT, "w"))
os.environ["TI4_SD_SELECT"] = SPEC_OUT; os.environ["TI4_FEATURE_VERSION"] = "5"; os.environ.pop("TI4_SD_EXCLUDE", None)
HELD_MAX = int(os.environ.get("HELD_MAX_SHARDS", "0"))   # smoke tests only: the first N shards of each set
threads = int(sys.argv[sys.argv.index("--threads") + 1]) if "--threads" in sys.argv else 2
os.environ["OMP_NUM_THREADS"] = str(threads)
sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import numpy as np, torch
torch.set_num_threads(threads)
from ti4mcts.data import Shard, make_batch, read_array
from ti4mcts.export import load_net
from ti4mcts.model import masked_logits
from ti4mcts.stream import TREE_KINDS, find_shards


def sets():
    ref4 = []
    for p in find_shards(["/root/deploytmp/reanalyse/relabel/held4"]):
        s = Shard(p); rl = read_array(p / "rl"); s.zo = read_array(p / "zo")
        ref4.append((s, np.flatnonzero(np.asarray(rl) > 0)))
    hp = find_shards(["/root/deploytmp/diversity/data/v5dall-held", f"{O}/data/v5dnew-held"])
    hv = [Shard(p) for p in (hp[:HELD_MAX] if HELD_MAX else hp)]
    strong, mixed = [], []
    for s in hv:
        s.zo = s.a["zo"]
        strong.append((s, np.flatnonzero(s.sd_classes == 1))); mixed.append((s, np.arange(len(s))))
    if HELD_MAX: ref4, strong, mixed = ref4[:HELD_MAX], strong[:HELD_MAX], mixed[:HELD_MAX]
    return {"ref4": ref4, "strong": strong, "mixed": mixed}


@torch.no_grad()
def evaluate(net, data, bs=512):
    net.eval()
    k = {}; tot = {"n": 0, "ce": 0.0, "top1": 0.0, "vce": 0.0, "brier": 0.0, "nv": 0, "won": 0.0}
    probs, outs = [], []
    for s, rows in data:
        for lo in range(0, len(rows), bs):
            r = np.sort(rows[lo:lo + bs])
            if not len(r): continue
            b = make_batch(s, r); out = net(b)
            logp = torch.log_softmax(masked_logits(out, b), -1)
            ok = b["opt_valid"] & b["opt_mask"]
            ce = -(b["pi"] * logp.masked_fill(~ok, 0.0)).sum(-1)
            hit = (logp.argmax(-1) == b["pi"].argmax(-1)).float()
            has = b["has_pi"]
            for ki, c, h, hp in zip(b["tree_kind"].tolist(), ce.tolist(), hit.tolist(), has.tolist()):
                if not hp: continue
                d = k.setdefault(TREE_KINDS[ki] if 0 <= ki < len(TREE_KINDS) else str(ki), [0, 0.0, 0.0])
                d[0] += 1; d[1] += c; d[2] += h
            tot["n"] += int(has.sum()); tot["ce"] += float(ce[has].sum()); tot["top1"] += float(hit[has].sum())
            zo = torch.from_numpy(np.asarray(s.zo[r], dtype=np.float32))
            lw = torch.log_softmax(out["win"], -1)
            tot["vce"] += float(-(zo * lw).sum(-1).sum()); tot["nv"] += len(r)
            probs.append(lw.exp()[:, 0].numpy()); outs.append(zo[:, 0].numpy())
    p = np.concatenate(probs) if probs else np.zeros(0); o = np.concatenate(outs) if outs else np.zeros(0)
    brier = float(np.mean((p - o) ** 2)) if len(p) else None; base = float(np.mean((o.mean() - o) ** 2)) if len(o) else None
    n = max(1, tot["n"])
    return {"records": tot["n"], "policy_ce": tot["ce"] / n, "top1": tot["top1"] / n, "value_ce": tot["vce"] / max(1, tot["nv"]), "brier": brier,
            "bss": (1 - brier / base) if base else None, "by_kind": {kk: {"n": v[0], "ce": v[1] / v[0], "top1": v[2] / v[0]} for kk, v in sorted(k.items())}}


if __name__ == "__main__":
    out = sys.argv[1]; nets = [x.split("=", 1) for x in sys.argv[2:] if "=" in x]
    res = json.load(open(out)) if os.path.exists(out) else {}
    S = sets()
    print({k: sum(len(r) for _, r in v) for k, v in S.items()}, flush=True)
    schema = S["mixed"][0][0].schema
    for name, path in nets:
        if name in res: continue
        net = load_net(path, schema)
        res[name] = {k: evaluate(net, v) for k, v in S.items()}
        print(name, {k: (round(v["policy_ce"], 4), round(v["top1"], 4), round(v["value_ce"], 4), round(v["bss"] or 0, 4)) for k, v in res[name].items()}, flush=True)
        json.dump(res, open(out, "w"), indent=1)
