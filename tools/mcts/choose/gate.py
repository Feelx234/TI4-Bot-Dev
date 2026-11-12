"""Window-level gate: per-window Spearman of a score with the playout VP, top-1 vs the oracle's best (ties within 0.05 VP), regret, paired VP
gain of the score's pick over the rule option (no winner's curse: the score does not see the playouts), bootstrap over windows.
usage: gate.py KIND SCORENAME  chooseoracle.jsonl ...  -- label dirs given by labels.py loaders in main"""
import json
import numpy as np


def _rank(x):
    x = np.asarray(x, float)
    order = np.argsort(x, kind="mergesort")
    r = np.empty(len(x))
    r[order] = np.arange(len(x))
    for v in np.unique(x):
        m = x == v
        r[m] = r[m].mean()
    return r


class _S:
    def __init__(self, v):
        self.statistic = v


def spearmanr(a, b):
    ra, rb = _rank(a), _rank(b)
    if ra.std() == 0 or rb.std() == 0:
        return _S(0.0)
    return _S(float(np.corrcoef(ra, rb)[0, 1]))


def option_key(line):
    return tuple(sorted(line["seq"])) if line["kind"] == "prod" else int(line["n"] if line["bought"] >= 0 else 0)


def load_scores(paths):
    """{(kind, seed, at): {key: {"p":..,"vp":..,"f":[..],"idx":..}}} per net name."""
    out = {}
    for p in paths:
        for l in open(p):
            r = json.loads(l)
            if r.get("kind") not in ("prod", "lead"):
                continue
            k = (r["kind"], r["seed"], r["at"])
            if r["kind"] == "lead":
                key = int(r["bought"])
            else:
                key = tuple(sorted(r["seq"]))
            out.setdefault(k, {})[key] = r
    return out


def evaluate(wins, scores, score_fn, margin=0.0, label=""):
    rows = []
    for w in wins:
        s = scores.get((w["kind"], w["seed"], w["at"]))
        if not s:
            continue
        keys = [k for k in w["options"] if k in s]
        rk = w["rule_key"]
        if rk not in keys or len(keys) < 2:
            continue
        vp = np.array([w["options"][k]["vp"] for k in keys])
        sc = np.array([score_fn(s[k], s[rk]) for k in keys])
        ri = keys.index(rk)
        best = int(np.argmax(sc))
        pick = best if sc[best] > sc[ri] + margin else ri
        rho = spearmanr(sc, vp).statistic if np.std(sc) > 0 and np.std(vp) > 0 else 0.0
        rows.append({"rho": rho, "top1": float(vp[pick] >= vp.max() - 0.05), "rule_top1": float(vp[ri] >= vp.max() - 0.05), "regret": vp.max() - vp[pick],
                     "gain": vp[pick] - vp[ri], "dev": float(pick != ri), "n": len(keys), "chance": float(np.mean(vp >= vp.max() - 0.05))})
    return rows


def summarize(rows, rng=np.random.default_rng(0), boots=4000):
    if not rows:
        return {}
    a = {k: np.array([r[k] for r in rows]) for k in rows[0]}
    n = len(rows)
    idx = rng.integers(0, n, size=(boots, n))
    out = {"windows": n}
    for k in ("rho", "gain", "top1", "regret"):
        m = a[k].mean()
        bs = a[k][idx].mean(axis=1)
        out[k] = (round(float(m), 3), round(float(np.percentile(bs, 2.5)), 3), round(float(np.percentile(bs, 97.5)), 3))
    out["rule_top1"] = round(float(a["rule_top1"].mean()), 3)
    out["chance_top1"] = round(float(a["chance"].mean()), 3)
    out["deviated"] = round(float(a["dev"].mean()), 3)
    g = a["gain"]
    out["gain_se"] = round(float(g.std(ddof=1) / np.sqrt(n)), 3) if n > 1 else 0
    out["P_improve"] = round(float(((g > 1e-9).sum() + 0.5 * (np.abs(g) <= 1e-9).sum()) / n), 3)
    return out
