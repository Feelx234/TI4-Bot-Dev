#!/usr/bin/env python3
"""docs/MCTS_NEXT_CHECKPOINT.md: bench summaries, paired by seed against the first name (the reference).

    summarize.py KIND SEEDSET N REF [ARM...]      files bench/<KIND>-<SEEDSET>-<NAME>.jsonl, seeds base..base+N-1
W5f's S2 on the 2m set is the firming lane's stored normal-search-budget-64-16 (same tables, binary and flags) when its own file is absent.
Metrics: win, won by round 5/6/7, net VP after rounds 2-5 (vp_end), final VP, margin, end round, cpu seconds per game; paired +- SE.
"""
import json, math, os, sys

O = os.environ.get("BENCH_DIR", "/root/deploytmp/nextcp-target/bench"); HF = "/root/deploytmp/horizonfirm/bench/normal-search-budget-64-16.jsonl"
KEYS = ["win", "win_by5", "win_by6", "win_by7", "vp_r2", "vp_r3", "vp_r4", "vp_r5", "vp", "margin", "round", "cpu_s"]
PCT = {"win", "win_by5", "win_by6", "win_by7"}


def load(kind, seedset, n, name):
    p = f"{O}/{kind}-{seedset}-{name}.jsonl"
    if not os.path.exists(p) and name == "W5f" and kind == "s2" and seedset == "2m": p = HF
    base = 1_000_000 if seedset == "1m" else 2_000_000; d = {}
    if not os.path.exists(p): return d
    for l in open(p):
        try: r = json.loads(l)
        except Exception: continue
        if r.get("error") or not r.get("finished", True) or "vp" not in r: continue
        if not base <= r["seed"] < base + n: continue
        pl, vp, rd = r["place"], r["vp"], r["round"]; win = r["z"][pl]; ve = r.get("vp_end") or []
        after = {k: (ve[k - 1][pl] if k < rd and k - 1 < len(ve) else vp[pl]) for k in (2, 3, 4, 5)}
        d[r["seed"]] = dict(win=win, vp=vp[pl], margin=vp[pl] - max(v for i, v in enumerate(vp) if i != pl), round=rd, cpu_s=r.get("cpu_s", r.get("seconds", 0.0)),
                            **{f"win_by{k}": win * (rd <= k) for k in (5, 6, 7)}, **{f"vp_r{k}": v for k, v in after.items()})
    return d


def ms(x):
    n = len(x); m = sum(x) / n; v = sum((a - m) ** 2 for a in x) / (n - 1) if n > 1 else 0
    return m, math.sqrt(v / n)


if __name__ == "__main__":
    kind, seedset, n = sys.argv[1], sys.argv[2], int(sys.argv[3]); names = sys.argv[4:]
    data = {x: load(kind, seedset, n, x) for x in names}
    data = {x: d for x, d in data.items() if d}
    common = sorted(set.intersection(*(set(d) for d in data.values())))
    print(f"{kind} {seedset} n={n}: paired seeds {len(common)}; games per arm {[len(d) for d in data.values()]}")
    print("| net | " + " | ".join(KEYS) + " |\n|" + "---|" * (len(KEYS) + 1))
    for x, d in data.items():
        print(f"| {x} | " + " | ".join(f"{(100 if k in PCT else 1) * ms([d[s][k] for s in common])[0]:.2f}" for k in KEYS) + " |")
    ref = names[0]
    for x in list(data)[1:]:
        cells = []
        for k in KEYS:
            f = 100 if k in PCT else 1; m, se = ms([(data[x][s][k] - data[ref][s][k]) * f for s in common]); cells.append(f"{m:+.2f} +- {se:.2f}")
        print(f"| {x} - {ref} | " + " | ".join(cells) + " |")
