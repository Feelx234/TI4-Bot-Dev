#!/usr/bin/env python3
"""held_rows.py OUT.npz DEEP_HELD ORIG_HELD NET.t4w[:NAME]...: per-row held-out numbers of each net (so paired differences have error bars):
for the rows with a reference target (rl > 0): kind, policy CE against the reference (mean of 4 searches at 4096/1024), top-1 hit, and the net's probability on the
reference argmax; for ALL rows of the held games: value CE against the TD target (the net's win head) and against the outcome. Same loaders as
tools/mcts/reanalyse/held_eval.py (run with TI4_PY = the recipe's tools/mcts copy, TI4_FEATURE_VERSION=5). Output arrays per net: <name>_ce, _hit, _pref, _vce,
plus kind (index into TREE_KINDS) and vkind (kinds of all rows)."""
import gzip, os, sys
sys.path.insert(0, os.environ.get("TI4_PY", "/root/deploytmp/reanalyse/py"))
import numpy as np, torch
torch.set_num_threads(int(os.environ.get("THREADS", "2")))
from ti4mcts import data
from ti4mcts.export import load_net
from ti4mcts.model import masked_logits
from ti4mcts.selfplay_train import batch_of, load_sp
from ti4mcts.stream import find_shards

out_path, deep_dir, orig_dir, specs = sys.argv[1], sys.argv[2], sys.argv[3], sys.argv[4:]
data.set_target_version(int(os.environ.get("TI4_FEATURE_VERSION", "5")))
paths = find_shards([deep_dir])
deep = [load_sp(p, 40.0) for p in paths]
rl = [np.load(gzip.open(os.path.join(p, "rl.npy.gz"))) for p in paths]
res = {}
for spec in specs:
    path, name = spec.split(":", 1)
    net = load_net(path, data.target_schema(deep[0].schema)).eval()
    ce, hit, pref, kind, vce, vkind, vout = [], [], [], [], [], [], []
    with torch.no_grad():
        for sd, r in zip(deep, rl):
            for lo in range(0, len(sd), 512):
                idx = np.arange(lo, min(len(sd), lo + 512))
                b = batch_of(sd, idx, 1.0)
                o = net(b)
                logp = torch.log_softmax(masked_logits(o, b), -1)
                ok = b["opt_valid"] & b["opt_mask"]
                lp = logp.masked_fill(~ok, 0.0)
                c = -(b["pi"] * lp).sum(-1)
                am = b["pi"].argmax(-1)
                h = logp.argmax(-1) == am
                pr = logp.gather(-1, am[:, None])[:, 0].exp()
                sel = (torch.as_tensor(r[idx] > 0) & b["has_pi"]).tolist()
                tk = b["tree_kind"].tolist()
                for i, s in enumerate(sel):
                    if s:
                        ce.append(float(c[i])); hit.append(float(h[i])); pref.append(float(pr[i])); kind.append(tk[i])
                lw = torch.log_softmax(o["win"], -1)
                vce += (-(b["z"] * lw).sum(-1)).tolist()
                vkind += tk
    res[name + "_ce"] = np.array(ce); res[name + "_hit"] = np.array(hit); res[name + "_pref"] = np.array(pref); res[name + "_vce"] = np.array(vce)
    res["kind"] = np.array(kind); res["vkind"] = np.array(vkind)
    print(name, len(ce), float(np.mean(ce)), float(np.mean(hit)), float(np.mean(vce)), flush=True)
np.savez(out_path, **res)
