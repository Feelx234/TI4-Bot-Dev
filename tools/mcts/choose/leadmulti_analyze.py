import json, os, sys, collections
sys.path.insert(0, "/root/deploytmp/distill")
import analyze_big as B
D="/root/deploytmp/rulebot-lead/results"; BB="/root/deploytmp/budget-build/results"
def path(row):
    for d in (D, BB):
        if os.path.exists(f"{d}/{row}.jsonl"): return f"{d}/{row}.jsonl"
    return f"{D}/{row}.jsonl"
B.path = path
def rows(row): return B.load(row)
def cmp(new, base, k):
    r = B.compare(new, base, ks=(k,))
    if not r or str(k) not in r: return None
    v = r[str(k)]
    print(f"{new} vs {base} n={v['n']}: win {100*v['new_share']:.1f} [{100*v['new_wilson'][0]:.1f},{100*v['new_wilson'][1]:.1f}] vs {100*v['base_share']:.1f}; d {100*v['d_share']:+.1f}+-{100*v['d_share_se']:.1f}; VP {v['new_vp']:.2f} vs {v['base_vp']:.2f} dVP {v['dvp']:+.2f}+-{v['dvp_se']:.2f}; P(imp) {100*v['p_improve']:.1f} [{100*v['p_improve_ci'][0]:.1f},{100*v['p_improve_ci'][1]:.1f}]")
    return v
def byfaction(new, base, k):
    N, Bs = rows(new), rows(base)
    acc = collections.defaultdict(lambda: [0, 0.0, 0.0])
    for s in set(N) & set(Bs):
        if s >= 1_000_000 + k: continue
        n, b = N[s], Bs[s]; p = n["place"]; f = n["factions"][p]
        a = acc[f]; a[0] += 1; a[1] += n["z"][p] - b["z"][p]; a[2] += n["vp"][p] - b["vp"][p]
    print("  by faction (d share pts / dVP): " + ", ".join(f"{f} {100*a[1]/a[0]:+.1f}/{a[2]/a[0]:+.2f} (n={a[0]})" for f, a in sorted(acc.items())))
def tokens(row, k, seat_only):
    R = rows(row); per = collections.defaultdict(float); games = 0; seatgames = 0; pts = 0
    for s, r in R.items():
        if s >= 1_000_000 + k or "lead" not in r: continue
        games += 1
        for seat, rd, n in r["lead"]:
            if seat_only and seat != r["place"]: continue
            per[min(rd, 9)] += n; pts += 1
    div = games
    print(f"  tokens/game by round {row} ({'tested seat' if seat_only else 'all seats'}): " + " ".join(f"R{i}:{per[i]/div:.2f}" for i in range(1, 10)) + f"  total {sum(per.values())/div:.2f}, purchase points/game {pts/div:.2f}")
def table(row, k):
    R = rows(row); n = 0; vp = 0.0; rd = 0.0; fin = 0
    for s, r in R.items():
        if s >= 1_000_000 + k: continue
        n += 1; vp += sum(r["vp"]); rd += r["round"]; fin += bool(r["finished"])
    print(f"  table {row} n={n}: total VP {vp/n:.2f}, rounds {rd/n:.2f}, finished {fin/n:.3f}, max-VP mean {sum(max(r['vp']) for s,r in R.items() if s<1_000_000+k)/n:.2f}")
if __name__ == "__main__":
    k = int(sys.argv[1])
    print("== 4a tested seat"); cmp("tested", "off", k); byfaction("tested", "off", k); tokens("off", k, True); tokens("tested", k, True)
    print("== 4c all four on"); table("off", k); table("all", k); tokens("off", k, False); tokens("all", k, False)
    # symmetric: seat share irrelevant (25% each); VP of seat p all-on vs all-off
    cmp("all", "off", k)
    print("== 4b opponents on"); cmp("net", "base_ns960", k); byfaction("net", "base_ns960", k); cmp("netprod", "base_ns960", k); cmp("netprod", "net", k)
