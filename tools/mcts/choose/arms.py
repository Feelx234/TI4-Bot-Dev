"""The gate: arm A (fine-tuned value head), arm B (option scorer), A+B, off-the-shelf head, forked playouts on the HELD windows;
cross-fit and learning curve for arm B on the training windows.
usage: arms.py KIND(prod|lead) --ft NAME=WEIGHTS ... [--train-dump DIR ...] [--held-dump DIR]"""
import argparse
import json
import sys
from pathlib import Path

import numpy as np

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
sys.path.insert(0, str(Path(__file__).resolve().parent))
import gate, labels, scorer  # noqa: E402
from ti4mcts.export import load_net  # noqa: E402
from ti4mcts.data import Shard  # noqa: E402


def fmt(s):
    if not s:
        return "-"
    return (f"n={s['windows']} rho {s['rho'][0]:+.2f} [{s['rho'][1]:+.2f},{s['rho'][2]:+.2f}] top1 {s['top1'][0]:.2f} (rule {s['rule_top1']:.2f}, chance {s['chance_top1']:.2f}) "
            f"regret {s['regret'][0]:.2f} gain {s['gain'][0]:+.3f} [{s['gain'][1]:+.3f},{s['gain'][2]:+.3f}] P(imp) {s['P_improve']:.2f} dev {s['deviated']:.2f}")


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("kind")
    ap.add_argument("--ft", nargs="*", default=[])
    ap.add_argument("--train-dump", nargs="*", default=["/root/deploytmp/budget-build/dump2"])
    ap.add_argument("--held-dump", default="/root/deploytmp/budget-build/dump2")
    ap.add_argument("--genr", default="/root/deploytmp/budget-build/genr-out")
    ap.add_argument("--base", default="/root/deploytmp/features-v3/nets/scratch-v3/weights.t4w")
    ap.add_argument("--folds", type=int, default=5)
    ap.add_argument("--out", default=None)
    a = ap.parse_args()
    kind = a.kind
    S0t = labels.load_stage0(["/root/deploytmp/mcts-data/production/oracle/train"])
    G = labels.load_budget(a.genr, kind)
    tr_lab = {(kind,) + k: v for k, v in G.items()}
    if kind == "prod":
        tr_lab.update({("prod",) + k: v for k, v in S0t.items()})
        held_sets = {"stage0-eval": {("prod",) + k: v for k, v in labels.load_stage0(["/root/deploytmp/mcts-data/production/oracle/eval"]).items()},
                     "budget-study": {("prod",) + k: v for k, v in labels.load_budget("/root/deploytmp/budget-study/out-prod", "prod").items()}}
    else:
        held_sets = {"budget-study": {("lead",) + k: v for k, v in labels.load_budget("/root/deploytmp/budget-study/out-lead", "lead").items()}}
    sh0 = None
    base = None
    vnets = {}
    train, held = [], {}
    # schema from any shard
    any_shard = next(Path(a.held_dump).glob("shards/held/*"))
    schema = Shard(any_shard).schema
    base = load_net(a.base, schema)
    for nm in a.ft:
        name, path = nm.split("=")
        vnets[name] = load_net(path, schema)
    vnets["off"] = base
    for d in a.train_dump:
        train += scorer.load_windows(d, "train", kind, tr_lab, base, vnets)
    for name, lab in held_sets.items():
        held[name] = scorer.load_windows(a.held_dump, "held", kind, lab, base, vnets)
    games = {w["game"] for w in train}
    print(f"[{kind}] train windows {len(train)} ({len(games)} games, {sum(len(w['keys']) for w in train)} options); held " + ", ".join(f"{k}: {len(v)}" for k, v in held.items()), flush=True)
    sd = [np.std(w["vp"]) for w in train]
    print(f"  train label spread: mean option-VP std inside a window {np.mean(sd):.2f}; mean options {np.mean([len(w['keys']) for w in train]):.1f}")

    def table(name, wins, fn_by_arm):
        print(f"== held {name} ({len(wins)} windows)")
        for arm, fn in fn_by_arm.items():
            rows = scorer.gate_rows(wins, scorer.to_scores(wins, fn))
            print(f"  {arm:28s}", fmt(gate.summarize(rows)))

    # arm B: choose T by 5-fold CV on the training windows (never on held)
    gl = sorted(games)
    rng = np.random.default_rng(1)
    fold_of = {g: i % a.folds for i, g in enumerate(rng.permutation(gl))}
    best = None
    for T in (0.25, 0.5, 1.0):
        oof = {}
        for f in range(a.folds):
            tr = [w for w in train if fold_of[w["game"]] != f]
            te = [w for w in train if fold_of[w["game"]] == f]
            m = scorer.fit(tr, T=T)
            for w in te:
                oof[w["wid"]] = scorer.predict(m, w)
        rows = scorer.gate_rows(train, scorer.to_scores(train, lambda w: oof[w["wid"]]))
        s = gate.summarize(rows)
        print(f"  CV T={T}: ", fmt(s), "| fold sizes", [sum(1 for w in train if fold_of[w['game']] == f) for f in range(a.folds)], flush=True)
        if best is None or s["rho"][0] > best[1]:
            best = (T, s["rho"][0])
    T = best[0]
    print(f"  chosen T={T} (best out-of-fold Spearman)")
    m = scorer.fit(train, T=T)
    fns = {"rule (reference)": lambda w: np.where(np.arange(len(w["keys"])) == w["rule_idx"], 1.0, 0.0)}
    fns["off-the-shelf head p"] = lambda w: w["vals"]["off"][0]
    for nm in a.ft:
        n = nm.split("=")[0]
        fns[f"A {n} p"] = (lambda n: lambda w: w["vals"][n][0])(n)
        fns[f"A {n} vp"] = (lambda n: lambda w: w["vals"][n][1])(n)
    fns["B scorer"] = lambda w: scorer.predict(m, w)
    for nm in a.ft:
        n = nm.split("=")[0]
        fns[f"A({n}) + B"] = (lambda n: lambda w: scorer.zs(w["vals"][n][0]) + scorer.zs(scorer.predict(m, w)))(n)
    fns["forked playout (rule bots)"] = lambda w: np.array([(p or {}).get("p", 0.0) + 0.1 * (p or {}).get("vp", 0.0) / 10 for p in w["po"]])
    for name, wins in held.items():
        wins_p = wins
        table(name, wins, {k: v for k, v in fns.items() if not (k.startswith("forked") and not any(w["po"][0] for w in wins))})
    # learning curve for B
    print("== learning curve (arm B, T fixed): held gain vs number of training windows")
    pooled = [w for ws in held.values() for w in ws]
    for frac in (0.1, 0.25, 0.5, 1.0):
        sub = [w for i, w in enumerate(rng.permutation(len(train)).tolist()) if False]
        idx = rng.permutation(len(train))[: max(4, int(len(train) * frac))]
        mm = scorer.fit([train[i] for i in idx], T=T)
        rows = scorer.gate_rows(pooled, scorer.to_scores(pooled, lambda w: scorer.predict(mm, w)))
        print(f"  {len(idx):4d} windows:", fmt(gate.summarize(rows)))


if __name__ == "__main__":
    main()
