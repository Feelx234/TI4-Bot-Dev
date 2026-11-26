#!/usr/bin/env python3
"""held_eval.py OUT.json DEEP_HELD ORIG_HELD NET.t4w[:NAME]...: held-out policy CE / top-1 of nets per tree kind against the DEEP relabelled targets
(rows with rl > 0 of the resharded relabel dir DEEP_HELD) and against the ORIGINAL targets of the same rows (ORIG_HELD, resharded from the same seeds),
plus value CE vs the TD target (docs/MCTS_REANALYSE.md). Also the CE of the original targets themselves against the deep ones (the target gap).
Run with PYTHONPATH = the recipe's tools/mcts copy and TI4_FEATURE_VERSION=5."""
import gzip, json, os, sys
sys.path.insert(0, os.environ.get("TI4_PY", "/root/deploytmp/reanalyse/py"))
import numpy as np, torch
torch.set_num_threads(int(os.environ.get("THREADS", "2")))
from ti4mcts import data
from ti4mcts.export import load_net
from ti4mcts.model import masked_logits
from ti4mcts.selfplay_train import batch_of, load_sp
from ti4mcts.stream import TREE_KINDS, find_shards

out_path, deep_dir, orig_dir, specs = sys.argv[1], sys.argv[2], sys.argv[3], sys.argv[4:]
data.set_target_version(int(os.environ.get("TI4_FEATURE_VERSION", "5")))
deep = [load_sp(p, 40.0) for p in find_shards([deep_dir])]
orig = [load_sp(p, 40.0) for p in find_shards([orig_dir])]
assert [len(s) for s in deep] == [len(s) for s in orig], "the two held dirs must have the same rows"
rl = [np.load(gzip.open(os.path.join(p, "rl.npy.gz"))) for p in find_shards([deep_dir])]
K = len(TREE_KINDS)
res = {}


def run(net):
    acc = {t: {"ce": np.zeros(K), "hit": np.zeros(K)} for t in ("deep", "orig")}
    cnt = np.zeros(K); v = 0.0; nv = 0
    with torch.no_grad():
        for sd, so, r in zip(deep, orig, rl):
            for lo in range(0, len(sd), 512):
                idx = np.arange(lo, min(len(sd), lo + 512))
                bd, bo = batch_of(sd, idx, 1.0), batch_of(so, idx, 1.0)
                o = net(bd)
                logp = torch.log_softmax(masked_logits(o, bd), -1)
                ok = bd["opt_valid"] & bd["opt_mask"]
                sel = torch.as_tensor(r[idx] > 0) & bd["has_pi"]
                for t, b in (("deep", bd), ("orig", bo)):
                    c = -(b["pi"] * logp.masked_fill(~ok, 0.0)).sum(-1)
                    h = logp.argmax(-1) == b["pi"].argmax(-1)
                    for k, ci, hi, s in zip(bd["tree_kind"].tolist(), c.tolist(), h.tolist(), sel.tolist()):
                        if s and 0 <= k < K:
                            acc[t]["ce"][k] += ci; acc[t]["hit"][k] += hi
                if True:
                    for k, s in zip(bd["tree_kind"].tolist(), sel.tolist()):
                        if s and 0 <= k < K:
                            cnt[k] += 1
                lw = torch.log_softmax(o["win"], -1)
                v += float(-(bd["z"] * lw).sum()); nv += len(bd["z"])
    return acc, cnt, v / max(nv, 1)


# The target gap: CE of the original target against the deep one, minus the deep target's entropy (= KL(deep || orig)), and their top-1 agreement.
gap = np.zeros(K); agree = np.zeros(K); gcnt = np.zeros(K)
for sd, so, r in zip(deep, orig, rl):
    for lo in range(0, len(sd), 512):
        idx = np.arange(lo, min(len(sd), lo + 512))
        bd, bo = batch_of(sd, idx, 1.0), batch_of(so, idx, 1.0)
        pd, po = bd["pi"].double(), bo["pi"].double()
        klv = (pd * (torch.log(pd.clamp_min(1e-9)) - torch.log(po.clamp_min(1e-4)))).sum(-1)
        ag = pd.argmax(-1) == po.argmax(-1)
        for k, kv, a, s in zip(bd["tree_kind"].tolist(), klv.tolist(), ag.tolist(), (r[idx] > 0).tolist()):
            if s and 0 <= k < K:
                gap[k] += kv; agree[k] += a; gcnt[k] += 1
res["target_gap"] = {TREE_KINDS[k]: {"n": int(gcnt[k]), "kl_deep_orig": round(gap[k] / gcnt[k], 4), "top1_agree": round(agree[k] / gcnt[k], 4)} for k in range(K) if gcnt[k]}
for spec in specs:
    path, name = (spec.split(":", 1) + [None])[:2] if ":" in spec else (spec, None)
    name = name or os.path.basename(os.path.dirname(path))
    net = load_net(path, data.target_schema(deep[0].schema)).eval()
    acc, cnt, vce = run(net)
    tot = cnt.sum()
    res[name] = {"value_ce_td": round(vce, 4), "rows": int(tot),
                 "all": {t: {"policy_ce": round(acc[t]["ce"].sum() / tot, 4), "top1": round(acc[t]["hit"].sum() / tot, 4)} for t in acc},
                 "by_kind": {TREE_KINDS[k]: {"n": int(cnt[k]), **{f"{t}_ce": round(acc[t]["ce"][k] / cnt[k], 4) for t in acc}, **{f"{t}_top1": round(acc[t]["hit"][k] / cnt[k], 4) for t in acc}} for k in range(K) if cnt[k]}}
    print(name, json.dumps(res[name]["all"]), "value", res[name]["value_ce_td"], flush=True)
json.dump(res, open(out_path, "w"), indent=1)
names = [n for n in res if n != "target_gap"]
print(f"{'kind':12} {'n':>6} " + " ".join(f"{n[:22]:>22}" for n in names) + "   (deep CE / deep top1 | orig CE)")
kinds = sorted({k for n in names for k in res[n]["by_kind"]}, key=TREE_KINDS.index)
for k in kinds:
    print(f"{k:12} {res[names[0]]['by_kind'][k]['n']:6} " + " ".join(f"{res[n]['by_kind'][k]['deep_ce']:.3f}/{100 * res[n]['by_kind'][k]['deep_top1']:4.1f}|{res[n]['by_kind'][k]['orig_ce']:.3f}".rjust(22) for n in names))
print("all          " + " ".join(f"{res[n]['all']['deep']['policy_ce']:.3f}/{100 * res[n]['all']['deep']['top1']:4.1f}|{res[n]['all']['orig']['policy_ce']:.3f}".rjust(22) for n in names))
print("target gap:", json.dumps(res["target_gap"]))
