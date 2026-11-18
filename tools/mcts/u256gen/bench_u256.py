#!/usr/bin/env python3
"""docs/MCTS_U256GEN.md, stage B: 960-seed S2 bench of the arm nets, same tables as b960-w5f-S2 (seeds 1,000,000-1,000,959, same places,
one net seat at sims=64/16 vs three v9 rule bots) with only the net path replaced; fixed binary (own-seat split OFF, like the reference).

    bench_u256.py ARM [--workers 3]     -> /root/deploytmp/u256gen/bench/b960-ARM-S2.jsonl (resumable by table id)
    bench_u256.py --report              -> U / C / W5f table and the paired differences (U-C, U-W5f, C-W5f) +- SE
"""
import json, math, os, subprocess, sys
U = "/root/deploytmp/u256gen"; B = f"{U}/bench"; W5F = "/root/deploytmp/reach/nets/reach-w5f/weights.t4w"
REF = "/root/deploytmp/diversity/loop5d/b960-w5f-S2"; BIN = "/root/deploytmp/diversity/bin/mcts_tables"


def load(p):
    d = {}
    for l in open(p):
        try: r = json.loads(l)
        except Exception: continue
        if r.get("error") or not r.get("finished", True) or "vp" not in r or "place" not in r: continue
        pl, vp = r["place"], r["vp"]; mx = max(vp)
        win = (1.0 / vp.count(mx)) if vp[pl] == mx else 0.0
        if r.get("z") is not None: win = r["z"][pl]
        d[r["seed"]] = dict(win=win, vp=vp[pl], margin=vp[pl] - max(v for i, v in enumerate(vp) if i != pl))
    return d


def ms(x):
    n = len(x); m = sum(x) / n; v = sum((a - m) ** 2 for a in x) / (n - 1) if n > 1 else 0
    return m, math.sqrt(v / n)


def report():
    arms = {"U": load(f"{B}/b960-U-S2.jsonl"), "C": load(f"{B}/b960-C-S2.jsonl"), "W5f": load(REF + ".jsonl")}
    common = sorted(set.intersection(*(set(d) for d in arms.values())))
    print(f"paired seeds: {len(common)}")
    for a, d in arms.items():
        print(f"{a:4s} win {100 * ms([d[s]['win'] for s in common])[0]:5.1f} %  vp {ms([d[s]['vp'] for s in common])[0]:5.2f}  margin {ms([d[s]['margin'] for s in common])[0]:+5.2f}")
    for x, y in (("U", "C"), ("U", "W5f"), ("C", "W5f")):
        cells = []
        for k in ("win", "vp", "margin"):
            m, se = ms([(arms[x][s][k] - arms[y][s][k]) * (100 if k == "win" else 1) for s in common]); cells.append(f"{k} {m:+.2f} +- {se:.2f}")
        print(f"{x}-{y}: " + ", ".join(cells))


def main():
    if "--report" in sys.argv: report(); return 0
    arm = sys.argv[1]; workers = sys.argv[sys.argv.index("--workers") + 1] if "--workers" in sys.argv else "3"
    net = f"{U}/nets/{arm}/weights.t4w"; assert os.path.exists(net), net
    os.makedirs(B, exist_ok=True); rows = []
    for i, ref in enumerate(map(json.loads, open(REF + ".tables.jsonl"))):
        seats = list(ref["seats"]); s = seats[ref["place"]]
        assert s.startswith("mcts:net=" + W5F + ",sims=64/16,") and ref["seed"] == 1000000 + i
        seats[ref["place"]] = s.replace(W5F, net, 1)
        rows.append(dict(ref, id=f"b960-u256{arm}-{i}", seats=seats))
    assert len(rows) == 960
    tb, res = f"{B}/b960-{arm}-S2.tables.jsonl", f"{B}/b960-{arm}-S2.jsonl"
    open(tb, "w").writelines(json.dumps(r) + "\n" for r in rows)
    return subprocess.run(["nice", "-n", "10", BIN, "--tables", tb, "--out", res, "--workers", workers, "--bot-version", "9", "--no-support-trade",
                           "--game-timeout", "1200", "--max-decisions", "15000", "--rule-leadership-multi"],
                          env=dict(os.environ, TI4_MCTS_CARD_SET="te", TI4_REACH_CACHE="1"), stderr=open(res + ".log", "a")).returncode


sys.exit(main())
