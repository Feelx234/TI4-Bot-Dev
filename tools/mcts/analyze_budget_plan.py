#!/usr/bin/env python3
"""Planet assignment arm (docs/MCTS_BUDGET_STUDY.md): packer (representatives) vs all assignments, earmarks left unused, counts."""
import glob, json, sys, statistics, collections
sys.path.insert(0, __file__.rsplit("/", 1)[0])
from analyze_budget_oracle import load, per_salt, mean, crossfit
wins = load(sys.argv[1:])
tot = collections.Counter(); rows = []
def cf(vals, rule):
    g, _ = crossfit(vals, rule, 0.05)
    return g
for head, cands, alias in wins:
    vp = {n: per_salt(c, "vp") for n, c in cands.items()}
    rule = vp["rule"]
    kinds = {n: c["param"].get("kind") for n, c in cands.items() if n != "rule"}
    reps = {n: v for n, v in vp.items() if kinds.get(n) in ("rep", "implicit")}
    allv = {n: v for n, v in vp.items() if n != "rule"}
    best_all = max(mean(v) for v in allv.values()); best_rep = max(mean(v) for v in reps.values()) if reps else float("nan")
    # implicit vs rule: harness effect
    imp = vp.get("implicit")
    pl = head["plan"]
    # earmark unused: production earmark = pool of production planets (+tg) vs paid; leadership likewise
    un = []
    for n, c in cands.items():
        if n == "rule" or c["param"].get("kind") == "implicit": continue
        P, L = c["param"]["triple"][0], c["param"]["triple"][2]
        for s in c["salts"]:
            paid = s["plan"]["paid"]
            if P > 0: un.append(("P", max(0, P - paid.get("Production", 0)) / P))
            if L > 0: un.append(("L", max(0, L - paid.get("Leadership", 0)) / L))
    rows.append(dict(head=head, n=len(cands) - 1, reps=len(reps), kept_var=len(allv) - len(reps), triples=pl["triples"], assigns=pl["assignments"], planets=len(pl["planets"]),
                     cf_all=cf(allv, rule), cf_rep=cf(reps, rule) if reps else float("nan"), ins_all=best_all - mean(rule), ins_rep=best_rep - mean(rule),
                     imp=(mean(imp) - mean(rule)) if imp else float("nan"), un=un,
                     viol=sum(s["plan"]["violations"] for c in cands.values() for s in c["salts"]) / max(1, sum(len(c["salts"]) for c in cands.values()))))
n = len(rows)
print("windows", n, "K", rows[0]["head"]["k"] if n else None)
m = lambda k: statistics.mean(r[k] for r in rows)
print(f"planets per window {m('planets'):.1f}; assignments {m('assigns'):.0f}; distinct money triples {m('triples'):.1f}; candidates played {m('n'):.1f} (reps incl. implicit {m('reps'):.1f}, variants {m('kept_var'):.1f})")
print(f"cross-fit gain over rule: best of ALL assignments {m('cf_all'):+.3f}; best of packer representatives {m('cf_rep'):+.3f}; in-sample best-all {m('ins_all'):+.3f}, best-rep {m('ins_rep'):+.3f} (packer loss in sample {m('ins_all')-m('ins_rep'):+.3f})")
print(f"'implicit' assignment (rule's own spending replayed through the pools) minus rule: {m('imp'):+.3f} VP (harness effect)")
for lab in "PL":
    v = [x for r in rows for (k, x) in r["un"] if k == lab]
    if v: print(f"earmark unused ({lab}): mean unused share {statistics.mean(v):.2f}, fully unused {sum(x >= .999 for x in v)/len(v):.2f} (n={len(v)})")
print(f"payments refused by the pool (violations) per playout: {m('viol'):.2f}")
for r in rows:
    print(f"  {r['head']['faction']:7} R{r['head']['round']} planets {r['planets']} triples {r['triples']} cf_all {r['cf_all']:+.2f} cf_rep {r['cf_rep']:+.2f} imp {r['imp']:+.2f}")

# Signal check without winner's curse: mean over candidates, and split-half reliability of the candidates' means (odd vs even salts).
def corr(a, b):
    ma, mb = statistics.mean(a), statistics.mean(b)
    num = sum((x - ma) * (y - mb) for x, y in zip(a, b)); den = (sum((x - ma) ** 2 for x in a) * sum((y - mb) ** 2 for y in b)) ** .5
    return num / den if den else float("nan")
rel, avg, loss6 = [], [], []
for head, cands, alias in wins:
    vp = {n: per_salt(c, "vp") for n, c in cands.items() if n != "rule"}
    rule = mean(per_salt(cands["rule"], "vp"))
    odd = [mean(v[0::2]) for v in vp.values()]; even = [mean(v[1::2]) for v in vp.values()]
    rel.append(corr(odd, even)); avg.append(mean([mean(v) for v in vp.values()]) - rule)
    reps = [mean(v) for n, v in vp.items() if cands[n]["param"].get("kind") in ("rep", "implicit")]
    var = [mean(v) for n, v in vp.items() if cands[n]["param"].get("kind") == "var"]
    if var: loss6.append((max(reps + var) - max(reps), len(var)))
print(f"mean over all candidates minus rule: {statistics.mean(avg):+.3f} VP (a random earmark costs this much)")
print(f"split-half correlation of candidate means (odd vs even salts), mean over windows: {statistics.mean(x for x in rel if x == x):+.3f}")
print(f"packer loss, windows with variants ({len(loss6)}): in-sample best-all minus best-rep {statistics.mean(x for x, _ in loss6):+.3f} VP" if loss6 else "no variants")
print(f"  per-window mean-over-candidates minus rule: SE {statistics.stdev(avg)/len(avg)**.5:.3f} over {len(avg)} windows; windows positive {sum(a>0 for a in avg)}/{len(avg)}; values {[round(a,2) for a in avg]}")
