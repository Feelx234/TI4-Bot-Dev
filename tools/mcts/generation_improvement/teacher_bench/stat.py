#!/usr/bin/env python3
"""stat.py ARM [--root DIR] [--append-results] [--note TEXT] (docs/MCTS_GENERATION_TEACHER_BENCH.md)

Analyses every part of ROOT/<ARM> that has results:
  h2h       per game s = summed z of the two candidate seats (1 if a candidate seat wins; ties of the round cap split), win share = mean s
            (50 % = equal), 95 % interval: normal (1.96 sd/sqrt n) and percentile bootstrap (2,000 resamples of games); s.e.; mean VP of the
            candidate seats minus the baseline seats; sanity table by place pair and by faction (seat-level win rate of candidate vs baseline seats).
  rulebots  win % of the one candidate seat (rb-cand) and of the baseline on the same seeds/places (rb-base), paired per-seed difference with
            95 % interval, VP likewise.
  timing    CPU-s per game (user+sys of mcts_tables over the games of time.log) for all-candidate and all-baseline tables, and their ratio.
Cost in every part: per-seat search seconds per game from the TI4_MCTS_SPEED instrumentation (sum of wall_ns over kinds; index 12 of each
kind entry), by role, and the ratio candidate/baseline; plus CPU-s per game of the part from time.log.
--append-results appends one line per analysed arm to ROOT/RESULTS.md."""
import argparse, collections, datetime, json, os, random, zoneinfo

ROOT = "/root/deploytmp/generation-improvement/teacher-bench"


def load(path):
    out = {}
    if not os.path.exists(path):
        return []
    for l in open(path):
        try:
            r = json.loads(l)
        except json.JSONDecodeError:
            continue
        if r.get("z") is None or r.get("error") or not r.get("finished", True):
            continue
        out[r["id"]] = r
    return list(out.values())


def errors(path):
    if not os.path.exists(path):
        return 0
    n = 0
    for l in open(path):
        try:
            r = json.loads(l)
        except json.JSONDecodeError:
            n += 1; continue
        n += bool(r.get("error")) or r.get("z") is None
    return n


def mean_ci(xs):
    n = len(xs); m = sum(xs) / n
    sd = (sum((x - m) ** 2 for x in xs) / (n - 1)) ** 0.5 if n > 1 else float("nan")
    return m, sd / n ** 0.5, sd


def boot(xs, k=2000, seed=1):
    rng = random.Random(seed); n = len(xs)
    ms = sorted(sum(xs[rng.randrange(n)] for _ in range(n)) / n for _ in range(k))
    return ms[int(0.025 * k)], ms[int(0.975 * k) - 1]


def seat_search_s(r):
    """Search seconds per seat index (None for a non-MCTS seat); the speed list covers MCTS seats in seat order."""
    sp = r.get("speed"); seats = r["seats"]
    if not sp:
        return [None] * 4
    it = iter(sp); out = []
    for s in seats:
        if s.startswith("mcts:"):
            d = next(it, None)
            out.append(None if not d else sum(v[12] for v in d["kinds"].values()) / 1e9)
        else:
            out.append(None)
    return out


def cpu_per_game(pdir):
    p = os.path.join(pdir, "time.log")
    if not os.path.exists(p):
        return None, None
    wall = cpu = g = 0.0
    for l in open(p):
        f = l.split()
        if len(f) < 4:
            continue
        w = int(f[4].split("=")[1]) if len(f) > 4 else 1
        wall += float(f[0]) * min(w, max(1, int(f[3]))); cpu += float(f[1]) + float(f[2]); g += int(f[3])
    return (cpu / g if g else None), (wall / g if g else None)


def roles_of(r):
    return r.get("roles") or r.get("players")


def cost_by_role(rows):
    acc = collections.defaultdict(list)
    for r in rows:
        ss = seat_search_s(r)
        for q, role in enumerate(roles_of(r)):
            if ss[q] is not None:
                acc[role].append(ss[q])
    return {k: sum(v) / len(v) for k, v in acc.items()}


def h2h(rows, out):
    s, d = [], []
    by_place = collections.defaultdict(list)
    fac = collections.defaultdict(lambda: {"cand": [], "base": []})
    for r in rows:
        roles = roles_of(r); cs = [q for q in range(4) if roles[q] == "cand"]; bs = [q for q in range(4) if roles[q] == "base"]
        x = sum(r["z"][q] for q in cs); s.append(x)
        by_place[tuple(cs)].append(x)
        d.append(sum(r["vp"][q] for q in cs) / 2 - sum(r["vp"][q] for q in bs) / 2)
        for q in range(4):
            fac[r["factions"][q]][roles[q]].append(r["z"][q])
    m, se, sd = mean_ci(s); lo, hi = boot(s); vm, vse, _ = mean_ci(d)
    out.append(f"  h2h: n={len(s)} candidate win share {100 * m:.1f} % +- {196 * se:.1f} (95 %; s.e. {100 * se:.2f}; bootstrap {100 * lo:.1f}-{100 * hi:.1f}); "
               f"VP diff cand-base {vm:+.2f} +- {1.96 * vse:.2f}; per-game sd {sd:.3f} -> s.e. at 960 games {100 * sd / 960 ** .5:.2f} pp, at 3840 {100 * sd / 3840 ** .5:.2f} pp")
    for k, v in sorted(by_place.items()):
        mm, ss, _ = mean_ci(v) if len(v) > 1 else (sum(v) / len(v), float("nan"), 0)
        out.append(f"    candidate at places {k}: n={len(v)} share {100 * mm:.1f} % +- {196 * ss:.1f}")
    out.append("    faction: seat-games cand / base, win % cand / base")
    for f, v in sorted(fac.items()):
        c, b = v["cand"], v["base"]
        out.append(f"      {f:10s} {len(c):4d} / {len(b):4d}   {100 * sum(c) / max(1, len(c)):5.1f} / {100 * sum(b) / max(1, len(b)):5.1f}")
    return {"n": len(s), "share": m, "se": se, "lo": lo, "hi": hi, "vp": vm, "vp_ci": 1.96 * vse, "sd": sd}


def rulebots(cand, base, out):
    bc = {r["seed"]: r for r in cand}; bb = {r["seed"]: r for r in base}
    wc = [r["z"][r["place"]] for r in cand]; wb = [r["z"][r["place"]] for r in base]
    common = sorted(set(bc) & set(bb))
    dw = [bc[k]["z"][bc[k]["place"]] - bb[k]["z"][bb[k]["place"]] for k in common]
    dv = [bc[k]["vp"][bc[k]["place"]] - bb[k]["vp"][bb[k]["place"]] for k in common]
    res = {"n_cand": len(wc), "n_base": len(wb), "n_paired": len(common)}
    if wc: res["win_cand"] = sum(wc) / len(wc)
    if wb: res["win_base"] = sum(wb) / len(wb)
    if len(common) > 1:
        m, se, _ = mean_ci(dw); vm, vse, _ = mean_ci(dv)
        res.update(diff=m, diff_ci=1.96 * se, vp=vm, vp_ci=1.96 * vse)
        out.append(f"  rulebots: candidate {100 * res['win_cand']:.1f} % (n={len(wc)}), baseline {100 * res['win_base']:.1f} % (n={len(wb)}) vs 3 rule bots v10 (parity 25 %); "
                   f"paired diff {100 * m:+.1f} +- {196 * se:.1f} pp over {len(common)} seeds; VP {vm:+.2f} +- {1.96 * vse:.2f}")
    return res


def main():
    ap = argparse.ArgumentParser(); ap.add_argument("arm"); ap.add_argument("--root", default=ROOT)
    ap.add_argument("--append-results", action="store_true"); ap.add_argument("--note", default="")
    ap.add_argument("--interim", action="store_true", help="interim look: no EXTEND mark, stat.json not written (stat-interim.json instead)")
    ap.add_argument("--cost-ratio", type=float, default=None, help="override the cost ratio printed in RESULTS.md (e.g. from a timing arm)")
    a = ap.parse_args()
    adir = os.path.join(a.root, a.arm); meta = json.load(open(os.path.join(adir, "arm.json")))
    out = [f"arm {a.arm}: candidate `{meta.get('candidate_key')}` vs baseline `{meta.get('baseline_key')}`" + (f"; env {meta['env']}" if meta.get("env") else "")
           + (f"; leader = {meta['leader']['net']}" if meta.get("leader") else "")]
    parts = {p: load(os.path.join(adir, p, "results.jsonl")) for p in meta["parts"]}
    res = {}
    for p, rows in parts.items():
        if not rows:
            continue
        cpu, wall = cpu_per_game(os.path.join(adir, p)); cr = cost_by_role(rows)
        e = errors(os.path.join(adir, p, "results.jsonl"))
        out.append(f"  [{p}] {len(rows)}/{meta['parts'][p]['games']} finished, {e} error/unfinished lines; CPU-s/game {cpu if cpu is None else round(cpu, 1)} (worker-wall-s/game {wall if wall is None else round(wall, 1)}); "
                   "search-s per seat-game: " + ", ".join(f"{k} {v:.2f}" for k, v in sorted(cr.items())))
        res[p] = {"cpu": cpu, "cost": cr}
    summary = {}
    if parts.get("h2h"):
        summary["h2h"] = h2h(parts["h2h"], out)
        c = res["h2h"]["cost"]
        if c.get("base"): summary["h2h"]["ratio"] = c.get("cand", 0) / c["base"]
    if parts.get("rb-cand") or parts.get("rb-base"):
        summary["rb"] = rulebots(parts.get("rb-cand", []), parts.get("rb-base", []), out)
    if parts.get("time-cand") and parts.get("time-base"):
        cc, cb = res["time-cand"], res["time-base"]
        sc = cc["cost"].get("cand"); sb = cb["cost"].get("base")
        summary["timing"] = {"cpu_cand": cc["cpu"], "cpu_base": cb["cpu"], "search_cand": sc, "search_base": sb}
        r1 = cc["cpu"] / cb["cpu"] if cc["cpu"] and cb["cpu"] else float("nan"); r2 = sc / sb if sc and sb else float("nan")
        out.append(f"  timing: CPU-s/game all-candidate {cc['cpu']:.1f} vs all-baseline {cb['cpu']:.1f} (ratio {r1:.2f}); search-s per seat-game {sc:.2f} vs {sb:.2f} (ratio {r2:.2f})")
        summary["timing"]["ratio_cpu"] = r1; summary["timing"]["ratio_search"] = r2
    print("\n".join(out))
    json.dump({"arm": a.arm, "summary": summary, "parts": {p: len(v) for p, v in parts.items()}}, open(os.path.join(adir, "stat-interim.json" if a.interim else "stat.json"), "w"), indent=1, default=str)
    if a.append_results:
        today = datetime.datetime.now(zoneinfo.ZoneInfo("Europe/Berlin")).strftime("%Y-%m-%d %H:%M")
        rng = "; ".join(f"{p} {','.join(f'{x[0]}-{x[1]}' for x in v['seed_ranges'])}" for p, v in meta["parts"].items())
        bits = [f"| {a.arm} | {rng} "]
        h = summary.get("h2h")
        bits.append(f"| {h['n']} | {100 * h['share']:.1f} % +- {196 * h['se']:.1f} | {h['vp']:+.2f} +- {h['vp_ci']:.2f} " if h else "| - | - | - ")
        rb = summary.get("rb")
        bits.append(f"| {rb['n_paired']} seeds: cand {100 * rb['win_cand']:.1f} % / base {100 * rb['win_base']:.1f} %, diff {100 * rb['diff']:+.1f} +- {100 * rb['diff_ci']:.1f} pp " if rb and "diff" in rb else "| - ")
        ratio = a.cost_ratio if a.cost_ratio is not None else (h or {}).get("ratio")
        tm = summary.get("timing")
        if tm: bits.append(f"| CPU/game {tm['cpu_cand']:.1f} vs {tm['cpu_base']:.1f} s (x{tm['ratio_cpu']:.2f}), search/seat x{tm['ratio_search']:.2f} ")
        else: bits.append(f"| search/seat x{ratio:.2f} " if ratio else "| - ")
        note = a.note
        if h and not a.interim and h["n"] < 3840 and h["share"] - 0.5 >= 2 * h["se"]:
            note = ("EXTEND (beyond +2 s.e.) " + note).strip()
        bits.append(f"| {today} Berlin | {note} |\n")
        rp = os.path.join(a.root, "RESULTS.md")
        if not os.path.exists(rp):
            open(rp, "w").write("# Teacher bench results (branch mcts-generation-improvement-teacher-head-to-head-1; docs/MCTS_GENERATION_TEACHER_BENCH.md)\n\n"
                                "| arm | seeds | h2h games | candidate win share (95 %) | VP diff cand-base | rule-bot paired (cand vs base seat) | cost ratio cand/base | date | note |\n"
                                "|---|---|---|---|---|---|---|---|---|\n")
        open(rp, "a").write("".join(bits))


if __name__ == "__main__":
    main()
