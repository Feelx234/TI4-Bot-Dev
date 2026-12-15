#!/usr/bin/env python3
"""Hourly league tick of the four-net pool generator (docs/MCTS_GENERATOR_NETPOOL.md, section "Hourly tick").

usage: netpool_tick.py [--dry-run] [--manifest M] [--tables T] [--results R] [--min-unplayed 3000] [--batch 2000] [--replace-batch 2000] [--tv 0.05]
                       [--no-enter] [--no-kick] [--no-topup] [--no-monitor-write] ...   (cron: see the doc; `--dry-run` prints every action and touches nothing)

One tick = ENTER -> MONITOR -> KICK -> TOP-UP, and at most ONE generator restart, only when the tables file changed.
 1 ENTER    netpool_manifest.py logic (newest finished warm/scratch scheduler nets: run.out `ok in` or runs.jsonl status ok; stable weight copies;
            top group and kicked list kept). If the pool slots change, the manifest is rewritten (atomic).
 2 MONITOR  per net over the pool games (source netpool-4net, finished, no error, dedup by id): seat-games, win probability +- SE over all games and over the last
            24 h, mean VP, error/timeout rate of the tables containing the net, tables still queued; the newest net is marked `>>`. Appended to netpool-monitor.log,
            written to netpool-status.json. results.jsonl lines carry no time stamp: the 24 h window uses the byte offsets of the ticks' own marks (netpool-tick-state.json).
 3 KICK     a net in the pool is kicked (groups [], manifest key "kicked": {name: reason/date/numbers}; weights stay on disk) when, with >= 300 seat-games,
            win probability < 15 % and its 95 % upper bound < 20 %, or its error rate >= 5x the error rate of the pool tables WITHOUT it (floor: 1 error per pool table
            count) with >= 10 errors. Loud log lines + netpool-ALERT.txt. The pool never goes below 3 distinct nets by kicks.
 4 TOP-UP   (--schedule plain, the default since 2026-11-30: new tables via make_netpool.py --uniform, plain 256/64 key, and an unplayed tail with any
            other schedule is replaced first.) unplayed = table ids without a result line. (a) manifest changed: total-variation distance between the seat shares of the unplayed tail and the current
            slots >= --tv (default 0.05) -> REPLACE: drop every unplayed table, append a fresh --replace-batch; (b) else unplayed < --min-unplayed -> append --batch tables;
            (c) else nothing, and NO restart. A change is applied as: make the batch (make_netpool.py --after) -> stop the generator (kill ONLY the python gen_v5d.py pid,
            pkill -TERM the mcts_tables binary, wait) -> replace_tail.py logic on the FINAL results -> hard-link backup tables.bak-tick-<time> (old backup deleted) ->
            atomic rename -> relaunch (cwd/env of the old wrapper, resumeNN.log).
Only the live tables file (/root/deploytmp/diversity/v5d/tables.jsonl) is ever restarted; any other --tables path (tests) skips the process steps."""
import argparse, collections, datetime, fcntl, glob, json, math, os, re, subprocess, sys, tempfile, time
from zoneinfo import ZoneInfo

D = "/root/deploytmp/diversity"; V = os.environ.get("NETPOOL_TICK_V", f"{D}/v5d")   # NETPOOL_TICK_V / NETPOOL_TICK_WRAPPER: test hooks only (simulated generator in a temp dir)
WRAPNAME = os.environ.get("NETPOOL_TICK_WRAPPER", "gen_v5d.py"); HERE = os.path.dirname(os.path.abspath(__file__))
ap = argparse.ArgumentParser()
ap.add_argument("--dry-run", action="store_true"); ap.add_argument("--manifest", default=f"{D}/nets/netpool.json")
ap.add_argument("--tables", default=f"{V}/tables.jsonl"); ap.add_argument("--results", default=f"{V}/results.jsonl")
ap.add_argument("--min-unplayed", type=int, default=3000, help="append when fewer tables are unplayed (about 2.5 h of work at 1,100-1,300 games/h)")
ap.add_argument("--batch", type=int, default=2000)
ap.add_argument("--schedule", choices=["plain", "adaptive-even-seeds"], default="plain",
                help="search schedule of new tables. plain (user 2026-11-30): every table and kind at 256/64, no kb= suffix (make_netpool.py --uniform); "
                     "adaptive-even-seeds: the old mix (even seeds kb=...@16/4 minor kinds). An unplayed tail with the other schedule is replaced")
ap.add_argument("--replace-batch", type=int, default=2000, help="never below 1,500 (a replace leaves only the new batch unplayed)")
ap.add_argument("--tv", type=float, default=0.05, help="total-variation distance tail seat shares vs current slots that counts as 'mostly old-pool'")
ap.add_argument("--no-enter", action="store_true"); ap.add_argument("--no-kick", action="store_true"); ap.add_argument("--no-topup", action="store_true")
ap.add_argument("--no-monitor-write", action="store_true", help="print the monitor table only (no log/status/state)")
ap.add_argument("--kick-min-games", type=int, default=300); ap.add_argument("--kick-winprob", type=float, default=0.15); ap.add_argument("--kick-upper", type=float, default=0.20)
ap.add_argument("--kick-err-factor", type=float, default=5.0); ap.add_argument("--kick-min-errors", type=int, default=10); ap.add_argument("--min-pool-nets", type=int, default=3)
ap.add_argument("--rating", choices=["flat", "opponent-fit"], default=None, help="default: env NETPOOL_RATING, else nets/netpool-rating.txt, else opponent-fit (rollback: echo flat > /root/deploytmp/diversity/nets/netpool-rating.txt); rating behind the win_prob/se columns and status json (default flat = the old per-seat-game mean; the kick rule always uses flat)")
ap.add_argument("--prior-sd", type=float, default=float(os.environ.get("NETPOOL_PRIOR_SD", "0.25")), help="opponent-fit shrinkage: Gaussian prior sd on net strengths toward the pool mean (0 = unshrunk fit)")
ap.add_argument("--recency-halflife-games", type=float, default=float(os.environ.get("NETPOOL_RECENCY_HALFLIFE_GAMES", "0")), help="0 = off (default). Weights a game by 0.5**(age/H), age in pool games (file order); applies to --rating flat and opponent-fit")
ap.add_argument("--stop-wait", type=int, default=600, help="seconds to wait for the generator to stop after SIGTERM")
ap.add_argument("--launch-wait", type=int, default=90, help="seconds to wait before checking that the relaunched generator runs")
ap.add_argument("--gen-cwd", default="/root/wt/core-mcts-hung-games-1"); ap.add_argument("--min-free-gb", type=float, default=10.5)
a = ap.parse_args()
sys.path.insert(0, HERE); import league_weights as LW
a.rating = a.rating or LW.default_rating(os.path.dirname(a.manifest))
NETS = os.path.dirname(a.manifest); STATE = f"{NETS}/netpool-tick-state.json"; LOG = f"{NETS}/netpool-monitor.log"
STATUS = f"{NETS}/netpool-status.json"; ALERT = f"{NETS}/netpool-ALERT.txt"; LOCK = f"{NETS}/netpool-tick.lock"
NOW = datetime.datetime.now(ZoneInfo("Europe/Berlin")); STAMP = NOW.strftime("%Y-%m-%d %H:%M %Z")
LIVE = os.path.realpath(a.tables) == os.path.realpath(f"{V}/tables.jsonl")
DRY = a.dry_run
out_lines = []   # the tick's own log block (also appended to LOG)
def say(*x):
    s = " ".join(str(i) for i in x); out_lines.append(s); print(s, flush=True)
def do(msg):
    say(("DRY-RUN would: " if DRY else "DO: ") + msg)
def atomic(path, obj):
    tmp = path + ".tmp"; json.dump(obj, open(tmp, "w"), indent=1); os.replace(tmp, path)
alerts = []
def alert(msg):
    alerts.append(msg); say("!!! ALERT !!! " + msg)

if not DRY:
    os.makedirs(NETS, exist_ok=True); lock = open(LOCK, "w")
    try: fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
    except OSError: print("another tick is running; exit"); sys.exit(0)

say(f"=== netpool tick {STAMP}{' (DRY RUN)' if DRY else ''} ===")

# ---------------------------------------------------------------- 1 ENTER
def manifest_sig(man):
    return sorted((n, tuple(e["groups"])) for n, e in man["nets"].items() if e["groups"])
def load_manifest(): return json.load(open(a.manifest))
man = load_manifest()
if not a.no_enter:
    r = subprocess.run([sys.executable, f"{HERE}/netpool_manifest.py", "--out", a.manifest, "--dry-run", "--print-json"], capture_output=True, text=True)
    if r.returncode: alert("netpool_manifest.py --dry-run failed: " + r.stderr.strip()[-300:])
    else:
        cand = next((json.loads(l[len("MANIFEST_JSON "):]) for l in r.stdout.splitlines() if l.startswith("MANIFEST_JSON ")), None)
        if cand and manifest_sig(cand) != manifest_sig(man):
            before = {n for n, e in man["nets"].items() if e["groups"]}; after = {n for n, e in cand["nets"].items() if e["groups"]}
            say(f"ENTER: pool changes, enters {sorted(after - before)}, leaves {sorted(before - after)}")
            if DRY:
                do("run netpool_manifest.py (weight copies + manifest rewrite): " + "; ".join(l for l in r.stdout.splitlines() if l.startswith("copy ")))
                man = cand
            else:
                r2 = subprocess.run([sys.executable, f"{HERE}/netpool_manifest.py", "--out", a.manifest], capture_output=True, text=True)
                if r2.returncode: alert("netpool_manifest.py failed: " + r2.stderr.strip()[-300:])
                else: say(r2.stdout.strip()); man = load_manifest()
        else: say("ENTER: pool unchanged")
nets = man["nets"]; kicked = man.get("kicked", {})
def slots_of(m): return [n for n, e in m["nets"].items() for _ in e["groups"]]
slots = slots_of(man)
newest = max((n for n, e in nets.items() if e["groups"] and e.get("date")), key=lambda n: nets[n]["date"], default=None)

# ---------------------------------------------------------------- one scan of results.jsonl
ID = re.compile(r'"id": ?"([^"]+)"')
state = {}
try: state = json.load(open(STATE))
except Exception: pass
marks = state.get("marks", [])
def mark_before(hours):
    """Latest mark at least `hours` old; else the oldest mark (partial window); else None."""
    old = [m for m in marks if (NOW - datetime.datetime.fromisoformat(m["t"])).total_seconds() >= hours * 3600]
    return (old[-1], True) if old else ((marks[0], False) if marks else (None, False))
w24, w24_full = mark_before(24)
w24_off = w24["bytes"] if w24 else None
done = set(); games = {}; err_tables = {}; size = os.path.getsize(a.results)
with open(a.results, "rb") as f:
    pos = 0
    for raw in f:
        off = pos; pos += len(raw)
        if off >= size: break   # lines appended during the scan belong to the next tick's window
        l = raw.decode("utf-8", "replace")
        m = ID.search(l)
        if m: done.add(m.group(1))
        if '"netpool-4net"' not in l: continue
        try: r = json.loads(l)
        except Exception: continue
        if r.get("source") != "netpool-4net" or "id" not in r or r["id"] in games: continue
        bad = bool(r.get("error")) or not r.get("finished", True) or "z" not in r
        games[r["id"]] = {"seed": r.get("seed"), "types": r.get("types"), "z": r.get("z"), "vp": r.get("vp"), "bad": bad, "off": off}
n_pool = len(games); n_bad = sum(g["bad"] for g in games.values())
def stats(sel):
    """-> {net: dict}: seat-games, win prob/SE, mean VP over finished games in `sel`; tables/errors containing the net."""
    st = collections.defaultdict(lambda: {"z": [], "vp": [], "tables": 0, "errors": 0})
    for g in sel:
        if not g["types"]: continue
        for n in set(g["types"]):
            st[n]["tables"] += 1; st[n]["errors"] += g["bad"]
        if g["bad"]: continue
        for p, n in enumerate(g["types"]):
            st[n]["z"].append(g["z"][p]); st[n]["vp"].append(g["vp"][p] if g.get("vp") else float("nan"))
    res = {}
    for n, s in st.items():
        k = len(s["z"]); m = sum(s["z"]) / k if k else float("nan")
        se = math.sqrt(sum((x - m) ** 2 for x in s["z"]) / (k - 1) / k) if k > 1 else float("nan")
        vps = [x for x in s["vp"] if x == x]
        res[n] = {"seat_games": k, "win_prob": m, "se": se, "mean_vp": sum(vps) / len(vps) if vps else float("nan"), "tables": s["tables"], "errors": s["errors"]}
    return res
all_g = list(games.values()); S_all = stats(all_g)
S_rate = S_all
if a.rating != "flat" or a.recency_halflife_games > 0:
    # docs/MCTS_LEAGUE_RATING.md: optional rating for the win_prob / se columns (kick rule stays on flat S_all); off by default = S_all unchanged
    good = [g for g in all_g if not g["bad"] and g["types"]]; gw = LW.game_weights(len(good), a.recency_halflife_games)
    S_rate = {n: dict(v) for n, v in S_all.items()}
    if a.rating == "opponent-fit":
        ref = collections.Counter(n for m_, e_ in nets.items() for n in [m_] * len(e_["groups"]))
        fit = LW.bt_fit([(g["types"], g["z"]) for g in good], gw, reference=dict(ref), prior_sd=a.prior_sd or None)
        for n, v in fit.items(): S_rate.setdefault(n, {"seat_games": v["seat_games"], "mean_vp": float("nan"), "tables": 0, "errors": 0}).update(win_prob=v["win_prob"], se=v["se"], lcb_win_prob=v["lcb_win_prob"], strength=v["strength"])
    else:
        xs = collections.defaultdict(list); ww = collections.defaultdict(list)
        for i, g in enumerate(good):
            for p_, n in enumerate(g["types"]): xs[n].append(g["z"][p_]); ww[n].append(gw[i])
        for n in xs:
            _, m_, se_, _ = LW.weighted_mean_se(xs[n], ww[n]); S_rate[n].update(win_prob=m_, se=se_)
S_24 = stats([g for g in all_g if w24_off is not None and g["off"] >= w24_off]) if w24_off is not None else {}
# queued tables (unplayed, still in tables.jsonl)
unplayed = []; ntab = 0
for l in open(a.tables):
    ntab += 1
    m = ID.search(l)
    if m and m.group(1) not in done: unplayed.append(json.loads(l))
queued = collections.Counter(n for t in unplayed for n in set(t.get("types") or []))
queued_seats = collections.Counter(n for t in unplayed for n in (t.get("types") or []))

# ---------------------------------------------------------------- 2 MONITOR
def pc(x, w=6): return f"{100 * x:{w}.2f}%" if x == x else " " * (w - 3) + "n/a"
pool_err = n_bad / n_pool if n_pool else 0.0
win_h = f"{(NOW - datetime.datetime.fromisoformat(w24['t'])).total_seconds() / 3600:.1f} h" if w24 else "no mark yet"
say(f"MONITOR: {n_pool} pool games ({n_bad} error/timeout = {100 * pool_err:.3f} %), tables {ntab}, unplayed {len(unplayed)}, 24 h window since mark {w24['t'] if w24 else '-'} "
    f"({win_h}{'' if w24_full or not w24 else ', PARTIAL: history is shorter than 24 h'})")
say(f"   {'net':28s} {'groups':14s} {'seat-g':>7s} {'win all':>8s} {'+-SE':>7s} {'seat-g24':>8s} {'win 24h':>8s} {'+-SE':>7s} {'VP':>5s} {'err/tab':>9s} {'err%':>6s} {'queued':>6s}")
rows = []
names = sorted(set(S_all) | {n for n, e in nets.items() if e["groups"]}, key=lambda n: (not nets.get(n, {}).get("groups"), -(S_all[n]["win_prob"] if S_all.get(n, {}).get("seat_games") else 0)))
for n in names:
    s = S_rate.get(n, {"seat_games": 0, "win_prob": float("nan"), "se": float("nan"), "mean_vp": float("nan"), "tables": 0, "errors": 0}); s24 = S_24.get(n)
    e = nets.get(n, {"groups": [], "retired": True}); tag = "KICKED" if n in kicked else ("retired" if not e["groups"] else "+".join(e["groups"]))
    er = s["errors"] / s["tables"] if s["tables"] else 0.0
    row = {"net": n, "newest": n == newest, "groups": e["groups"], "status": tag, "seat_games": s["seat_games"], "win_prob": s["win_prob"], "se": s["se"],
           "seat_games_24h": s24["seat_games"] if s24 else None, "win_prob_24h": s24["win_prob"] if s24 else None, "se_24h": s24["se"] if s24 else None,
           "lcb_win_prob": s.get("lcb_win_prob"), "strength": s.get("strength"), "mean_vp": s["mean_vp"], "tables": s["tables"], "errors": s["errors"], "error_rate": er, "queued_unplayed_tables": queued.get(n, 0), "queued_unplayed_seats": queued_seats.get(n, 0)}
    rows.append(row)
    say(f"{'>>' if n == newest else '  '} {n:28s} {tag:14s} {s['seat_games']:7d} {pc(s['win_prob'], 7)} {pc(s['se'])} {s24['seat_games'] if s24 else 0:8d} "
        f"{pc(s24['win_prob'], 7) if s24 else '    n/a'} {pc(s24['se']) if s24 else '   n/a'} {s['mean_vp']:5.2f} {s['errors']:4d}/{s['tables']:<4d} {100 * er:5.2f}% {queued.get(n, 0):6d}")

# ---------------------------------------------------------------- 3 KICK
kick_now = []
if not a.no_kick:
    for n, e in nets.items():
        if not e["groups"] or n in kicked: continue
        s = S_all.get(n); why = None
        if not s or s["seat_games"] < a.kick_min_games: continue
        upper = s["win_prob"] + 1.96 * s["se"]
        rest_t = n_pool - s["tables"]; rest_e = n_bad - s["errors"]
        base = max(rest_e / rest_t if rest_t else 0.0, 1.0 / max(n_pool, 1))
        er = s["errors"] / s["tables"] if s["tables"] else 0.0
        if s["win_prob"] < a.kick_winprob and upper < a.kick_upper:
            why = f"win probability {100 * s['win_prob']:.2f} % +- {100 * s['se']:.2f} (95 % upper {100 * upper:.2f} %) over {s['seat_games']} seat-games; fair 25 %"
        elif s["errors"] >= a.kick_min_errors and er >= a.kick_err_factor * base:
            why = f"error/timeout rate {100 * er:.2f} % ({s['errors']}/{s['tables']} tables) >= {a.kick_err_factor:g}x the rest of the pool ({100 * base:.3f} %)"
        if why: kick_now.append((n, why, s, upper, er))
    left = {n for n, e in nets.items() if e["groups"]} - {k[0] for k in kick_now}
    if kick_now and len(left) < a.min_pool_nets:
        alert(f"would kick {[k[0] for k in kick_now]} but the pool would keep only {len(left)} nets (< {a.min_pool_nets}); NOT kicked, look at it by hand")
        kick_now = []
if not kick_now: say(f"KICK: no net kicked (rule: >= {a.kick_min_games} seat-games and win < {100 * a.kick_winprob:g} % with 95 % upper < {100 * a.kick_upper:g} %, or errors >= {a.kick_err_factor:g}x rest of pool with >= {a.kick_min_errors})")
for n, why, s, upper, er in kick_now:
    q = queued.get(n, 0)
    alert(f"KICKED {n}: {why}. {q} unplayed queued tables contain it ({queued_seats.get(n, 0)} seats); the top-up of this tick replaces the unplayed tail")
    if not DRY:
        m2 = load_manifest(); e = m2["nets"][n]
        m2.setdefault("kicked", {})[n] = {"date": NOW.isoformat(timespec="seconds"), "reason": why, "groups_before": e["groups"], "seat_games": s["seat_games"], "win_prob": round(s["win_prob"], 4),
                                          "se": round(s["se"], 4), "upper95": round(upper, 4), "error_rate": round(er, 5), "queued_unplayed_tables": q}
        e["groups"] = []; e["retired"] = True; e["kicked"] = True; m2["kicked_at"] = NOW.isoformat(timespec="seconds"); atomic(a.manifest, m2)
    else:
        do(f"write kicked entry for {n} into {a.manifest}, groups [] (weights stay)")
if kick_now:
    man = load_manifest() if not DRY else man
    if DRY:
        for n, *_ in kick_now: man["nets"][n]["groups"] = []
    nets = man["nets"]; slots = slots_of(man)

# ---------------------------------------------------------------- 4 TOP-UP
def tv_distance():
    exp = collections.Counter(slots); ne = sum(exp.values())
    obs = collections.Counter(n for t in unplayed for n in (t.get("types") or [])); other = sum(len(t.get("types") or []) == 0 for t in unplayed) * 4
    no = sum(obs.values()) + other
    if not no: return 1.0, 0.0
    keys = set(exp) | set(obs)
    tv = 0.5 * (sum(abs(obs[k] / no - exp[k] / ne) for k in keys) + other / no)
    old_frac = sum(1 for t in unplayed if tuple(t.get("types") or ()) != tuple(random_draw(t["seed"])) ) / len(unplayed) if unplayed else 1.0
    return tv, old_frac
def random_draw(seed):
    import random
    rng = random.Random(seed * 1000003 + 17); return [rng.choice(slots) for _ in range(4)]   # = make_netpool.py
action = None; nnew = 0
if slots and unplayed is not None:
    tv, redraw_diff = tv_distance()
    want_sched = (lambda t: "base") if a.schedule == "plain" else (lambda t: "adaptive" if t["seed"] % 2 == 0 else "base")   # = make_netpool.py
    # New tables carry qnorm=floor0.1 in every seat key (make_netpool.py, 2026-12); an unplayed table of the old key counts as a wrong schedule
    # (replaced with the tail), so the live stream switches over at the first tick after the restart instead of mixing keys for weeks.
    wrong_sched = sum(1 for t in unplayed if t.get("sched") != want_sched(t) or any("qnorm=floor0.1" not in x for x in t.get("seats") or []))
    say(f"TOP-UP: unplayed {len(unplayed)} (threshold {a.min_unplayed}), seat-share TV distance tail vs current slots {tv:.3f} (replace at >= {a.tv}); "
        f"{100 * redraw_diff:.0f} % of the unplayed tables differ from a redraw under the current slots")
    if a.no_topup: say("TOP-UP: disabled (--no-topup)")
    elif wrong_sched: action, nnew = "replace", max(a.replace_batch, 1500); say(f"TOP-UP: {wrong_sched} unplayed tables have a schedule other than --schedule {a.schedule} -> REPLACE the unplayed tail ({len(unplayed)} tables) with {nnew} fresh tables")
    elif tv >= a.tv and unplayed: action, nnew = "replace", max(a.replace_batch, 1500); say(f"TOP-UP: manifest changed / tail is old-pool -> REPLACE the unplayed tail ({len(unplayed)} tables) with {nnew} fresh tables")
    elif len(unplayed) < a.min_unplayed: action, nnew = "append", a.batch; say(f"TOP-UP: unplayed below {a.min_unplayed} -> APPEND {nnew} tables")
    else: say("TOP-UP: nothing to do (no new net, unplayed >= threshold): no restart")
else: alert("empty pool: no slots; no top-up")

def procs():
    out = subprocess.run(["ps", "-eo", "pid,ppid,args"], capture_output=True, text=True).stdout.splitlines()[1:]
    return [(int(l.split(None, 2)[0]), int(l.split(None, 2)[1]), l.split(None, 2)[2] if len(l.split(None, 2)) > 2 else "") for l in out if l.strip()]
WRAP = re.compile(r"^(\S*/)?python3?\s+tools/mcts/diversity/" + re.escape(WRAPNAME) + r"(\s|$)")
def wrapper_pids(): return [p for p, pp, ar in procs() if WRAP.match(ar) and p != os.getpid()]
def binary_pids(binp, tables): return [p for p, pp, ar in procs() if ar.startswith(f"{binp} --tables {tables}")]
def free_gb(): st = os.statvfs("/root"); return st.f_bavail * st.f_frsize / 1e9

# generator state at the start of the tick (live tables only). A wrapper that exited ("done": it ran out of tables) is simply not in ps.
gen_down = False; gen_launched = False
if LIVE:
    _w = wrapper_pids()
    if _w: state["last_wrapper_seen"] = NOW.isoformat(timespec="seconds")
    else:
        gen_down = True
        alert(f"GENERATOR IS DOWN: no gen_v5d.py wrapper running at this tick (exited 'done' = out of tables, stopped by hand, or DISK_LOW); last seen running {state.get('last_wrapper_seen', 'never recorded')}")
def next_resume(): return max([int(m.group(1)) for q in glob.glob(f"{V}/resume*.log") if (m := re.search(r"resume(\d+)\.log$", q))] + [1]) + 1
def unplayed_now():
    d2 = set()
    for l in open(a.results):
        m = ID.search(l)
        if m: d2.add(m.group(1))
    return sum(1 for l in open(a.tables) if (ID.search(l) or [0, ""])[1] not in d2)
def ensure_running():
    """The wrapper is not running and tables are unplayed (after any append): START it (cwd/env defaults as the usual hand relaunch) and verify it came up."""
    if not LIVE or gen_launched or not gen_down: return   # it was running at the start of the tick: apply() relaunches it itself after a stop
    if not DRY and wrapper_pids(): return
    n_un = (nnew if action == "replace" else len(unplayed) + (nnew if action else 0)) if DRY else unplayed_now()
    if n_un <= 0: alert("generator is down and no table is unplayed: nothing to start"); return
    if os.path.exists(f"{V}/DISK_LOW"): alert(f"generator is down and {V}/DISK_LOW exists (disk low): NOT started"); return
    binp = f"{D}/bin-speed/mcts_tables"
    if binary_pids(binp, a.tables): alert("wrapper is not running but an mcts_tables binary is: NOT started, look by hand"); return
    if not os.path.exists(f"{a.gen_cwd}/tools/mcts/diversity/{WRAPNAME}"): alert(f"cannot start: {a.gen_cwd}/tools/mcts/diversity/gen_v5d.py missing"); return
    if DRY: do(f"START the down generator ({n_un} tables unplayed): cd {a.gen_cwd}; GEN_BIN={binp} GEN_BOT_VERSION=10 nohup nice -n 10 python3 tools/mcts/diversity/gen_v5d.py >> {V}/resume{next_resume()}.log 2>&1 &, then check after 90 s"); return
    say(f"generator was down, {n_un} tables unplayed: starting it")
    relaunch(None, {}, a.gen_cwd, force=True)

def apply(action, nnew):
    tdir = tempfile.mkdtemp(prefix="netpool-tick-", dir=NETS) if not DRY else "<tmp>"
    newf = f"{tdir}/new.jsonl"
    cmd = [sys.executable, f"{HERE}/make_netpool.py", newf, str(nnew), "--after", a.tables, "--manifest", a.manifest] + (["--uniform"] if a.schedule == "plain" else [])
    if DRY: do("make the batch: " + " ".join(cmd));
    else:
        r = subprocess.run(cmd, capture_output=True, text=True)
        if r.returncode: alert("make_netpool.py failed: " + r.stderr[-300:]); return
        say("batch: " + r.stderr.strip().splitlines()[0])
    tsz = os.path.getsize(a.tables) / 1e9
    if free_gb() - 1.2 * tsz < a.min_free_gb: alert(f"disk: {free_gb():.1f} GB free, tables file {tsz * 1000:.0f} MB, generator stops below 10 GB: no tables rewrite this tick"); return
    # the live generator (only for the live tables path)
    gpid = None; env = {}; cwd = a.gen_cwd; binp = f"{D}/bin-speed/mcts_tables"
    if LIVE:
        w = wrapper_pids()
        if len(w) > 1: alert(f"{len(w)} gen_v5d.py wrappers found {w}: nothing touched"); return
        if w:
            gpid = w[0]
            try: env = dict(l.split("=", 1) for l in open(f"/proc/{gpid}/environ").read().split("\0") if "=" in l); cwd = os.readlink(f"/proc/{gpid}/cwd")
            except Exception: pass
            binp = env.get("GEN_BIN", binp)
        else: say("generator wrapper is NOT running: tables are updated, it is started afterwards (ensure_running)")
    else: say("tables path is not the live one: no process steps (test mode)")
    if DRY and not LIVE: do("(test tables path, not the live one: no process steps) replace_tail.py logic + backup + atomic rename of the test tables only"); return
    if DRY:
        nn = max([int(m.group(1)) for p in glob.glob(f"{V}/resume*.log") if (m := re.search(r"resume(\d+)\.log$", p))] + [1]) + 1
        say(f"   (found: wrapper {w if gpid else 'none'}, binary pids {binary_pids(binp, a.tables)}, cwd {cwd}, free disk {free_gb():.1f} GB, tables file {tsz * 1000:.0f} MB, next resume log resume{nn}.log, previous backups {glob.glob(os.path.dirname(a.tables) + '/tables.bak-tick-*')})")
        if not gpid: do("tables update only (the wrapper is down; ensure_running starts it afterwards, see START below)"); return
        do(f"stop the generator: kill -TERM python wrapper pid {gpid} only; pkill -TERM -f '^{binp} --tables {a.tables}'; wait up to {a.stop_wait} s until none left")
        do(f"replace_tail.py {a.tables} {a.results} <new> <{'all unplayed ids' if action == 'replace' else 'empty'}> --out <tmp>; verify; hard-link backup {os.path.dirname(a.tables)}/tables.bak-tick-<time>, delete the previous tables.bak-tick-*; atomic rename")
        do(f"relaunch: cd {cwd}; GEN_BIN={env.get('GEN_BIN', binp)} GEN_BOT_VERSION={env.get('GEN_BOT_VERSION', '10')} nohup nice -n 10 python3 tools/mcts/diversity/gen_v5d.py >> {V}/resume<NN>.log 2>&1 &")
        return
    # --- stop
    if gpid:
        os.kill(gpid, 15)
        subprocess.run(["pkill", "-TERM", "-f", "^" + re.escape(f"{binp} --tables {a.tables}")])
        t0 = time.time()
        while binary_pids(binp, a.tables) or gpid in wrapper_pids():
            if time.time() - t0 > a.stop_wait: alert(f"generator did not stop within {a.stop_wait} s: tables NOT touched, generator wrapper is already killed, restart it by hand"); return
            time.sleep(3)
        say(f"generator stopped after {time.time() - t0:.0f} s")
    # --- replace tail on the FINAL results
    done2 = set();
    for l in open(a.results):
        m = ID.search(l)
        if m: done2.add(m.group(1))
    oldnew = f"{tdir}/oldnew.jsonl"
    with open(oldnew, "w") as f:
        if action == "replace":
            for l in open(a.tables):
                m = ID.search(l)
                if m and m.group(1) not in done2: f.write(l)
    outf = f"{tdir}/tables.new"
    r = subprocess.run([sys.executable, f"{HERE}/replace_tail.py", a.tables, a.results, newf, oldnew, "--out", outf], capture_output=True, text=True)
    if r.returncode: alert("replace_tail.py failed (tables untouched): " + r.stderr[-300:]); relaunch(gpid, env, cwd); return
    say("replace_tail: " + r.stderr.strip())
    ids = [json.loads(l)["id"] for l in open(outf)]
    played_before = sum(1 for l in open(a.tables) if (ID.search(l) or [0, ""])[1] in done2); played_after = sum(1 for i in ids if i in done2)
    if len(set(ids)) != len(ids) or played_after != played_before:
        alert(f"verification of the new tables failed (dups {len(ids) - len(set(ids))}, played {played_before} -> {played_after}): tables untouched"); relaunch(gpid, env, cwd); return
    bak = f"{os.path.dirname(a.tables)}/tables.bak-tick-{NOW.strftime('%Y%m%d-%H%M')}"
    olds = [p for p in glob.glob(f"{os.path.dirname(a.tables)}/tables.bak-tick-*") if p != bak]
    if os.path.exists(bak): os.unlink(bak)
    try: os.link(a.tables, bak)    # old inode stays under the backup name; the rename below gives tables.jsonl a new inode
    except OSError: import shutil; shutil.copyfile(a.tables, bak)
    for p in olds: os.unlink(p); say("deleted previous backup " + p)
    os.replace(outf, a.tables); say(f"tables.jsonl replaced ({len(ids)} tables, backup {bak})")
    for p in (newf, oldnew): os.unlink(p)
    os.rmdir(tdir)
    relaunch(gpid, env, cwd)
def relaunch(gpid, env, cwd, force=False):
    global gen_launched
    if not LIVE or not (gpid or force): return
    gen_launched = True
    nn = next_resume()
    e = dict(os.environ, GEN_BIN=env.get("GEN_BIN", f"{D}/bin-speed/mcts_tables"), GEN_BOT_VERSION=env.get("GEN_BOT_VERSION", "10"))
    log = open(f"{V}/resume{nn}.log", "a")
    subprocess.Popen(["/usr/bin/nice", "-n", "10", "python3", f"tools/mcts/diversity/{WRAPNAME}"], cwd=cwd, env=e, stdout=log, stderr=subprocess.STDOUT, start_new_session=True,
                     preexec_fn=lambda: os.setpriority(os.PRIO_PROCESS, 0, 0))   # nice level 10 as the wrapper had, whatever the tick's own priority
    time.sleep(a.launch_wait); ok = bool(wrapper_pids()) and bool(binary_pids(e["GEN_BIN"], a.tables))
    say(f"generator relaunched (resume{nn}.log): {'running' if ok else 'NOT running after 90 s'}")
    if not ok: alert(f"generator did not come back after relaunch; see {V}/resume{nn}.log")
if action: apply(action, nnew)
ensure_running()

# ---------------------------------------------------------------- write monitor outputs
if not DRY and not a.no_monitor_write:
    state["marks"] = [m for m in marks if (NOW - datetime.datetime.fromisoformat(m["t"])).total_seconds() < 72 * 3600] + [{"t": NOW.isoformat(timespec="seconds"), "bytes": size}]
    state["last_tick"] = NOW.isoformat(timespec="seconds"); atomic(STATE, state)
    atomic(STATUS, {"at": NOW.isoformat(timespec="seconds"), "pool_games": n_pool, "error_games": n_bad, "tables": ntab, "unplayed_before_action": len(unplayed), "action": action, "new_tables": nnew if action else 0,
                    "generator": {"down_at_tick": gen_down, "last_wrapper_seen": state.get("last_wrapper_seen")}, "rating": {"kind": a.rating, "prior_sd": a.prior_sd if a.rating == "opponent-fit" else None, "recency_halflife_games": a.recency_halflife_games}, "window_24h_from": w24["t"] if w24 else None, "window_24h_full": w24_full, "newest": newest, "kicked": man.get("kicked", {}), "alerts": alerts,
                    "nets": [{k: (None if isinstance(v, float) and v != v else v) for k, v in r.items()} for r in rows]})
    with open(LOG, "a") as f: f.write("\n".join(out_lines) + "\n")
    if alerts:
        with open(ALERT, "a") as f: f.write(f"[{STAMP}]\n" + "\n".join(alerts) + "\n\n")
elif DRY: say("DRY-RUN: no log, status, state, alert file written")
