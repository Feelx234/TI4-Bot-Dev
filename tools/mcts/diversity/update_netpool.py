#!/usr/bin/env python3
"""Daily refresh of the 'top' group of the net pool (docs/MCTS_GENERATOR_NETPOOL.md), from the win probabilities of the generated pool tables.

usage: update_netpool.py [--results R.jsonl ...] [--manifest M.json] [--min-games 300] [--top-n 3] [--last-games N] [--tick] [--hour 11] [--dry-run] [--no-refresh]

1. Reads the result lines (default /root/deploytmp/diversity/v5d/results.jsonl) of the pool tables: source == "netpool-4net", finished, no error, with `z` and
   `types`. Duplicate ids count once. A result line has the net name of every place in `types`; a net drawn into two seats of one game counts once PER SEAT.
2. Win probability of a net = mean over its seat-games of z[place] (z = 1 for the winner, a tie splits; 25 % = parity at a four-seat table), with the standard
   error sd/sqrt(n) over seat-games. The ranking uses ALL pool games (default) or the last --last-games games by seed (a sliding window; the seed order is the
   generation order). All pool games is the default: with ~2,000 games/h of 4 seats (see the doc) the daily top-3 decision has thousands of seat-games per net,
   and old games keep their information; caveat: a net's opponents are the pool mix of the time it played.
3. A net is rankable with >= --min-games seat-games (default 300). Fewer than --top-n rankable nets -> the top group is NOT changed (default top kept).
   Otherwise the best --top-n rankable nets (also nets that left the pool: they stay in the manifest with groups [] and rank from their past games) become the 'top' group.
4. Rewrites the manifest atomically (temp file + rename), writes a dated ranking file netpool-history/ranking-YYYYMMDD-HHMM.json next to it, prints the table,
   then runs netpool_manifest.py (adds the newest finished warm / scratch nets, copies their weights, keeps this top group). --no-refresh skips that.
The new manifest only affects tables generated AFTERWARDS (make_netpool.py reads it); tables already in tables.jsonl are fixed.
--tick (cron): act only when the Berlin clock hour is --hour (default 11) and the dated history of today does not exist yet; otherwise exit silently."""
import argparse, datetime, json, math, os, subprocess, sys
from zoneinfo import ZoneInfo

D = "/root/deploytmp/diversity"; HERE = os.path.dirname(os.path.abspath(__file__))
ap = argparse.ArgumentParser()
ap.add_argument("--results", action="append"); ap.add_argument("--manifest", default=f"{D}/nets/netpool.json")
ap.add_argument("--min-games", type=int, default=300); ap.add_argument("--top-n", type=int, default=3); ap.add_argument("--last-games", type=int, default=0)
ap.add_argument("--tick", action="store_true"); ap.add_argument("--hour", type=int, default=11)
ap.add_argument("--rating", choices=["flat", "opponent-fit"], default=None, help="default: env NETPOOL_RATING, else nets/netpool-rating.txt, else opponent-fit (rollback: echo flat > /root/deploytmp/diversity/nets/netpool-rating.txt); ranking rating (default flat = old behaviour); see docs/MCTS_LEAGUE_RATING.md")
ap.add_argument("--prior-sd", type=float, default=float(os.environ.get("NETPOOL_PRIOR_SD", "0.25")), help="opponent-fit shrinkage: Gaussian prior sd on net strengths toward the pool mean (0 = unshrunk fit)")
ap.add_argument("--recency-halflife-games", type=float, default=float(os.environ.get("NETPOOL_RECENCY_HALFLIFE_GAMES", "0")), help="0 = off (default); weight 0.5**(age/H), age in pool games by seed order")
ap.add_argument("--dry-run", action="store_true"); ap.add_argument("--no-refresh", action="store_true")
a = ap.parse_args()
sys.path.insert(0, HERE); import league_weights as LW
a.rating = a.rating or LW.default_rating(os.path.dirname(a.manifest))
now = datetime.datetime.now(ZoneInfo("Europe/Berlin"))
hist_dir = os.path.join(os.path.dirname(a.manifest), "netpool-history")
if a.tick:
    if now.hour != a.hour or any(f.startswith("ranking-" + now.strftime("%Y%m%d")) for f in (os.listdir(hist_dir) if os.path.isdir(hist_dir) else [])): sys.exit(0)

man = json.load(open(a.manifest)); nets = man["nets"]
kicked = man.get("kicked", {})   # kicked by netpool_tick.py (catastrophic): never ranked into the top group
games = {}
for path in a.results or [f"{D}/v5d/results.jsonl"]:
    for l in open(path):
        if '"netpool-4net"' not in l: continue
        try: r = json.loads(l)
        except Exception: continue
        if r.get("source") != "netpool-4net" or r.get("error") or not r.get("finished", True) or "z" not in r or "types" not in r: continue
        games[r["id"]] = (r["seed"], r["types"], r["z"])
gl = sorted(games.values())
if a.last_games: gl = gl[-a.last_games:]
st = {}
for _, types, z in gl:
    for p, n in enumerate(types): st.setdefault(n, []).append(z[p])
rating = {}
if a.rating != "flat" or a.recency_halflife_games > 0:
    gw = LW.game_weights(len(gl), a.recency_halflife_games)
    if a.rating == "opponent-fit":
        ref = {n: len(e["groups"]) for n, e in nets.items() if e["groups"]}
        rating = {n: (r["win_prob"], r["se"]) for n, r in LW.bt_fit([(t, z) for _, t, z in gl], gw, reference=ref, prior_sd=a.prior_sd or None).items()}
    else:
        xs, ww = {}, {}
        for i, (_, types, z) in enumerate(gl):
            for p, n in enumerate(types): xs.setdefault(n, []).append(z[p]); ww.setdefault(n, []).append(gw[i])
        rating = {n: LW.weighted_mean_se(xs[n], ww[n])[1:3] for n in xs}
rows = []
for n, v in st.items():
    k = len(v); m = sum(v) / k; se = math.sqrt(sum((x - m) ** 2 for x in v) / (k - 1) / k) if k > 1 else float("nan")
    if n in rating: m, se = rating[n]
    rows.append({"net": n, "seat_games": k, "win_prob": round(m, 4), "se": round(se, 4), "rankable": k >= a.min_games and n in nets and n not in kicked,
                 "groups_before": nets[n]["groups"] if n in nets else None})
rows.sort(key=lambda r: -r["win_prob"])
rk = [r for r in rows if r["rankable"]]
old_top = sorted(n for n, e in nets.items() if "top" in e["groups"])
new_top = [r["net"] for r in rk[:a.top_n]] if len(rk) >= a.top_n else None
print(f"{now:%Y-%m-%d %H:%M %Z}: {len(gl)} pool games" + (f" (last {a.last_games})" if a.last_games else "") + f", min {a.min_games} seat-games, top before: {old_top}")
print(f"{'net':30s} {'seat-games':>10s} {'win prob':>9s} {'SE':>7s}  rankable  groups")
for r in rows: print(f"{r['net']:30s} {r['seat_games']:10d} {100 * r['win_prob']:8.2f}% {100 * r['se']:6.2f}%  {str(r['rankable']):8s}  {r['groups_before']}")
if new_top is None: print(f"fewer than {a.top_n} rankable nets: top group kept = {old_top}")
else: print("top group now:", new_top)
if a.dry_run: sys.exit(0)

def atomic(path, obj):
    tmp = path + ".tmp"; json.dump(obj, open(tmp, "w"), indent=1); os.replace(tmp, path)
os.makedirs(hist_dir, exist_ok=True)
atomic(f"{hist_dir}/ranking-{now:%Y%m%d-%H%M}.json", {"at": now.isoformat(timespec="seconds"), "games": len(gl), "last_games": a.last_games, "min_games": a.min_games,
       "top_before": old_top, "top_after": new_top or old_top, "changed": new_top is not None and sorted(new_top) != old_top, "ranking": rows})
if new_top is not None:
    for n, e in nets.items():
        e["groups"] = [g for g in e["groups"] if g != "top"] + (["top"] if n in new_top else [])
    man["updated_top"] = now.isoformat(timespec="seconds"); atomic(a.manifest, man)
if not a.no_refresh:
    subprocess.run([sys.executable, f"{HERE}/netpool_manifest.py", "--out", a.manifest], check=True)
