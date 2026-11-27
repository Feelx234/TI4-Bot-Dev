#!/usr/bin/env python3
"""analyze_noise.py [ROOT] [OUT_PREFIX]: the factorial / oracle / K-averaging analysis of docs/MCTS_DETERMINISATION_NOISE.md.

ROOT (default /root/deploytmp/determinisation-noise/ra) holds ROOT/<arm>/b<BUDGET>-r<REPEAT>/<shard dirs> (mcts_reanalyse output, 960 held rows, one search each).
Rows are matched by (seed, decision); the budget study's 8192/2048 uncapped searches (budget-targets/ra/b8192-s{1,2}) are the common reference.
All intervals: 95 % cluster bootstrap over the 30 held games (seed), 2000 resamples.
"""
import glob, gzip, itertools, json, os, sys
import numpy as np

sys.path.insert(0, "/root/deploytmp/reanalyse/py")
from ti4mcts.stream import TREE_KINDS

ROOT = sys.argv[1] if len(sys.argv) > 1 else "/root/deploytmp/determinisation-noise/ra"
OUT = sys.argv[2] if len(sys.argv) > 2 else "/root/deploytmp/determinisation-noise/analysis"
REFDIR = "/root/deploytmp/budget-targets/ra"
rng = np.random.default_rng(1)
GROUPS = {"all": None, "menu+activate": {"menu", "activate"}, "draft": {"draft"}, "move": {"move"}, "closing": {"closing"}, "secondary": {"secondary"}}


def load(run):
    d = {}
    for p in sorted(glob.glob(os.path.join(run, "*"))):
        if not os.path.exists(os.path.join(p, "rl.npy.gz")):
            continue
        rd = lambda n: np.load(gzip.open(os.path.join(p, n + ".npy.gz")))
        meta, off, pi, rl, rv = rd("meta"), rd("opt_off"), rd("pi").astype(np.float64), rd("rl"), rd("rv")
        for r in range(len(meta)):
            if rl[r] > 0:
                q = pi[off[r]:off[r + 1]]
                d[(int(meta[r][1]), int(meta[r][9]))] = (TREE_KINDS[int(meta[r][6])], q / q.sum() if q.sum() > 0 else q, float(rv[r][0]))
    return d


def runs_of(arm, budget):
    out = []
    for r in sorted(glob.glob(os.path.join(ROOT, arm, f"b{budget}-r*.done")), key=lambda p: int(p.split("-r")[-1].split(".")[0])):
        out.append((int(r.split("-r")[-1].split(".")[0]), load(r[:-5])))
    return out


ref_runs = [load(os.path.join(REFDIR, f"b8192-s{s}")) for s in (1, 2)]
KEYS = sorted(set.intersection(*[set(r) for r in ref_runs]))
KIND = {k: ref_runs[0][k][0] for k in KEYS}
REF = {k: (lambda m: m / m.sum())(np.mean([r[k][1] for r in ref_runs], 0)) for k in KEYS}
REFV = {k: np.mean([r[k][2] for r in ref_runs]) for k in KEYS}
GAME = np.array([k[0] for k in KEYS])
games = sorted(set(GAME))
IDX = {g: np.where(GAME == g)[0] for g in games}
KIDX = {k: i for i, k in enumerate(KEYS)}
print("rows", len(KEYS), "games", len(games), file=sys.stderr)


def gsel(g):
    kinds = GROUPS[g]
    return np.array([kinds is None or KIND[k] in kinds for k in KEYS])


def boot(per_row, sel, num_den=None):
    """Mean of per_row over sel rows with a cluster bootstrap over games. per_row may contain nan (row ignored)."""
    v = np.asarray(per_row, float)
    ok = sel & ~np.isnan(v)
    m = float(v[ok].mean()) if ok.any() else float("nan")
    sums = np.array([v[IDX[g]][ok[IDX[g]]].sum() for g in games]); cnt = np.array([ok[IDX[g]].sum() for g in games])
    bs = []
    for _ in range(1000):
        s = rng.integers(0, len(games), len(games))
        c = cnt[s].sum()
        if c:
            bs.append(sums[s].sum() / c)
    return m, float(np.percentile(bs, 2.5)), float(np.percentile(bs, 97.5))


def rboot(num, den, sel):
    """Ratio of means (sum num / sum den over sel rows) with a cluster bootstrap over games, as text."""
    n_ = np.where(np.isnan(num), 0, num); d_ = np.where(np.isnan(den), 0, den)
    sn = np.array([n_[IDX[x]][sel[IDX[x]]].sum() for x in games]); sd = np.array([d_[IDX[x]][sel[IDX[x]]].sum() for x in games])
    bs = []
    for _ in range(1000):
        q = rng.integers(0, len(games), len(games)); bs.append(sn[q].sum() / sd[q].sum())
    return f"{sn.sum()/sd.sum():.2f} [{np.percentile(bs,2.5):.2f},{np.percentile(bs,97.5):.2f}]"


def stack(reps):
    """reps: list of run dicts -> P[n_rep][row] list of vectors, V[n_rep, row]."""
    P = [[r[k][1] for r in reps] for k in KEYS]  # per row: list of vectors
    V = np.array([[r[k][2] for k in KEYS] for r in reps])
    return P, V


def arm_stats(reps):
    n = len(reps)
    P, V = stack(reps)
    agree = np.full(len(KEYS), np.nan); tv = agree.copy(); var = agree.copy(); mass = agree.copy(); refagree = agree.copy(); vsd = agree.copy()
    for i, ps in enumerate(P):
        ps = np.array(ps)
        pairs = list(itertools.combinations(range(n), 2))
        agree[i] = np.mean([np.argmax(ps[a]) == np.argmax(ps[b]) for a, b in pairs])
        tv[i] = np.mean([0.5 * np.abs(ps[a] - ps[b]).sum() for a, b in pairs])
        var[i] = ((ps - ps.mean(0)) ** 2).sum() / max(n - 1, 1) * 1.0  # total variance, sum over options
        mass[i] = np.mean([REF[KEYS[i]][np.argmax(p)] for p in ps])
        refagree[i] = np.mean([np.argmax(p) == np.argmax(REF[KEYS[i]]) for p in ps])
        vsd[i] = V[:, i].std(ddof=1) if n > 1 else np.nan
    return dict(agree=agree, tv=tv, var=var, mass=mass, refagree=refagree, vsd=vsd, n=n)


def fmt(b, pct=False):
    m, lo, hi = b
    return f"{m*100:.1f} [{lo*100:.1f},{hi*100:.1f}]" if pct else f"{m:.3f} [{lo:.3f},{hi:.3f}]"


ARMS = ["identical-repeat-control", "determinisation-only-varied", "chance-rng-only-varied", "gumbel-only-varied", "all-three-varied",
        "oracle-identical-repeat-control", "oracle-hidden-state-all-else-varied", "oracle-chance-only-varied", "oracle-gumbel-only-varied", "determinisation-and-chance-varied", "determinisation-and-gumbel-varied"]
lines = []
res = {}
for budget in (256, 1024):
    for arm in ARMS:
        runs = runs_of(arm, budget)
        if len(runs) < 2:
            continue
        reps = [r for _, r in runs]
        if arm.endswith("-all-else-varied") or arm == "all-three-varied":
            reps = reps[:8] if budget == 256 else reps[:8]
        st = arm_stats([{k: r[k] for k in KEYS} for r in reps])
        res[(arm, budget)] = st
    lines.append(f"\n## Budget {budget}/{budget//4}: per arm (mean over pairs of repeats; 95% CI over games)\n")
    for g in GROUPS:
        sel = gsel(g)
        lines.append(f"### {g} ({int(sel.sum())} rows)\n")
        lines.append("| arm | repeats | pairwise argmax agreement % | pairwise TV | total policy variance (sum over options) | root value s.d. (pp) | ref mass of picked % | agree with 8192 ref % |")
        lines.append("|---|---|---|---|---|---|---|---|")
        for arm in ARMS:
            if (arm, budget) not in res:
                continue
            st = res[(arm, budget)]
            lines.append(f"| {arm} | {st['n']} | {fmt(boot(st['agree'], sel), True)} | {fmt(boot(st['tv'], sel))} | {fmt(boot(st['var'], sel))} | {boot(st['vsd'], sel)[0]*100:.2f} | {fmt(boot(st['mass'], sel), True)} | {fmt(boot(st['refagree'], sel), True)} |")
        lines.append("")
    # variance split
    lines.append(f"### Variance split at {budget}/{budget//4} (total policy variance; share of the all-three-varied arm; 95% CI over games)\n")
    lines.append("| group | var(all) | det-only / all | chance-only / all | gumbel-only / all | sum of three / all | oracle(all else varied) / all | oracle chance-only / all | oracle gumbel-only / all |")
    lines.append("|---|---|---|---|---|---|---|---|---|")
    for g in GROUPS:
        sel = gsel(g)
        if ("all-three-varied", budget) not in res:
            continue
        va = res[("all-three-varied", budget)]["var"]
        cells = []
        for arm in ("determinisation-only-varied", "chance-rng-only-varied", "gumbel-only-varied"):
            cells.append(("x", arm))
        row = [fmt(boot(va, sel))]
        def ratio(num_arms):
            nums = [res[(a, budget)]["var"] for a in num_arms if (a, budget) in res]
            if len(nums) != len(num_arms):
                return "-"
            num = sum(nums)
            # ratio of means with a cluster bootstrap
            n_ = np.where(np.isnan(num), 0, num); d_ = np.where(np.isnan(va), 0, va)
            sn = np.array([n_[IDX[x]][sel[IDX[x]]].sum() for x in games]); sd = np.array([d_[IDX[x]][sel[IDX[x]]].sum() for x in games])
            bs = []
            for _ in range(1000):
                s = rng.integers(0, len(games), len(games)); bs.append(sn[s].sum() / sd[s].sum())
            return f"{sn.sum()/sd.sum():.2f} [{np.percentile(bs,2.5):.2f},{np.percentile(bs,97.5):.2f}]"
        row += [ratio(["determinisation-only-varied"]), ratio(["chance-rng-only-varied"]), ratio(["gumbel-only-varied"]),
                ratio(["determinisation-only-varied", "chance-rng-only-varied", "gumbel-only-varied"]),
                ratio(["oracle-hidden-state-all-else-varied"]), ratio(["oracle-chance-only-varied"]), ratio(["oracle-gumbel-only-varied"])]
        lines.append(f"| {g} | " + " | ".join(row) + " |")
    lines.append("")

    # Shapley split over the full 2^3 cube (D = determinisation, C = chance rng, G = Gumbel). Cell {} = identical repeat (0), {C,G} = oracle arm (the
    # determinisation fixed at the true state), {D}, {D,C}, {D,G}, {D,C,G} = the sampled arms.
    cube = {"": None, "D": "determinisation-only-varied", "C": "chance-rng-only-varied", "G": "gumbel-only-varied", "DC": "determinisation-and-chance-varied",
            "DG": "determinisation-and-gumbel-varied", "CG": "oracle-hidden-state-all-else-varied", "DCG": "all-three-varied"}
    if all(a is None or (a, budget) in res for a in cube.values()):
        import itertools as it
        for metric, name in (("var", "total policy variance"), ("dis", "argmax disagreement (1 - pairwise agreement)")):
            val = {k: (np.zeros(len(KEYS)) if a is None else (res[(a, budget)]["var"] if metric == "var" else 1 - res[(a, budget)]["agree"])) for k, a in cube.items()}
            lines.append(f"### Shapley split of {name} at {budget}/{budget//4} over the 2^3 design (share of the full-noise arm DCG; 95% CI over games)\n")
            lines.append("| group | value(DCG) | determinisation | chance rng | Gumbel | interaction-free check (sum = 1) |")
            lines.append("|---|---|---|---|---|---|")
            for g in GROUPS:
                sel = gsel(g)
                def shap(f):
                    tot = np.zeros(len(KEYS))
                    for order in it.permutations("DCG"):
                        S = ""
                        for x in order:
                            T_ = "".join(sorted(S + x, key="DCG".index))
                            if x == f:
                                tot = tot + val[T_] - val[S]
                            S = T_
                    return tot / 6
                parts = {f: shap(f) for f in "DCG"}
                def share(x):
                    n_ = np.where(np.isnan(x), 0, x); d_ = np.where(np.isnan(val["DCG"]), 0, val["DCG"])
                    sn = np.array([n_[IDX[q]][sel[IDX[q]]].sum() for q in games]); sd = np.array([d_[IDX[q]][sel[IDX[q]]].sum() for q in games])
                    bs = []
                    for _ in range(1000):
                        ss = rng.integers(0, len(games), len(games)); bs.append(sn[ss].sum() / sd[ss].sum())
                    return sn.sum() / sd.sum(), np.percentile(bs, 2.5), np.percentile(bs, 97.5)
                cells = [share(parts[f]) for f in "DCG"]
                lines.append(f"| {g} | {fmt(boot(val['DCG'], sel))} | " + " | ".join(f"{m:.2f} [{lo:.2f},{hi:.2f}]" for m, lo, hi in cells) + f" | {sum(c[0] for c in cells):.2f} |")
            lines.append("")

# ---- K averaging ----
lines.append("\n## K-averaging (mean policy of K searches with different determinisations)\n")
def policies(arm, budget, ids=None):
    runs = runs_of(arm, budget)
    return [r for i, r in runs if i >= 1 and (ids is None or i in ids)]
def mean_pol(reps, k):
    return (lambda m: m / m.sum())(np.mean([r[k][1] for r in reps], 0))
def tvd(a, b):
    return 0.5 * np.abs(a - b).sum()
def kcurve(title, A, B, Ks, ref_name):
    """A: list of run dicts (sampled), B: list (held-out reference runs). Random size-K subsets of A, 30 draws, vs mean of B."""
    out = [f"### {title}\n", f"| K | TV to {ref_name} | argmax agreement with {ref_name} % | TV change K/2 -> K |", "|---|---|---|---|"]
    prev = None
    for K in Ks:
        if K > len(A):
            continue
        tvs = np.zeros(len(KEYS)); ags = np.zeros(len(KEYS))
        draws = 30
        for _ in range(draws):
            sub = [A[i] for i in rng.choice(len(A), K, replace=False)]
            for i, k in enumerate(KEYS):
                m = mean_pol(sub, k); r = mean_pol(B, k)
                tvs[i] += tvd(m, r) / draws; ags[i] += float(np.argmax(m) == np.argmax(r)) / draws
        sel = gsel("all")
        t = boot(tvs, sel)
        out.append(f"| {K} | {fmt(t)} | {fmt(boot(ags, sel), True)} | {'' if prev is None else f'{t[0]-prev:+.3f}'} |")
        prev = t[0]
    return out
A256 = policies("all-three-varied", 256)
if len(A256) >= 12:
    A, B = A256[:8], A256[8:16]
    lines += kcurve("Sampled determinisations (all-three-varied, 256/64): K of repeats 1-8 against the mean of the other 8 (repeats 9-16)", A, B, [1, 2, 4, 8], "mean of 8 independent 256/64 searches")
    lines.append("")
    refreps = [{k: (None, REF[k], REFV[k]) for k in KEYS}]
    lines += kcurve("Same, against the 8192/2048 uncapped reference (2 searches)", A256[:16], refreps, [1, 2, 4, 8, 16], "8192 reference")
    lines.append("")
O256 = policies("oracle-hidden-state-all-else-varied", 256)
if len(O256) >= 4 and len(A256) >= 4:
    lines += kcurve("Sampled determinisations (256/64, repeats 1-16) against the mean of the ORACLE searches (true hidden state, 256/64)", A256[:16], O256, [1, 2, 4, 8, 16], "oracle mean")
    lines.append("")
    # oracle against itself, one oracle search vs mean of the rest
    tvs = np.zeros(len(KEYS)); ags = np.zeros(len(KEYS)); tvs_s = np.zeros(len(KEYS)); ags_s = np.zeros(len(KEYS))
    for i, k in enumerate(KEYS):
        n = len(O256)
        tvs[i] = np.mean([tvd(O256[j][k][1], mean_pol([O256[x] for x in range(n) if x != j], k)) for j in range(n)])
        ags[i] = np.mean([np.argmax(O256[j][k][1]) == np.argmax(mean_pol([O256[x] for x in range(n) if x != j], k)) for j in range(n)])
        n2 = len(A256)
        tvs_s[i] = np.mean([tvd(A256[j][k][1], mean_pol([A256[x] for x in range(n2) if x != j], k)) for j in range(n2)])
        ags_s[i] = np.mean([np.argmax(A256[j][k][1]) == np.argmax(mean_pol([A256[x] for x in range(n2) if x != j], k)) for j in range(n2)])
    sel = gsel("all")
    lines.append("One search against the mean of the other searches of its own arm (256/64, all-else-varied): oracle TV %s agree %s ; sampled TV %s agree %s\n" % (fmt(boot(tvs, sel)), fmt(boot(ags, sel), True), fmt(boot(tvs_s, sel)), fmt(boot(ags_s, sel), True)))

# Hidden-state BIAS: sampled-determinisation mean vs oracle mean, noise-corrected. For independent sets S (n_s searches) and O (n_o):
# E||mean S - mean O||^2 = bias^2 + V_s/n_s + V_o/n_o (V = total policy variance of ONE search), so bias^2 = d2 - V_s/n_s - V_o/n_o.
lines.append("\n## Hidden-state bias: mean policy of sampled determinisations vs mean policy of oracle (true hidden state) searches, noise-corrected\n")
lines.append("| budget | n sampled / n oracle | single-search variance (sampled) | single-search variance (oracle) | squared distance of the two means | bias^2 (corrected) | bias^2 / single-search variance (sampled; ratio of means) | argmax agreement of the two means % |")
lines.append("|---|---|---|---|---|---|---|---|")
for b in (128, 256, 1024):
    S = [r for i, r in runs_of("all-three-varied", b) if i >= 1]
    O = [r for i, r in runs_of("oracle-hidden-state-all-else-varied", b) if i >= 1]
    if len(S) < 4 or len(O) < 4:
        continue
    ns, no = len(S), len(O)
    d2 = np.zeros(len(KEYS)); vs_ = d2.copy(); vo_ = d2.copy(); ag = d2.copy()
    for i, k in enumerate(KEYS):
        ps = np.array([r[k][1] for r in S]); po = np.array([r[k][1] for r in O])
        vs_[i] = ((ps - ps.mean(0)) ** 2).sum() / (ns - 1); vo_[i] = ((po - po.mean(0)) ** 2).sum() / (no - 1)
        d2[i] = ((ps.mean(0) - po.mean(0)) ** 2).sum(); ag[i] = float(np.argmax(ps.mean(0)) == np.argmax(po.mean(0)))
    bias2 = d2 - vs_ / ns - vo_ / no
    for g in GROUPS:
        sel = gsel(g)
        if g not in ("all", "menu+activate", "draft", "move", "closing", "secondary"):
            continue
        lines.append(f"| {b}/{b//4} {g} | {ns} / {no} | {fmt(boot(vs_, sel))} | {fmt(boot(vo_, sel))} | {fmt(boot(d2, sel))} | {fmt(boot(bias2, sel))} | {rboot(bias2, vs_, sel)} | {fmt(boot(ag, sel), True)} |")
lines.append("")

# equal total sims: K x (B/K)
lines.append("\n### Equal total simulations (1024 per target): K determinisations x 1024/K sims each, mean policy vs the 8192 reference\n")
lines.append("| K x sims | n searches available | TV to 8192 reference | argmax agreement with 8192 ref % | mass of picked option % |")
lines.append("|---|---|---|---|---|")
for K, b in ((1, 1024), (2, 512), (4, 256), (8, 128)):
    R = policies("all-three-varied", b)
    if len(R) < K:
        continue
    groups_ = [R[i:i + K] for i in range(0, len(R) - K + 1, K)] if K > 1 else [[r] for r in R]
    tvs = np.zeros(len(KEYS)); ags = np.zeros(len(KEYS)); ms = np.zeros(len(KEYS))
    for i, k in enumerate(KEYS):
        ps = [mean_pol(g, k) for g in groups_]
        tvs[i] = np.mean([tvd(p, REF[k]) for p in ps]); ags[i] = np.mean([np.argmax(p) == np.argmax(REF[k]) for p in ps]); ms[i] = np.mean([REF[k][np.argmax(p)] for p in ps])
    sel = gsel("all")
    lines.append(f"| {K} x {b} | {len(groups_)} | {fmt(boot(tvs, sel))} | {fmt(boot(ags, sel), True)} | {fmt(boot(ms, sel), True)} |")
    for g in ("draft", "menu+activate", "secondary", "move", "closing"):
        s2 = gsel(g)
        lines.append(f"|  - {g} | | {fmt(boot(tvs, s2))} | {fmt(boot(ags, s2), True)} | {fmt(boot(ms, s2), True)} |")
open(OUT + ".md", "w").write("\n".join(lines) + "\n")
print("\n".join(lines))
