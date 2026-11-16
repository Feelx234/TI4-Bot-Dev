#!/usr/bin/env python3
"""paired_diff.py A.jsonl B.jsonl: paired difference B - A of the net seat's win (z) and VP over the same seeds (mean +- SE, n)."""
import json, sys, math
def load(p):
    d = {}
    for l in open(p):
        r = json.loads(l)
        if r.get("error") or "z" not in r: continue
        m = r["mine"][0]; d[r["seed"]] = (r["z"][m], r["vp"][m])
    return d
def split(r):
    """the own-seat split rule (docs/MCTS_OWNSEAT.md) at the net seat(s) `mine`: field `own_split` per seat; lines without it are split off"""
    o = r.get("own_split") or []
    return "split" if any(m < len(o) and o[m] for m in r.get("mine", [])) else "nosplit"
def leaders(p):
    """the leaders flag of a result file (the field `leaders` of mcts_tables lines; lines without it are leaders-off) and the rule-bot versions seen"""
    flags, vers = set(), set()
    for l in open(p):
        try: r = json.loads(l)
        except Exception: continue
        flags.add((bool(r.get("leaders", False)), bool(r.get("heuristics", False)), bool(r.get("sabotage_targets", False)), bool(r.get("takenfix", False)), r.get("rules_version"), split(r))); vers.add(r.get("rule_bot_version"))
    return flags, vers
la, lb = leaders(sys.argv[1]), leaders(sys.argv[2])
a, b = load(sys.argv[1]), load(sys.argv[2]); ks = sorted(set(a) & set(b))
out = {"n": len(ks)}
for i, nm in enumerate(("win", "vp")):
    x = [b[k][i] - a[k][i] for k in ks]; m = sum(x) / len(x); sd = math.sqrt(sum((v - m) ** 2 for v in x) / max(1, len(x) - 1))
    out[nm] = [round(100 * m if i == 0 else m, 2), round(100 * sd / math.sqrt(len(x)) if i == 0 else sd / math.sqrt(len(x)), 2)]
out["a_win"] = round(100 * sum(a[k][0] for k in ks) / len(ks), 1); out["b_win"] = round(100 * sum(b[k][0] for k in ks) / len(ks), 1)
out["leaders_heuristics"] = [sorted(la[0]), sorted(lb[0])]; out["bot_version"] = [sorted(map(str, la[1])), sorted(map(str, lb[1]))]
if la[0] != lb[0] or la[1] != lb[1]:
    out["WARNING"] = "the two files differ in the leaders / heuristics / sabotage / own_split flags, the rules version or the rule-bot version: the comparison mixes opponents/answers (re-baseline with the same flags)"
    print("WARNING: " + out["WARNING"], file=sys.stderr)
print(json.dumps(out))
