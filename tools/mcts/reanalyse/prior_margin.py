#!/usr/bin/env python3
"""prior_margin.py OUT.tsv NET.t4w DIR [REF_DIR]: per row with a policy target (has_pi, tree kind >= 0) of the resharded dir DIR: seed, decision,
tree kind, the net's raw prior margin (top-1 minus top-2 mass over the searched candidates) and, when REF_DIR (same rows, e.g. the 4-search
averaged held set) is given, the margin of its target and whether the two targets' argmaxes agree (rows with rl > 0 only). The cheap selector of docs/MCTS_REANALYSE3.md: rows whose prior
margin is small are the ones re-searched N times. Run with TI4_FEATURE_VERSION=5 (the recipe's python, TI4_PY as held_eval.py)."""
import gzip, os, sys
sys.path.insert(0, os.environ.get("TI4_PY", "/root/deploytmp/reanalyse/py"))
import numpy as np, torch
torch.set_num_threads(int(os.environ.get("THREADS", "2")))
from ti4mcts import data
from ti4mcts.export import load_net
from ti4mcts.model import masked_logits
from ti4mcts.selfplay_train import batch_of, load_sp
from ti4mcts.stream import find_shards

out, netp, d = sys.argv[1], sys.argv[2], sys.argv[3]
ref = sys.argv[4] if len(sys.argv) > 4 else None
data.set_target_version(int(os.environ.get("TI4_FEATURE_VERSION", "5")))
paths = find_shards([d])
rpaths = find_shards([ref]) if ref else [None] * len(paths)
net = None


def margin(p):
    s = torch.sort(p, -1, descending=True).values
    return (s[:, 0] - s[:, 1]).tolist()


with open(out, "w") as f, torch.no_grad():
    for p, rp in zip(paths, rpaths):
        s = load_sp(p, 40.0)
        if net is None:
            net = load_net(netp, data.target_schema(s.schema)).eval()
        r = load_sp(rp, 40.0) if rp else None
        rl = np.load(gzip.open(os.path.join(rp, "rl.npy.gz"))) if rp else None
        seed, dec = s.meta("seed"), s.meta("decision")
        for lo in range(0, len(s), 512):
            idx = np.arange(lo, min(len(s), lo + 512))
            b = batch_of(s, idx, 1.0)
            ok = b["opt_valid"] & b["opt_mask"]
            pr = torch.softmax(masked_logits(net(b), b).masked_fill(~ok, -1e9), -1)
            pm = margin(pr)
            rpi = batch_of(r, idx, 1.0)["pi"] if r is not None else None
            rm = margin(rpi) if r is not None else [None] * len(idx)
            ag = (rpi.argmax(-1) == b["pi"].argmax(-1)).tolist() if r is not None else [None] * len(idx)
            for j, i in enumerate(idx):
                if not bool(b["has_pi"][j]) or int(b["tree_kind"][j]) < 0 or int(ok[j].sum()) < 2:
                    continue
                if rl is not None and rl[i] <= 0:
                    continue
                f.write(f"{int(seed[i])}\t{int(dec[i])}\t{int(b['tree_kind'][j])}\t{pm[j]:.4f}" + (f"\t{rm[j]:.4f}\t{int(ag[j])}" if r is not None else "") + "\n")
