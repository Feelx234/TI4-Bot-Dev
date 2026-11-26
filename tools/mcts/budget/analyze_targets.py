#!/usr/bin/env python3
"""analyze_targets.py ROOT OUT.json REFBUDGET BUDGET... : part (a) of docs/MCTS_BUDGET_TARGETS.md.

ROOT holds one mcts_reanalyse output per (budget, repeat): ROOT/b<BUDGET>-s<SALT>/<shard dirs> (`--repeats 1 --salt SALT --rows ROWS`), same rows everywhere.
Rows are matched by (seed, decision). REFBUDGET's repeats form the reference policy / value (mean over its repeats). For every other budget b and every
kind group:
  agree_ref   single search's argmax equals the argmax of the reference mean (mean over the repeats of b)
  ref_mass    reference mass on the option a single search of b picks (1.0 = the reference's all-in choice; smooth version of agree_ref)
  self_agree  pairwise argmax agreement between the repeats of b (target noise of one search)
  tv_mean     total variation between the mean of ALL repeats of b and the reference mean (what a target averaged over the repeats would be)
  v_std       std over the repeats of the actor's root value (win share), averaged over rows
  v_bias      mean of (mean_b - mean_ref) of the actor's root value;  v_mae: mean |mean_b - mean_ref|
The reference itself gets the leave-one-out ceilings: its single searches against the mean of its other repeats (agree/mass), and its value std.
"""
import glob, gzip, itertools, json, os, sys
import numpy as np

sys.path.insert(0, "/root/deploytmp/reanalyse/py")
from ti4mcts.stream import TREE_KINDS

root, out, refb, budgets = sys.argv[1], sys.argv[2], int(sys.argv[3]), [int(b) for b in sys.argv[4:]]


def load(run):
    d = {}
    for p in sorted(glob.glob(os.path.join(run, "*"))):
        if not os.path.exists(os.path.join(p, "rl.npy.gz")):
            continue
        rd = lambda n: np.load(gzip.open(os.path.join(p, n + ".npy.gz")))
        meta, off, pi, rl, rv = rd("meta"), rd("opt_off"), rd("pi").astype(np.float64), rd("rl"), rd("rv")
        for r in range(len(meta)):
            if rl[r] > 0:
                d[(int(meta[r][1]), int(meta[r][9]))] = (TREE_KINDS[int(meta[r][6])], pi[off[r]:off[r + 1]], float(rv[r][0]))
    return d


runs = {}
for run in sorted(glob.glob(os.path.join(root, "b*-s*"))):
    if not os.path.isdir(run):
        continue
    b = int(os.path.basename(run)[1:].split("-")[0])
    runs.setdefault(b, []).append(load(run))
for b in runs:
    print("budget", b, "repeats", len(runs[b]), "rows", [len(x) for x in runs[b]], file=sys.stderr)
common = set.intersection(*[set(x) for b in runs for x in runs[b]])
print("common rows", len(common), file=sys.stderr)
GROUPS = {"all": None, "menu+activate": {"menu", "activate"}, "draft": {"draft"}, "secondary": {"secondary"}, "closing": {"closing"}, "move": {"move"}}


def norm(p):
    s = p.sum()
    return p / s if s > 0 else np.full_like(p, 1.0 / len(p))


def stats(rep, ref_reps, loo):
    """rep: list of run dicts (repeats of one budget); ref_reps: list of dicts; loo: the reference's own leave-one-out."""
    res = {k: [] for k in ("agree_ref", "ref_mass", "self_agree", "tv_mean", "v_std", "v_bias", "v_mae", "n")}
    out_rows = {}
    for key in sorted(common):
        kind = rep[0][key][0]
        pis = [norm(r[key][1]) for r in rep]; vs = np.array([r[key][2] for r in rep])
        if loo:  # reference ceiling: repeat i against the mean of the others
            ag, ms, tvs = [], [], []
            for i in range(len(pis)):
                m = norm(np.mean([p for j, p in enumerate(pis) if j != i], 0))
                ag.append(float(np.argmax(pis[i]) == np.argmax(m))); ms.append(float(m[np.argmax(pis[i])]))
            agree, mass = float(np.mean(ag)), float(np.mean(ms))
            tv = float(np.mean([0.5 * np.abs(norm(np.mean([p for j, p in enumerate(pis) if j != i], 0)) - pis[i]).sum() for i in range(len(pis))]))
            vb = vm = 0.0; tvs1 = tv; agm = agree
        else:
            m = norm(np.mean([norm(r[key][1]) for r in ref_reps], 0))
            agree = float(np.mean([np.argmax(p) == np.argmax(m) for p in pis])); mass = float(np.mean([m[np.argmax(p)] for p in pis]))
            tv = float(0.5 * np.abs(norm(np.mean(pis, 0)) - m).sum()); tvs1 = float(np.mean([0.5 * np.abs(p - m).sum() for p in pis])); agm = float(np.argmax(np.mean(pis, 0)) == np.argmax(m))
            rvm = np.mean([r[key][2] for r in ref_reps]); vb = float(vs.mean() - rvm); vm = abs(vb)
        sa = [float(np.argmax(a) == np.argmax(b)) for a, b in itertools.combinations(pis, 2)]
        out_rows[key] = (kind, agree, mass, float(np.mean(sa)), tv, float(vs.std(ddof=1)) if len(vs) > 1 else 0.0, vb, vm, tvs1, agm)
    summary = {}
    for g, kinds in GROUPS.items():
        sel = [v for v in out_rows.values() if kinds is None or v[0] in kinds]
        if not sel:
            continue
        a = np.array([v[1:] for v in sel])
        n = len(a)
        summary[g] = {"n": n, **{name: [round(float(a[:, i].mean()), 4), round(float(a[:, i].std(ddof=1) / np.sqrt(n)), 4)] for i, name in enumerate(["agree_ref", "ref_mass", "self_agree", "tv_mean", "v_std", "v_bias", "v_mae", "tv_single", "agree_mean"])}}
    return summary, out_rows


res = {"rows": len(common), "reference_budget": refb}
ref_reps = runs[refb]
res[f"{refb}(reference, leave-one-out)"], _ = stats(ref_reps, ref_reps, True)
per_row = {}
for b in budgets:
    if b == refb:
        continue
    res[str(b)], per_row[b] = stats(runs[b], ref_reps, False)
json.dump(res, open(out, "w"), indent=1)
print(f"{'budget':28} {'group':14} {'n':>4} {'agree_ref':>10} {'ref_mass':>10} {'self_agree':>11} {'tv_mean':>9} {'v_std':>9} {'v_bias':>9} {'v_mae':>9} {'tv_single':>9} {'agree_mean':>10}")
for name, summ in res.items():
    if not isinstance(summ, dict) or "all" not in summ:
        continue
    for g, s in summ.items():
        f = lambda k: f"{s[k][0]:.3f}+-{s[k][1]:.3f}"
        print(f"{name:28} {g:14} {s['n']:4d} {f('agree_ref'):>10} {f('ref_mass'):>10} {f('self_agree'):>11} {f('tv_mean'):>9} {f('v_std'):>9} {f('v_bias'):>9} {f('v_mae'):>9} {f('tv_single'):>9} {f('agree_mean'):>10}")
