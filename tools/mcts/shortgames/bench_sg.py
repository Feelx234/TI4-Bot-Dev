#!/usr/bin/env python3
"""docs/MCTS_SHORTGAMES.md, stage B: the plain bench (one net seat at sims=64/16 vs three v9 rule bots, S2 flags) of the arm nets.

    bench_sg.py ARM [--n 960|2000] [--workers 4]   ARM in S, C1, C2, W5f -> /root/deploytmp/shortgames-target/bench/b<n>-ARM.jsonl (resumable by table id)
    bench_sg.py --report [--n 960|2000]

Tables 0-959 = the tables of b960-w5f-S2 (seeds 1,000,000.., place (i/24)%4) with only the net path replaced; 960-1999 continue the same pattern.
Fixed binary /root/deploytmp/diversity/bin/mcts_tables = the reference's binary (own-seat split OFF), so W5f's stored b960-w5f-S2 is the
matched W5f reference for 0-959 (W5f is run only on 960-1999). The arm nets are 22-kind (expanded W5f); with the split off they play the fused kinds.
Metrics per game from the result line: net win (z), end round, net VP after rounds 2-5 (vp_end), final VP, margin, seconds."""
import json, math, os, subprocess, sys
O = "/root/deploytmp/shortgames-target"; B = f"{O}/bench"; W5F = "/root/deploytmp/reach/nets/reach-w5f/weights.t4w"
REF = "/root/deploytmp/diversity/loop5d/b960-w5f-S2"; BIN = "/root/deploytmp/diversity/bin/mcts_tables"
NETS = {"S": f"{O}/nets/S/weights.t4w", "C1": f"{O}/nets/C1/weights.t4w", "C2": f"{O}/nets/C2/weights.t4w", "W5f": W5F}


def load(p):
    d = {}
    if not os.path.exists(p): return d
    for l in open(p):
        try: r = json.loads(l)
        except Exception: continue
        if r.get("error") or not r.get("finished", True) or "vp" not in r or "place" not in r: continue
        pl, vp = r["place"], r["vp"]; mx = max(vp); rd = r["round"]
        win = r["z"][pl] if r.get("z") is not None else ((1.0 / vp.count(mx)) if vp[pl] == mx else 0.0)
        ve = r.get("vp_end") or []
        after = {k: (ve[k - 1][pl] if k < rd and k - 1 < len(ve) else vp[pl]) for k in (2, 3, 4, 5)}
        d[r["seed"]] = dict(win=win, vp=vp[pl], margin=vp[pl] - max(v for i, v in enumerate(vp) if i != pl), round=rd, secs=r.get("seconds", 0.0),
                            **{f"win_by{k}": win * (rd <= k) for k in (5, 6, 7)}, **{f"end_by{k}": float(rd <= k) for k in (5, 6, 7)},
                            **{f"vp_r{k}": v for k, v in after.items()})
    return d


def arm_results(arm, n):
    d = load(f"{B}/b2000-{arm}.jsonl")
    if arm == "W5f": d.update(load(REF + ".jsonl"))
    return {s: v for s, v in d.items() if s < 1000000 + n}


def ms(x):
    n = len(x); m = sum(x) / n; v = sum((a - m) ** 2 for a in x) / (n - 1) if n > 1 else 0
    return m, math.sqrt(v / n)


KEYS = ["win", "win_by5", "win_by6", "win_by7", "end_by5", "end_by6", "end_by7", "round", "vp_r2", "vp_r3", "vp_r4", "vp_r5", "vp", "margin", "secs"]
PCT = {"win", "win_by5", "win_by6", "win_by7", "end_by5", "end_by6", "end_by7"}


def report(n):
    arms = {a: arm_results(a, n) for a in NETS}; arms = {a: d for a, d in arms.items() if d}
    common = sorted(set.intersection(*(set(d) for d in arms.values())))
    print(f"paired seeds: {len(common)} (arms {list(arms)})")
    print("metric".ljust(9) + "".join(a.rjust(8) for a in arms))
    for k in KEYS:
        f = 100 if k in PCT else 1
        print(k.ljust(9) + "".join(f"{f * ms([d[s][k] for s in common])[0]:8.2f}" for d in arms.values()))
    for a in arms:
        sh = [s for s in common if arms[a][s]["round"] <= 6]; lo = [s for s in common if arms[a][s]["round"] > 6]
        print(f"{a}: win within own games ended <= 6: {100 * ms([arms[a][s]['win'] for s in sh])[0]:.1f} % (n {len(sh)}), > 6: {100 * ms([arms[a][s]['win'] for s in lo])[0]:.1f} % (n {len(lo)})")
    for x, y in (("S", "C1"), ("S", "W5f"), ("C1", "W5f"), ("C2", "C1"), ("C2", "W5f"), ("S", "C2")):
        if x in arms and y in arms:
            cells = []
            for k in KEYS:
                f = 100 if k in PCT else 1
                m, se = ms([(arms[x][s][k] - arms[y][s][k]) * f for s in common]); cells.append(f"{k} {m:+.2f}+-{se:.2f}")
            print(f"{x}-{y}: " + ", ".join(cells))


def main():
    n = int(sys.argv[sys.argv.index("--n") + 1]) if "--n" in sys.argv else 960
    if "--report" in sys.argv: report(n); return 0
    arm = sys.argv[1]; workers = sys.argv[sys.argv.index("--workers") + 1] if "--workers" in sys.argv else "4"
    net = NETS[arm]; assert os.path.exists(net), net
    os.makedirs(B, exist_ok=True); ref = [json.loads(l) for l in open(REF + ".tables.jsonl")]; rows = []
    for i in range(960 if arm == "W5f" else 0, n):
        p = (i // 24) % 4; seats = ["rule"] * 4
        seats[p] = f"mcts:net={net},sims=64/16,m=8,gumbel=0,lead=product,hgate=1,reach=1"
        if i < 960: assert ref[i]["seed"] == 1000000 + i and ref[i]["place"] == p and ref[i]["seats"][p] == seats[p].replace(net, W5F, 1)
        rows.append({"id": f"sg-{arm}-{i}", "seed": 1000000 + i, "place": p, "seats": seats, "players": ["x"] * 4, "group": "a", "mine": [p]})
    tb, res = f"{B}/b2000-{arm}.tables.jsonl", f"{B}/b2000-{arm}.jsonl"
    open(tb, "w").writelines(json.dumps(r) + "\n" for r in rows)
    return subprocess.run(["nice", "-n", "10", BIN, "--tables", tb, "--out", res, "--workers", workers, "--bot-version", "9", "--no-support-trade",
                           "--game-timeout", "1200", "--max-decisions", "15000", "--rule-leadership-multi"],
                          env=dict(os.environ, TI4_MCTS_CARD_SET="te", TI4_REACH_CACHE="1"), stderr=open(res + ".log", "a")).returncode


sys.exit(main())
