#!/root/mcts-venv/bin/python
"""Scheduled training on the live v5d generation data (docs/MCTS_SCHEDULED_TRAINING.md).

    sched.py tick                       cron, every hour at :00 UTC: launches the lanes whose Berlin trigger hour it is
    sched.py launch LANE [--smoke] [--name N] [--no-th-exclude] [--sources v5family|v5d-only] [--no-bench-data] [--four-net N]
                                        start one run detached (skipped and logged if the lane is still running)
    sched.py run LANE NAME [opts]       the run itself (what launch starts)
    sched.py abandon NAME               end one run for good (a killed run is otherwise resumed from its checkpoint by the next tick)
    sched.py enable | stop | status     install the cron line | cancel the schedule and kill only these jobs (exact PIDs) | show

Lanes:
  warm-start  every 6 h (00/06/12/18 Berlin): W5f warm start, strong-weighted (strong x3 per pass), all v5-family records x1,
              4M samples, lr 3e-4, imitation 0.03/0.02 = 5% total (user 2026-11-20; was 0.10/0.05), 2 threads (user 2026-11-22; was 3), nice 10
  scratch     12:00 Berlin slot, at most SCRATCH_MAX_CONCURRENT (2) scratch runs alive (a slot while 2 run is skipped, logged "SKIP scratch ... 2 of 2 scratch runs alive"): strong records only, d48 2+2 blocks mean pool
              3 heads ff 96 (ck9 architecture, 13-kind layout), imitation 0.07/0.03 = 10% total, 1 thread, nice 10; since 2026-11-22 (user) ALWAYS random init, 160M samples
              (~41 h), safety stop 1.1x; `--scratch-init continue` is the old continue-the-previous-net mode (manual only)
    sched.py tick --check [--at "YYYY-MM-DD HH:MM"]   dry run of the tick decision (no launch, no write) for a Berlin time
Fresh-seed bench (docs/MCTS_FRESH_SEED_BENCH.md): every run draws its own never-used seed block (6,000,000 + 2,000 k, locked counter) for ALL its benches and
records every bench game (v5 generator format) under benchdata/<block>/<stage>/; finished earlier blocks and /root/deploytmp/netbench-v5 become training data.
Every run: per-run data snapshot (finished, deduped, non-bench v5d games; held-out seed % 20 == 19), turn-horizon seats excluded by
default, held error vs the deep references, prior-only bench (480 fresh seeds, sims 1/1) paired vs W5f on the same seeds (the 64/16 screen was removed 2026-11-21; the optional
four-net table runs only with --four-net N). Output /root/deploytmp/scheduled-training/<name>/, one line per run in runs.jsonl. Nothing is deployed.
"""
import argparse, datetime as dt, fcntl, glob, json, math, os, re, shutil, signal, subprocess, sys, time
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
from zoneinfo import ZoneInfo

sys.path.insert(0, str(Path(__file__).resolve().parent.parent))
from ti4mcts import shardpack

HERE = Path(__file__).resolve().parent
T = str(HERE.parent)                                   # tools/mcts (this worktree: sdselect + thexclude hook)
sys.path.insert(0, str(HERE.parent / "strongdata")); sys.path.insert(0, T)
ROOT = Path(os.environ.get("SCHED_ROOT", "/root/deploytmp/scheduled-training"))
LOADER = "pack1"   # snapshot.json tag: this run reads packed shards (diversity/pack_shards.py protects the games of runs without it)
PY = "/root/mcts-venv/bin/python"; BIN = str(ROOT / "bin/mcts_tables")
D = "/root/deploytmp/diversity"; V = f"{D}/v5d"; R = "/root/deploytmp/reach"; F = "/root/deploytmp/features-v3"
W5F = f"{R}/nets/reach-w5f/weights.t4w"; CK9 = f"{D}/nets/ck9/weights.t4w"
STATIC = {"v5all": f"{D}/data/v5all-train", "v5call": f"{D}/data/v5call-train", "v5dall": f"{D}/data/v5dall-train", "U": "/root/deploytmp/u256gen/data/U-train"}
STATIC_COUNTS = "/root/deploytmp/nextcp-target/counts.json"      # those four dirs are frozen (no loop reshard since 2026-11-16)
# Warm-start data mix (user 2026-11-30, docs/MCTS_GENERATION_RECENCY_WINDOW.md): ONLY pool-period games (four-net pool tables, source netpool-4net, from
# 2026-11-21 07:23 on), the most recent window. Candidates = the newest POOL_WINDOW["candidates"] finished pool games of the snapshot (by shard-dir mtime;
# 51,017 = every pool game of 11-27 00:00 .. 11-28 20:47, the recency-window arm window-11-27-to-11-28-newest), then POOL_WINDOW["games"] drawn as that arm
# drew them: plain (sched base) and adaptive halves sorted by seed, permuted by one numpy default_rng(select_seed) (plain first), half from each; a half
# that is short is taken whole and the other half fills up. Pre-pool v5d tables, the static dirs (v5all/v5call/v5dall/U) and bench data stay on disk, out
# of the mix. While generation was paused this reproduces the arm's 28,788 games exactly; with new games the window rolls forward.
POOL_SOURCES = ("netpool-4net",)
POOL_WINDOW = dict(games=28_788, candidates=51_017, select_seed=20261130)
W5F_HELD = ("/root/deploytmp/nextcp-target/held.json", "W5f")
BERLIN = ZoneInfo("Europe/Berlin")
CRON_TAG = "# ti4-scheduled-training"
LANES = {
    "warm-start": dict(hours=(0, 6, 12, 18), threads=2, eval_threads=2, samples=4_000_000, imit=(0.03, 0.02), strong_extra=2, sources="pool-window"),
    "scratch": dict(hours=(12,), threads=1, eval_threads=1, imit=(0.07, 0.03), strong_extra=0, sources="v5family"),
}
SCRATCH_SAMPLES = 160_000_000       # user 2026-11-22: true from-scratch net, longer training (override per run with --samples)
SCRATCH_MAX_CONCURRENT = 2          # user 2026-11-22: up to two scratch runs alive at the same time (own name, pid file, output dir, bench block each)
SCRATCH_SAFETY_FACTOR = 1.1         # trainer --max-minutes = budget / rate * this (training only; snapshot + eval come on top)
SCRATCH_DEFAULT_RATE = 3.9e6        # samples per hour at 1 thread until a run measured it (measured: 4.44M, 4.01M, 3.92M/h on scratch-20261119/20/21)
BENCHDATA = ROOT / "benchdata"
NETBENCH_V5 = "/root/deploytmp/netbench-v5"
BLOCK_FIRST = 7_000_000 if os.environ.get("SCHED_SMOKE_SEEDS") else 6_000_000   # reserved range: v5d seeds < 5.3M, netbench 5.3M-5.302M, league seeds < 5.3M
BLOCK_SIZE = 2_000                  # per run: prior-only [0,480), 64/16 screen [480,1440) RESERVED, unused since 2026-11-21, four-net table [1440,1440+n) (n <= 560); unique seeds across stages
OFF_PRIOR, OFF_SCREEN, OFF_FOUR = 0, 480, 1440
BENCH_TRAIN_STAGES = ("screen-net", "screen-w5f", "four-net")   # screen stages: kept so OLD blocks stay in the training snapshot; prior-only (sims 1/1) games are recorded but not trained on: their policy target is the net's own prior
PRIOR_SHARD_DAYS = 2                # prior-only shards are deleted this many days after the block finished (results + tables stay)
BENCH_RECORD_MIN_FREE_GB = 12       # below this a stage plays unrecorded (logged)
FOUR_NET_GAMES = 240                # multiple of 24 (every net in every seat equally often)
REC_ENV = dict(MCTS_RECORD_FEATURES="5", MCTS_RECORD_KINDS="22")
KEEP_PER_LANE = 3
DISK_MIN_GB = 8
# Checkpoints and resume (user 2026-12-13): the trainer saves a resumable checkpoint every CKPT_MINUTES (~2 MB, the last two) and deletes them when its
# net is written. A run is "in flight" from its start until it ends ok: ROOT/inflight/<name>.json (+ <name>.lock, flock held by the runner and its children).
# The hourly tick resumes an in-flight run that nothing holds (process death, crash, reboot). `sched.py abandon NAME` ends one for good.
CKPT_MINUTES = float(os.environ.get("SCHED_CKPT_MINUTES", "10"))     # the env override is for tests
MAX_RESUMES = 3           # resumes in a row without progress, then give up (the checkpoints stay)
MAX_RESUMES_TOTAL = 12


def now_berlin(): return dt.datetime.now(BERLIN)
def free_gb(): st = os.statvfs("/root"); return st.f_bavail * st.f_frsize / 1e9
def load1(): return float(open("/proc/loadavg").read().split()[0])


def slog(msg):
    ROOT.mkdir(parents=True, exist_ok=True)
    line = f"{now_berlin():%Y-%m-%d %H:%M:%S %Z} {msg}"
    open(ROOT / "sched.log", "a").write(line + "\n"); print(line, flush=True)


def append_runs(rec):
    with open(ROOT / "runs.jsonl", "a") as f:
        fcntl.flock(f, fcntl.LOCK_EX); f.write(json.dumps(rec) + "\n")


# ---------------------------------------------------------------- process bookkeeping (exact PIDs)
RUN_NAME = None                          # set by do_run: the run this process is (its pid file and child bookkeeping)


def pidfile(lane, name=None):
    """Scratch runs run side by side, so each has its own pid file pids/<run name>.json; other lanes (one run at a time) keep pids/<lane>.json.
    (A scratch run started before 2026-11-22 still has the old pids/scratch.json; lane_runs finds it by content, not by file name.)"""
    return ROOT / "pids" / (f"{name}.json" if lane == "scratch" and name else f"{lane}.json")


def cmdline(pid):
    try: return open(f"/proc/{pid}/cmdline", "rb").read().replace(b"\0", b" ").decode(errors="replace")
    except OSError: return ""


def lane_runs(lane):
    """All alive runs of a lane (pid file content + /proc/<pid>/cmdline must still be that run's `sched.py run LANE NAME`), oldest file name first. Read only."""
    out = []
    for p in sorted((ROOT / "pids").glob("*.json")):
        try: d = json.load(open(p))
        except Exception: continue
        if d.get("lane") != lane: continue
        c = cmdline(d.get("runner", -1))
        if c and "sched.py run" in c and f" run {lane} {d.get('name')} " in c + " ": out.append(d)
    return out


def lane_running(lane):
    r = lane_runs(lane); return r[0] if r else None


def describe_alive(runs): return ", ".join(f"{r['name']} pid {r['runner']}" for r in runs) or "none"


def set_child(lane, pid, cmd):
    p = pidfile(lane, RUN_NAME); d = json.load(open(p)); d["child"] = pid; d["child_marker"] = cmd; json.dump(d, open(p, "w"))


LOCK_FD = None          # this run's lock; inherited by its children, so an orphaned trainer still holds it


def inflight_path(name, ext="json"): return ROOT / "inflight" / f"{name}.{ext}"


def lock_run(name):
    """The run's flock, or None while another process (runner or child of it) holds it."""
    (ROOT / "inflight").mkdir(parents=True, exist_ok=True)
    fd = os.open(inflight_path(name, "lock"), os.O_RDWR | os.O_CREAT, 0o644)
    try: fcntl.flock(fd, fcntl.LOCK_EX | fcntl.LOCK_NB)
    except OSError: os.close(fd); return None
    return fd


def write_json(path, d):
    tmp = Path(f"{path}.tmp")
    with open(tmp, "w") as f: json.dump(d, f); f.flush(); os.fsync(f.fileno())
    os.replace(tmp, path)


def read_json(path):
    try: return json.load(open(path))
    except Exception: return None


def run_child(lane, cmd, log, env=None, cwd=None):
    """Run one step as a child whose exact PID is recorded for `stop`."""
    with open(log, "a") as lf:
        p = subprocess.Popen(cmd, cwd=cwd, env=env, stdout=lf, stderr=subprocess.STDOUT, pass_fds=() if LOCK_FD is None else (LOCK_FD,))
        set_child(lane, p.pid, Path(cmd[3] if cmd[0] == "nice" else cmd[0]).name)
        return p.wait()


# ---------------------------------------------------------------- data snapshot
def shard_map(shards):
    out = {}
    if os.path.isdir(shards):
        for x in shardpack.shard_dirs(shards): out.setdefault(int(x[1:].split("-")[0]), []).append(f"{shards}/{x}")
    return out


def bench_train_games(smoke, current_block=None):
    """Finished earlier bench blocks (+ the netbench-v5 table) as (seed, result id, shard dir, stage) lists; finished and deduped per stage, seed % 20 == 19 held out.
    The current run's own block never counts (it is not finished at snapshot time and is skipped by name)."""
    stages, st = [], dict(blocks=0, games=0, held_left_out=0, no_shard=0, dup=0)
    if BENCHDATA.exists():
        for bj in sorted(BENCHDATA.glob("*/block.json")):
            b = json.load(open(bj))
            if b.get("status") != "finished" or bool(b.get("smoke")) != bool(smoke) or bj.parent.name == current_block: continue
            st["blocks"] += 1
            stages += [(f"{bj.parent.name}/{k}", bj.parent / k) for k in BENCH_TRAIN_STAGES if (bj.parent / k / "results.jsonl").exists()]
    if not smoke and all(os.path.exists(f"{NETBENCH_V5}/{f}") for f in ("base.done", "ext.done")): stages.append(("netbench-v5", Path(NETBENCH_V5))); st["blocks"] += 1
    games = []
    for label, d in stages:
        smap, seen = shard_map(f"{d}/shards"), set()
        for l in open(d / "results.jsonl"):
            if not l.endswith("\n"): break
            try: r = json.loads(l)
            except Exception: continue
            if r.get("error") or not r.get("finished", True): continue
            sd = int(r["seed"])
            if sd in seen: st["dup"] += 1; continue
            seen.add(sd)
            if sd % 20 == 19: st["held_left_out"] += 1; continue
            if sd not in smap: st["no_shard"] += 1; continue
            games.append((sd, r["id"], smap[sd][0], label))
    st["games"] = len(games); games.sort(key=lambda g: (g[3], g[0]))
    return games, st


def scan_results(max_lines=None):
    """One pass over v5d/results.jsonl: (by_id {id: seed}, duplicate ids, error lines, lines read, info {seed: (finished, source, sched)} of the first line per id)."""
    by_id, dups, errors, lines, info = {}, [], 0, 0, {}
    with open(f"{V}/results.jsonl") as f:
        for l in f:
            if not l.endswith("\n"): break                      # a line being written right now: not part of the snapshot
            if max_lines is not None and lines >= max_lines: break
            lines += 1
            try: r = json.loads(l)
            except Exception: continue
            if r.get("error"): errors += 1; continue
            i = r["id"]
            if i in by_id: dups.append(i); continue           # duplicate result id: the first line counts
            by_id[i] = int(r["seed"]); info.setdefault(int(r["seed"]), (bool(r.get("finished")), r.get("source"), r.get("sched")))
    return by_id, dups, errors, lines, info


def pool_window(train, info, games=None, candidates=None, select_seed=None, mtime=None):
    """The warm-start window (see POOL_WINDOW): -> (selected (seed, id, shard dir) sorted by seed, stats). train = snapshot train list."""
    import numpy as np
    games = games or POOL_WINDOW["games"]; candidates = candidates or POOL_WINDOW["candidates"]
    select_seed = POOL_WINDOW["select_seed"] if select_seed is None else select_seed
    mtime = mtime or shardpack.mtime
    src = {"pool": 0, "pre-pool-or-other-v5d": 0, "pool-unfinished": 0}
    pool = []
    for g in train:
        fin, so, sch = info.get(g[0], (False, None, None))
        if so not in POOL_SOURCES: src["pre-pool-or-other-v5d"] += 1; continue
        if not fin: src["pool-unfinished"] += 1; continue
        src["pool"] += 1; pool.append((mtime(g[2]), g, sch))
    pool.sort(key=lambda x: (x[0], x[1][0]), reverse=True)
    cand = pool[:candidates]
    base = sorted(x[1] for x in cand if x[2] == "base"); adap = sorted(x[1] for x in cand if x[2] == "adaptive")
    rng = np.random.default_rng(select_seed)
    pb = [base[i] for i in rng.permutation(len(base))]; pa = [adap[i] for i in rng.permutation(len(adap))]
    h = games // 2
    nb = h if len(pa) >= h else games - len(pa); nb = min(nb, len(pb)); na = min(games - nb, len(pa))
    sel = sorted(pb[:nb] + pa[:na])
    tz = lambda t: dt.datetime.fromtimestamp(t, BERLIN).strftime("%Y-%m-%d %H:%M")
    ts = {x[1][0]: x[0] for x in cand}
    days = {}
    for g in sel: d = tz(ts[g[0]])[:10]; days[d] = days.get(d, 0) + 1
    st = {"universe_train_games": len(train), "by_source": src, "candidates": len(cand), "candidates_plain": len(base), "candidates_adaptive": len(adap),
          "candidates_other_sched": len(cand) - len(base) - len(adap), "selected": len(sel), "selected_plain": nb, "selected_adaptive": na,
          "first": tz(cand[-1][0]) if cand else None, "last": tz(cand[0][0]) if cand else None, "selected_days": dict(sorted(days.items())),
          "select_seed": select_seed, "window_games": games, "window_candidates": candidates}
    return sel, st


def snapshot_games(max_lines=None):
    """-> (train, held, stats, lines, by_id, dups, errors, info): finished-or-not, deduped, non-bench v5d games outside the frozen loop reshard."""
    done_loop = set(json.load(open(f"{D}/data/v5dall-done.json")))
    by_id, dups, errors, lines, info = scan_results(max_lines)
    shard_dirs = {}
    for x in shardpack.shard_dirs(f"{V}/shards"):
        shard_dirs.setdefault(int(x[1:].split("-")[0]), []).append(f"{V}/shards/{x}")
    bench = lambda sd: 1_000_000 <= sd < 2_000_000 or 2_000_000 <= sd <= 2_000_959
    seen, train, held, stats = set(), [], [], dict(bench_seeds=0, in_loop_reshard=0, no_shard=0, seed_dup=0, multi_shard_seeds=0)
    for i, sd in by_id.items():
        if sd in seen: stats["seed_dup"] += 1; continue
        seen.add(sd)
        if bench(sd): stats["bench_seeds"] += 1; continue
        if sd in done_loop: stats["in_loop_reshard"] += 1; continue
        ds = shard_dirs.get(sd)
        if not ds: stats["no_shard"] += 1; continue
        if len(ds) > 1: stats["multi_shard_seeds"] += 1          # the duplicate ids played twice: keep one shard (sorted first)
        (held if sd % 20 == 19 else train).append((sd, i, ds[0]))
    train.sort(); held.sort()
    return train, held, stats, lines, by_id, dups, errors, info


def snapshot(run, sources, smoke, exclude_th, threads, bench_data=True, current_block=None):
    """Finished v5d games now (deduped, no bench seeds, not in the frozen loop reshard), as group shards read in place.
    sources pool-window: only the warm-start pool window (POOL_WINDOW) of those games; no static dirs, no bench data."""
    t0 = time.time()
    train, held, stats, lines, by_id, dups, errors, info = snapshot_games()
    window = None; snapshot_train = None
    if sources == "pool-window":
        snapshot_train = train; train, window = pool_window(train, info); bench_data = False
        if not train: raise RuntimeError("pool window is empty")
    if smoke: train = train[:200]
    bgames, bstats = bench_train_games(smoke, current_block) if bench_data else ([], dict(blocks=0, games=0, disabled=True))
    data = run / "data" / "v5dsnap-train"; data.mkdir(parents=True, exist_ok=True)
    for lo in range(0, len(train), 20):
        c = train[lo:lo + 20]; g = data / f"g{c[0][0]:08d}"; g.mkdir(exist_ok=True)
        json.dump({"sources": [x[2] for x in c]}, open(g / "group.json", "w"))
    json.dump({"results_lines": lines, "train": train, "held": held, "bench_train": bgames, **({"snapshot_train": snapshot_train} if snapshot_train is not None else {})},
              open(run / "games.json", "w"))     # train = the games in data/v5dsnap-train (pool-window: the window; snapshot_train = the whole snapshot)
    bdata = run / "data" / "benchsnap-train"
    if bgames:
        bdata.mkdir(parents=True, exist_ok=True)
        for lo in range(0, len(bgames), 20):
            c = bgames[lo:lo + 20]; g = bdata / f"g{lo // 20:07d}"; g.mkdir(exist_ok=True)
            json.dump({"sources": [x[2] for x in c]}, open(g / "group.json", "w"))
    import seatmap
    seatmap.build(str(run / "seatmap.npz"), extra=[str(x) for x in BENCHDATA.glob("*/*/tables.jsonl")])
    th = {"exclude": exclude_th}
    out = subprocess.run([sys.executable, f"{T}/diversity/th_exclude.py", f"{V}/results.jsonl", "--out", str(run / "th_recorded_games.txt")],
                         capture_output=True, text=True)
    th.update(json.loads(out.stdout.strip().splitlines()[-1]) if out.returncode == 0 else {"error": out.stderr[-500:]})
    dirs = {"v5dsnap": str(data)}
    if sources == "v5family" and not smoke: dirs = {"v5all": STATIC["v5all"], "v5call": STATIC["v5call"], "v5dall": STATIC["v5dall"], "v5dsnap": str(data), "U": STATIC["U"]}
    elif sources == "v5d-only" and not smoke: dirs = {"v5dall": STATIC["v5dall"], "v5dsnap": str(data)}
    if bgames: dirs["benchsnap"] = str(bdata)
    snap = {"loader": LOADER, "taken": now_berlin().isoformat(), "results_lines": lines, "result_ids": len(by_id), "duplicate_ids": sorted(set(dups)),
            "errors_skipped": errors, "train_games": len(train), "held_games_left_out": len(held), **stats, **({"pool_window": window} if window else {}),
            "bench_data": bstats, "seed_range": [train[0][0], train[-1][0]] if train else None, "sources": sources, "dirs": dirs, "th": th,
            "seconds": round(time.time() - t0, 1)}
    json.dump(snap, open(run / "snapshot.json", "w"), indent=1)
    return snap


def count_snapshot(run, snap, threads):
    """Records with a 13-kind policy target by teacher class (strongdata/count.py logic) of the snapshot, after the exclusion."""
    import numpy as np, seatmap
    from ti4mcts import thexclude
    from ti4mcts.data import read_array
    sm = str(run / "seatmap.npz"); ex = thexclude.load(str(run / "th_recorded_games.txt")) if snap["th"]["exclude"] else None

    def one(p):
        sch = json.loads(shardpack.read_bytes(p, "schema.json")); mi = {k: i for i, k in enumerate(sch["meta"])}
        rd = lambda n: read_array(Path(p) / n)
        meta = rd("meta"); off = rd("opt_off").astype(np.int64); pi = rd("pi").astype(np.float64)
        cs = np.concatenate([[0.0], np.cumsum(pi)]); has = (cs[off[1:]] - cs[off[:-1]]) > 0.5
        tk = meta[:, mi["tree_kind"]]; ok = has & (tk >= 0) & (tk < 13)
        drop = np.zeros(len(meta), bool)
        if ex is not None: drop = thexclude.excluded_rows(meta[:, mi["seed"]], meta[:, mi["actor"]], ex)
        c = seatmap.classes(sm, meta[:, mi["seed"]], meta[:, mi["actor"]], tk, meta[:, mi["sims"]])
        return np.bincount(c[ok & ~drop], minlength=7), int((ok & drop).sum())

    gj = json.load(open(run / "games.json")); snapcs = {}
    for key, g in (("v5dsnap", gj["train"]), ("benchsnap", gj.get("bench_train", []))):
        tot = np.zeros(7, np.int64); dropped = 0
        with ThreadPoolExecutor(max(1, threads)) as tp:
            for c, k in tp.map(one, [x[2] for x in g], chunksize=16):
                tot += c; dropped += k
        snapcs[key] = {"games": len(g), **{seatmap.CLASS_NAMES[i]: int(tot[i]) for i in range(7)}, "all": int(tot.sum()), "th_excluded": dropped}
    st = json.load(open(STATIC_COUNTS))
    counts = {}
    for k, d in snap["dirs"].items():
        counts[k] = snapcs[k] if k in snapcs else {kk: v for kk, v in st[d].items()}
    tot_all = sum(c["all"] for c in counts.values()); tot_strong = sum(c["strong"] for c in counts.values())
    counts["total"] = {"games": sum(c["games"] for c in counts.values()), "all": tot_all, "strong": tot_strong}
    json.dump(counts, open(run / "counts.json", "w"), indent=1)
    return counts


# ---------------------------------------------------------------- training
def train(lane, run, snap, counts, opts):
    L = LANES[lane]; v5 = list(snap["dirs"].values())
    # trainer counts the LAST dir's records by loading it whole: put the smallest one last
    v5 = sorted(v5, key=lambda d: d.endswith("U-train"))
    rules, sp = [], list(v5)
    if lane == "warm-start":
        for i in range(L["strong_extra"]):
            for k, d in snap["dirs"].items():
                v = run / "views" / f"strong-extra-{i}" / k; v.parent.mkdir(parents=True, exist_ok=True)
                if not v.is_symlink(): v.symlink_to(d)
                sp.insert(0, str(v))
        rules.append({"prefix": str(run / "views") + "/", "keep": ["strong"], "policy": "all"})
        rules += [{"prefix": d + "/", "keep": "all", "policy": "all"} for d in v5]
        init = opts["warm_init"]["init"]; samples = opts["samples"] or L["samples"]
        share = counts["total"]["strong"] * (1 + L["strong_extra"]) / max(1, counts["total"]["all"] + counts["total"]["strong"] * L["strong_extra"])
    else:
        rules += [{"prefix": d + "/", "keep": ["strong"], "policy": "all"} for d in v5]
        init = opts["scratch_init"]; samples = opts["samples"]; share = 1.0
    spec = run / "select.spec.json"
    json.dump({"seatmap": str(run / "seatmap.npz"), "kinds": 13, "rules": rules}, open(spec, "w"), indent=1)
    th = str(L["threads"]); env = dict(os.environ, PYTHONUNBUFFERED="1", OMP_NUM_THREADS=th, MKL_NUM_THREADS=th, TI4_FEATURE_VERSION="5", TI4_SD_SELECT=str(spec))
    for k in ("TI4_TARGET_KINDS", "TI4_ADAPT_SEEDS", "TI4_KEEP_SEEDS", "TI4_SD_EXCLUDE", "TI4_SKIP_NEW_COUNT", "TI4_CURVE_EVERY"): env.pop(k, None)
    if snap["th"]["exclude"]: env["TI4_SD_EXCLUDE"] = str(run / "th_recorded_games.txt")
    if snap.get("sources") == "pool-window": env["TI4_SKIP_NEW_COUNT"] = "1"   # one large group dir (the window), budget = --samples: as the recency-window arms
    out = run / "net"
    cmd = ["nice", "-n", "10", PY, "-m", "ti4mcts.selfplay_train", "--init", init, "--selfplay", *sp, "--held-selfplay", f"{R}/data/v5-held",
           "--imitation", f"{F}/data/v7-train", "--held-imitation", f"{F}/data/v7-held", "--out", str(out), "--samples", str(samples),
           "--ratio", "1000000000", "--new-repeat", "1", "--lr", "3e-4", "--threads", th, "--imit-search-frac", str(L["imit"][0]),
           "--imit-keep-frac", str(L["imit"][1]), "--im-held-records", "0", "--im-held-shards", "2", "--seed", "0", "--ckpt-minutes", str(CKPT_MINUTES), "--resume",
           "--max-minutes", str(opts["max_minutes"])]
    open(run / "train.cmd", "w").write(f"TI4_SD_SELECT={spec} TI4_SD_EXCLUDE={env.get('TI4_SD_EXCLUDE', '')} TI4_SKIP_NEW_COUNT={env.get('TI4_SKIP_NEW_COUNT', '')} " + " ".join(cmd) + "\n")
    if not ((out / "train.json").exists() and (out / "weights.t4w").exists()):      # a resumed run may be past training already
        rc = run_child(lane, cmd, run / "train.log", env=env, cwd=T)
        if rc != 0 or not (out / "weights.t4w").exists(): raise RuntimeError(f"trainer rc={rc}")
    return {"init": init, "samples_budget": samples, "strong_share_per_pass": round(share, 4), "dirs": len(sp), **{k: v for k, v in json.load(open(out / "train.json")).items()
            if k in ("steps", "selfplay_samples", "imitation_samples", "seconds", "train_loss", "train_policy", "train_value")}}



# ---------------------------------------------------------------- warm-start init: current league leader
LEAGUE_STATUS = os.environ.get("SCHED_LEAGUE_STATUS", f"{D}/nets/netpool-status.json")
WARM_LEADER = "warm-leader"; WARM_SECOND = "warm-second"      # warm lanes alternate (user 2026-11-25): leader rule / own chain started from the best scratch net
LEADER_MIN_GAMES = 1000; LEADER_MAX_AGE_H = 3.0
WARM_INIT_PREFIX = "scratch-"   # user intent 2026-11-30 (no chaining): the leader rule picks only among scratch-* nets (never a lane/warm output); "" = any net
WARM_ALTERNATE = False      # user 2026-11-30: NO chaining: every warm run inits from the league leader (warm-second lineage off; code kept, alternate=True)
def _pool_weights(name): return W5F if name.lower() == "w5f" else f"{D}/nets/{name}/weights.t4w"
def init_compatible(path):
    try:
        r = subprocess.run([PY, str(HERE / "init_compat.py"), path], capture_output=True, text=True, cwd=T, timeout=300, env=dict(os.environ, TI4_FEATURE_VERSION="5"))
        return json.loads(r.stdout.strip().splitlines()[-1])
    except Exception as e: return {"ok": False, "why": f"check failed: {type(e).__name__}: {e}"}
def _lg(n): return {"win_prob": round(n["win_prob"], 4), "seat_games": n["seat_games"], "se": round(n["se"], 4)}
def resolve_warm_init(previous=None, status_path=None, compat=None, now=None, prefix=None):
    """-> dict(init=path, net=name, reason=..., league={win_prob,seat_games,se}|None, previous=name|None, hysteresis_kept=bool).
    Leader = highest win prob among status nets with >= 1000 seat games and not kicked (retired nets count). Switch from `previous` (name of the last warm run's
    init) only if the leader beats it by > 1 combined SE; no previous -> plain argmax. Fallback W5f: status missing / older than 3 h / nobody qualifies / incompatible."""
    compat = compat or init_compatible
    fb = lambda why: dict(init=W5F, net="W5f", reason=f"fallback W5f: {why}", league=None, previous=previous, hysteresis_kept=False)
    try:
        st = json.load(open(status_path or LEAGUE_STATUS))
        age = ((now or now_berlin()) - dt.datetime.fromisoformat(st["at"])).total_seconds() / 3600
    except Exception as e: return fb(f"status unreadable ({type(e).__name__})")
    if age > LEADER_MAX_AGE_H: return fb(f"status stale ({age:.1f} h old)")
    prefix = WARM_INIT_PREFIX if prefix is None else prefix
    nets = {n["net"]: n for n in st["nets"] if n["seat_games"] >= LEADER_MIN_GAMES and n["net"] not in (st.get("kicked") or {}) and n.get("status") != "kicked"
            and n["net"].startswith(prefix) and n.get("win_prob") is not None}
    if not nets: return fb(f"no {prefix or ''}* net with >= 1000 seat games")
    lead = max(nets.values(), key=lambda n: n["win_prob"]); pick, kept = lead, False
    p = nets.get(previous) if previous else None
    if p is not None and lead["net"] != p["net"] and lead["win_prob"] - p["win_prob"] <= math.hypot(lead["se"], p["se"]): pick, kept = p, True
    cands = [pick] + ([lead] if pick is not lead else [])
    for c in cands:                                   # refuse an incompatible net, log why, try the leader/else fall back
        path = _pool_weights(c["net"]); r = compat(path) if os.path.exists(path) else {"ok": False, "why": "weights file missing"}
        if r["ok"]:
            why = (f"league leader {lead['net']} {100*lead['win_prob']:.1f} %" if c is lead and not kept else f"kept previous init {c['net']} (hysteresis: leader {lead['net']} {100*lead['win_prob']:.1f} % not > 1 combined SE above)")
            return dict(init=path, net=c["net"], reason=why, league=_lg(c), previous=previous, hysteresis_kept=kept and c is pick)
        slog(f"warm init {c['net']} refused: {r['why']}")
    return fb("candidate incompatible or missing")
def _warm_runs(path=None):
    """All real (non-smoke, named) warm-start runs from runs.jsonl, any status, oldest first."""
    out = []; p = Path(path) if path else ROOT / "runs.jsonl"
    if p.exists():
        for l in open(p):
            try: r = json.loads(l)
            except Exception: continue
            if r.get("lane") == "warm-start" and r.get("name") and not r.get("smoke"): out.append(r)
    return out
def lineage_of(r): return r.get("lineage") or WARM_LEADER      # runs from before 2026-11-25 carry no tag: they were all the leader rule
def previous_warm_init(runs=None):
    """init net of the last COMPLETED leader-lineage run (hysteresis memory of lineage A only; second-lineage runs do not count)."""
    for r in reversed(_warm_runs() if runs is None else runs):
        if r.get("status") == "ok" and lineage_of(r) == WARM_LEADER and r.get("init_net"): return r["init_net"]
def next_warm_lineage(runs=None):
    """Alternate on the lineage tag of the last completed (status ok) warm run: leader -> second -> leader ...; no completed run -> leader."""
    for r in reversed(_warm_runs() if runs is None else runs):
        if r.get("status") == "ok": return WARM_SECOND if lineage_of(r) == WARM_LEADER else WARM_LEADER
    return WARM_LEADER
def best_scratch_net(status_path=None, now=None):
    """Highest league win prob among scratch-* nets with >= 1000 seat games (same floors as the leader rule), else None. Returns the status row."""
    try:
        st = json.load(open(status_path or LEAGUE_STATUS)); age = ((now or now_berlin()) - dt.datetime.fromisoformat(st["at"])).total_seconds() / 3600
    except Exception: return None, "status unreadable"
    if age > LEADER_MAX_AGE_H: return None, f"status stale ({age:.1f} h old)"
    c = [n for n in st["nets"] if n["net"].startswith("scratch-") and n["seat_games"] >= LEADER_MIN_GAMES and n["net"] not in (st.get("kicked") or {}) and n.get("status") != "kicked"]
    return (max(c, key=lambda n: n["win_prob"]), None) if c else (None, "no scratch net with >= 1000 seat games")
def resolve_second_init(runs=None, status_path=None, compat=None, now=None, weights_exist=os.path.exists):
    """Second lineage: init = output of the previous second-lineage run (diverges from the leader chain); if there is none, or it failed / its weights are missing /
    incompatible, the best scratch net by the league rating (W5f as the last resort). Same dict shape as resolve_warm_init."""
    compat = compat or init_compatible; runs = _warm_runs() if runs is None else runs
    prev = next((r for r in reversed(runs) if lineage_of(r) == WARM_SECOND), None)
    why_scratch = "first second-lineage run" if prev is None else None
    if prev is not None:
        path = _pool_weights(prev["name"])
        if prev.get("status") != "ok": why_scratch = f"previous second-lineage run {prev['name']} failed"
        elif not weights_exist(path): why_scratch = f"previous second-lineage run {prev['name']} has no weights"
        else:
            r = compat(path)
            if r["ok"]: return dict(init=path, net=prev["name"], reason=f"second lineage: previous second-lineage output {prev['name']}", league=None, previous=prev["name"], hysteresis_kept=False)
            why_scratch = f"previous second-lineage output {prev['name']} refused ({r['why']})"
    best, err = best_scratch_net(status_path, now)
    if best is not None:
        path = _pool_weights(best["net"]); r = compat(path) if weights_exist(path) else {"ok": False, "why": "weights file missing"}
        if r["ok"]: return dict(init=path, net=best["net"], reason=f"second lineage: {why_scratch}; best scratch net {best['net']} {100*best['win_prob']:.1f} %", league=_lg(best), previous=prev["name"] if prev else None, hysteresis_kept=False)
        err = f"{best['net']} refused: {r['why']}"
    return dict(init=W5F, net="W5f", reason=f"fallback W5f: second lineage: {why_scratch}; no usable scratch net ({err})", league=None, previous=prev["name"] if prev else None, hysteresis_kept=False)
def choose_warm_init(runs=None, status_path=None, compat=None, now=None, alternate=None):
    """-> (lineage, init dict). Default (WARM_ALTERNATE False): always the leader lineage. alternate=True: the old alternation of the two warm lineages."""
    runs = _warm_runs() if runs is None else runs
    lin = next_warm_lineage(runs) if (WARM_ALTERNATE if alternate is None else alternate) else WARM_LEADER
    if lin == WARM_SECOND: return lin, resolve_second_init(runs, status_path, compat, now)
    return lin, resolve_warm_init(previous_warm_init(runs), status_path, compat, now, prefix=None if not (WARM_ALTERNATE if alternate is None else alternate) else "")

# ---------------------------------------------------------------- evaluation
def held(lane, run, smoke):
    env = dict(os.environ, HELD_SPEC_OUT=str(run / "held-spec.json"), PYTHONUNBUFFERED="1"); env.pop("TI4_SD_EXCLUDE", None)
    if smoke: env["HELD_MAX_SHARDS"] = "3"
    th = str(LANES[lane]["eval_threads"])
    rc = run_child(lane, ["nice", "-n", "10", PY, f"{T}/strongdata/held_eval.py", str(run / "held.json"), f"{run.name}={run}/net/weights.t4w", "--threads", th],
                   run / "eval.log", env=env, cwd=T)
    if rc != 0: raise RuntimeError(f"held_eval rc={rc}")
    h = json.load(open(run / "held.json"))[run.name]; ref = json.load(open(W5F_HELD[0]))[W5F_HELD[1]]
    out = {}
    for s in ("ref4", "strong", "mixed"):
        out[s] = {"policy_ce": round(h[s]["policy_ce"], 4), "top1": round(h[s]["top1"], 4), "value_ce": round(h[s]["value_ce"], 4), "bss": round(h[s]["bss"] or 0, 4),
                  "d_policy_ce_vs_W5f": round(h[s]["policy_ce"] - ref[s]["policy_ce"], 4), "d_top1_vs_W5f": round(h[s]["top1"] - ref[s]["top1"], 4),
                  "d_value_ce_vs_W5f": round(h[s]["value_ce"] - ref[s]["value_ce"], 4), "d_bss_vs_W5f": round((h[s]["bss"] or 0) - (ref[s]["bss"] or 0), 4)}
    return out


NET_SEAT = ",sims={sims},m=8,gumbel=0,lead=product,hgate=1,reach=1"
FOUR_NET_NAMES = ["W5f", "candidate", "previous-warm-start", "latest-scratch"]


def alloc_block(run_name, smoke):
    """A fresh seed block for this run from the persistent locked counter (benchdata/counter.json). Never reused, even by failed runs."""
    BENCHDATA.mkdir(parents=True, exist_ok=True)
    with open(BENCHDATA / "counter.lock", "a+") as lk:
        fcntl.flock(lk, fcntl.LOCK_EX)
        cp = BENCHDATA / "counter.json"
        k = json.load(open(cp))["next_index"] if cp.exists() else 0
        json.dump({"next_index": k + 1, "last_run": run_name}, open(cp, "w"))
    base = BLOCK_FIRST + BLOCK_SIZE * k
    name = f"sched-bench-block-{base}-{run_name}"
    d = BENCHDATA / name; d.mkdir(parents=True, exist_ok=False)
    info = {"name": name, "base": base, "run": run_name, "smoke": bool(smoke), "status": "running", "created": now_berlin().isoformat(timespec="seconds"),
            "seed_layout": {"prior": [base + OFF_PRIOR, base + OFF_SCREEN - 1], "screen": [base + OFF_SCREEN, base + OFF_FOUR - 1], "four_net": [base + OFF_FOUR, base + BLOCK_SIZE - 1]}}
    json.dump(info, open(d / "block.json", "w"), indent=1)
    return info


def set_block(info, **kw):
    info.update(kw); json.dump(info, open(BENCHDATA / info["name"] / "block.json", "w"), indent=1)


def play_stage(lane, bdir, stage, source, rows, workers, log, rule_seats):
    """Play one bench stage (tables rows) and record every game (v5 generator format) under bdir/stage/. Resumable: the binary skips finished ids."""
    sd = bdir / stage; sd.mkdir(parents=True, exist_ok=True)
    tb = sd / "tables.jsonl"
    open(tb, "w").writelines(json.dumps(dict(r, source=source)) + "\n" for r in rows)
    record = free_gb() >= BENCH_RECORD_MIN_FREE_GB
    env = dict(os.environ, TI4_MCTS_CARD_SET="te", TI4_REACH_CACHE="1", TI4_MCTS_SPEED="1")
    cmd = ["nice", "-n", "10", BIN, "--tables", str(tb), "--out", str(sd / "results.jsonl"), "--workers", str(workers), "--bot-version", "10", "--no-support-trade",
           "--game-timeout", "7200", "--max-decisions", "15000"]
    if rule_seats: cmd.append("--rule-leadership-multi")
    if record: cmd += ["--starts-log", str(sd / "starts.log"), "--record", str(sd / "shards"), "--answer-log", str(sd / "answers.jsonl")]; env.update(REC_ENV)
    else: slog(f"{bdir.name}/{stage}: recording skipped, {free_gb():.1f} GB free < {BENCH_RECORD_MIN_FREE_GB}")
    rc = run_child(lane, cmd, log, env=env)
    json.dump({"source": source, "games": len(rows), "recorded": record, "rc": rc, "seeds": [rows[0]["seed"], rows[-1]["seed"]]}, open(sd / "stage.json", "w"))
    return rc


def rule_rows(source, base, n, net, sims):
    rows = []
    for i in range(n):
        p = (i // 24) % 4; seats = ["rule"] * 4
        seats[p] = f"mcts:net={net}" + NET_SEAT.format(sims=sims)
        rows.append({"id": f"{source}-{i}", "seed": base + i, "place": p, "seats": seats, "players": ["x"] * 4, "group": "a", "mine": [p], "net_role": source.rsplit("-", 1)[-1]})
    return rows


def four_net_rows(source, base, n, nets):
    """One game per seed with all four nets, permutation i % 24 of the nets over the places (every net in every seat equally often), netbench layout."""
    import itertools
    perms = list(itertools.permutations(range(4))); rows = []
    for i in range(n):
        pm = perms[i % 24]
        rows.append({"id": f"{source}-{i}", "seed": base + i, "place": pm.index(0), "seats": [f"mcts:net={nets[k]}" + NET_SEAT.format(sims="64/16") for k in pm],
                     "players": ["x"] * 4, "group": "four-net", "types": [FOUR_NET_NAMES[k] for k in pm]})
    return rows


def _summ():
    import importlib.util
    spec = importlib.util.spec_from_file_location("nextcp_summarize", f"{T}/nextcp/summarize.py"); m = importlib.util.module_from_spec(spec); spec.loader.exec_module(m)
    return m


def load_stage(path, lo, hi):
    d = {}
    if not os.path.exists(path): return d
    for l in open(path):
        try: r = json.loads(l)
        except Exception: continue
        if r.get("error") or not r.get("finished", True) or "vp" not in r or not lo <= r["seed"] < hi: continue
        pl, vp = r["place"], r["vp"]
        d[r["seed"]] = dict(win=r["z"][pl], vp=vp[pl], margin=vp[pl] - max(v for i, v in enumerate(vp) if i != pl), round=r["round"])
    return d


def paired_stage(bdir, kind, lo, n):
    a, r = load_stage(bdir / f"{kind}-net/results.jsonl", lo, lo + n), load_stage(bdir / f"{kind}-w5f/results.jsonl", lo, lo + n); common = sorted(set(a) & set(r))
    if not common: return None
    m = _summ()
    out = {"seeds": len(common), "seed_range": [lo, lo + n - 1], "win": round(100 * sum(a[s]["win"] for s in common) / len(common), 2),
           "W5f_win": round(100 * sum(r[s]["win"] for s in common) / len(common), 2)}
    for k in ("win", "vp", "margin", "round"):
        f = 100 if k == "win" else 1; mm, se = m.ms([(a[s][k] - r[s][k]) * f for s in common]); out[f"d_{k}"] = round(mm, 3); out[f"d_{k}_se"] = round(se, 3)
    return out


def four_net_summary(bdir, base_lo, n):
    rows = {}
    for l in open(bdir / "four-net/tables.jsonl"):
        t = json.loads(l); rows[t["id"]] = t["types"]
    wins = {k: [] for k in FOUR_NET_NAMES}; vps = {k: [] for k in FOUR_NET_NAMES}
    for l in open(bdir / "four-net/results.jsonl"):
        try: r = json.loads(l)
        except Exception: continue
        if r.get("error") or not r.get("finished", True) or "z" not in r or r["id"] not in rows: continue
        for pl, k in enumerate(rows[r["id"]]): wins[k].append(r["z"][pl]); vps[k].append(r["vp"][pl])
    m = _summ(); out = {"games": len(next(iter(wins.values()))), "seed_range": [base_lo, base_lo + n - 1]}
    for k in FOUR_NET_NAMES:
        if wins[k]: mm, se = m.ms([100 * w for w in wins[k]]); out[k] = {"win": round(mm, 2), "win_se": round(se, 2), "vp": round(sum(vps[k]) / len(vps[k]), 3)}
    return out


def four_net_set(run, smoke):
    """Fixed, named set: W5f, this run's net, the previous finished warm-start run's net, the latest finished scratch net. None when a member is missing."""
    def last(lane):
        for r in reversed(runs_of(lane)):
            w = Path(r["out"]) / "net/weights.t4w"
            if r["name"] != run.name and w.exists(): return str(w)
    nets = [W5F, str(run / "net/weights.t4w"), last("warm-start"), last("scratch")]
    if None in nets:
        if not smoke: return None, [n for n, x in zip(FOUR_NET_NAMES, nets) if x is None]
        nets = [x or W5F for x in nets]        # smoke only: no history in the smoke root, fill with W5f so the path is exercised
    return nets, []


def evaluate(lane, run, smoke, block, four_games=0):
    L = LANES[lane]; ev = {"held": held(lane, run, smoke), "bench_block": block["name"], "bench_base": block["base"]}
    bdir = BENCHDATA / block["name"]; base = block["base"]; n_prior = 8 if smoke else 480
    net = str(run / "net/weights.t4w"); log = run / "eval.log"; w = L["eval_threads"]; tag = f"sched-bench-{run.name}"
    # prior-only: W5f and the net on the SAME fresh seeds (paired), all recorded
    play_stage(lane, bdir, "prior-w5f", f"{tag}-prior-w5f", rule_rows(f"{tag}-prior-w5f", base + OFF_PRIOR, n_prior, W5F, "1/1"), w, log, True)
    play_stage(lane, bdir, "prior-net", f"{tag}-prior-net", rule_rows(f"{tag}-prior-net", base + OFF_PRIOR, n_prior, net, "1/1"), w, log, True)
    ev["prior_only"] = paired_stage(bdir, "prior", base + OFF_PRIOR, n_prior)
    if four_games:    # optional, only on explicit --four-net N (no longer tied to the removed 64/16 screen)
        nets, missing = four_net_set(run, smoke)
        if nets is None: ev["four_net"] = {"skipped": f"missing {missing}"}
        else:
            src = f"{tag}-four-net"
            play_stage(lane, bdir, "four-net", src, four_net_rows(src, base + OFF_FOUR, four_games, nets), w, log, False)
            ev["four_net"] = dict(four_net_summary(bdir, base + OFF_FOUR, four_games), nets=dict(zip(FOUR_NET_NAMES, nets)))
    return ev


def finish_block(block, ok):
    """Mark the block finished (counts as training data for LATER runs) and drop the answer logs (replay aid only, ~10 KB/game)."""
    bdir = BENCHDATA / block["name"]
    for f in bdir.glob("*/answers.jsonl"): f.unlink()
    set_block(block, status="finished" if ok else "incomplete", finished=now_berlin().isoformat(timespec="seconds"))


def prune_benchdata():
    """Prior-only shards (sims 1/1, never trained on) are deleted PRIOR_SHARD_DAYS after their block finished; results, tables and the 64/16 + four-net shards stay."""
    for bj in BENCHDATA.glob("*/block.json"):
        b = json.load(open(bj))
        if not b.get("finished"): continue
        age = (now_berlin() - dt.datetime.fromisoformat(b["finished"])).total_seconds() / 86400
        if age < PRIOR_SHARD_DAYS: continue
        for st in ("prior-w5f", "prior-net"):
            sh = bj.parent / st / "shards"
            if sh.exists(): shutil.rmtree(sh); slog(f"prune bench shards {sh}")


# ---------------------------------------------------------------- scratch lineage
def runs_of(lane):
    out = []
    if (ROOT / "runs.jsonl").exists():
        for l in open(ROOT / "runs.jsonl"):
            try: r = json.loads(l)
            except Exception: continue
            if r.get("lane") == lane and r.get("status") == "ok" and not r.get("smoke"): out.append(r)
    return out


def scratch_parent():
    """Continue the previous day's scratch net while the lineage improves (its ref4 held CE not worse than its own parent's); else restart."""
    rs = runs_of("scratch")
    if not rs: return f"scratch:{CK9}", "no earlier scratch run: random init"
    last = rs[-1]; w = Path(last["out"]) / "net/weights.t4w"
    if not w.exists(): return f"scratch:{CK9}", f"previous run {last['name']} has no weights: random init"
    par = next((r for r in rs if r["name"] == last.get("parent")), None)
    if par and last["eval"]["held"]["ref4"]["policy_ce"] > par["eval"]["held"]["ref4"]["policy_ce"]:
        return f"scratch:{CK9}", f"{last['name']} got worse than its parent {par['name']} on ref4: restart from random init"
    return str(w), f"continue {last['name']} (ref4 CE {last['eval']['held']['ref4']['policy_ce']}) on the larger data: keeps its compute, the curve is data+compute limited"


def scratch_budget():
    """-> (samples, measured rate per hour, safety stop in minutes). Samples fixed (SCRATCH_SAMPLES). Rate: the SLOWER of the last two FINISHED scratch runs
    (runs_of only returns status ok lines, which are written when a run ends, so a run still alive never contributes; the slower one because a run that trained
    next to another scratch run is slower, and a too-high rate would cut training short by the safety stop)."""
    rs = [r for r in runs_of("scratch") if r.get("train", {}).get("seconds")]
    rate = min(r["train"]["steps"] * 256 / r["train"]["seconds"] * 3600 for r in rs[-2:]) if rs else SCRATCH_DEFAULT_RATE
    return SCRATCH_SAMPLES, rate, int(SCRATCH_SAMPLES / rate * 60 * SCRATCH_SAFETY_FACTOR)


def scratch_lineage(name, init):
    """Lineage = the random-init root run's name. A random-init run is its own root (parent None); a continued run inherits its parent's lineage."""
    if init.startswith("scratch:"): return None, name
    par = Path(init).parent.parent.name
    pr = next((r for r in runs_of("scratch") if r["name"] == par), None)
    return par, (pr or {}).get("lineage") or par


# ---------------------------------------------------------------- pruning
def prune(lane):
    rs = [r for r in runs_of(lane)]
    keep = {r["name"] for r in rs[-KEEP_PER_LANE:]} | {r["name"] for r in rs if r.get("eval", {}).get("s2_screen_triggered")}
    if lane == "scratch" and rs: keep.add(rs[-1].get("parent") or "")
    for r in rs:
        if r["name"] in keep: continue
        for f in ("net/weights.t4w", "net/model.pt"):
            p = Path(r["out"]) / f
            if p.exists(): p.unlink(); slog(f"prune {p}")


# ---------------------------------------------------------------- one run
def report(run, rec):
    h = rec.get("eval", {}).get("held", {}); po = rec.get("eval", {}).get("prior_only") or {}; s2 = rec.get("eval", {}).get("s2_screen_64_16")
    c = rec.get("counts", {}); tr = rec.get("train", {}); sn = rec.get("snapshot", {})
    L = [f"# {rec['name']} ({rec['lane']}){' SMOKE' if rec.get('smoke') else ''}", "",
         f"status {rec['status']}; {rec['started']} -> {rec.get('ended')}; wall {rec.get('wall_minutes')} min; load {rec.get('load_start')} -> {rec.get('load_end')}", "",
         f"* init: {tr.get('init', rec.get('init'))} ({rec.get('init_reason', 'W5f warm start')})",
         *([f"* scratch lineage {rec['lineage']} (parent {rec.get('parent')}, init kind {rec.get('init_kind')})"] if rec.get('lineage') and rec['lane'] == "scratch" else []),
         *([f"* warm lineage {rec['lineage']} ({'alternates with warm-second: init = league leader by the opponent-fit rating' if rec['lineage'] == WARM_LEADER else 'alternates with warm-leader: init = previous warm-second output, first/failed -> best scratch net'}); init {rec.get('init_net')}"] if rec['lane'] == "warm-start" else []),
         *([f"* init net {rec['init_net']}: league win {100*rec['init_league']['win_prob']:.2f} % +- {100*rec['init_league']['se']:.2f}, {rec['init_league']['seat_games']} seat games; previous init {rec.get('init_previous')}; hysteresis kept previous: {rec.get('init_hysteresis_kept')}"] if rec.get('init_league') else
           ([f"* init net {rec['init_net']} (no league data); previous init {rec.get('init_previous')}"] if rec.get('init_net') else [])),
         "* comparison reference stays W5f (held deltas, prior-only pairing) whatever the init",
         f"* sources: {sn.get('sources')}; turn-horizon seats excluded: {sn.get('th', {}).get('exclude')} ({sn.get('th', {}).get('listed')} recorded th seats listed; "
         f"{c.get('v5dsnap', {}).get('th_excluded')} snapshot records dropped)",
         f"* snapshot: {sn.get('results_lines')} result lines; train games {sn.get('train_games')} (seeds {sn.get('seed_range')}), held left out {sn.get('held_games_left_out')}, "
         f"duplicate ids {len(sn.get('duplicate_ids', []))}, bench seeds {sn.get('bench_seeds')}, in loop reshard {sn.get('in_loop_reshard')}, no shard {sn.get('no_shard')}",
         f"* records (13-kind, policy target): all {c.get('total', {}).get('all')}, strong {c.get('total', {}).get('strong')} "
         f"({100 * c.get('total', {}).get('strong', 0) / max(1, c.get('total', {}).get('all', 1)):.1f} % of records), games {c.get('total', {}).get('games')}; "
         f"strong share per pass {tr.get('strong_share_per_pass')}",
         f"* training: budget {tr.get('samples_budget')} samples, steps {tr.get('steps')}, seen self-play {tr.get('selfplay_samples')} / imitation {tr.get('imitation_samples')}, "
         f"{tr.get('seconds')} s", "",
         "| held set | policy CE | top-1 | value CE | BSS | d CE vs W5f | d top-1 | d value CE | d BSS |", "|---|---|---|---|---|---|---|---|---|"]
    for s in ("ref4", "strong", "mixed"):
        x = h.get(s)
        if x: L.append(f"| {s} | {x['policy_ce']} | {x['top1']} | {x['value_ce']} | {x['bss']} | {x['d_policy_ce_vs_W5f']:+.4f} | {x['d_top1_vs_W5f']:+.4f} | {x['d_value_ce_vs_W5f']:+.4f} | {x['d_bss_vs_W5f']:+.4f} |")
    bd = sn.get("bench_data") or {}
    L += ["", f"* fresh-seed bench block {rec.get('bench_block')} (seeds {rec.get('bench_seeds')}); earlier bench data in this training snapshot: {bd.get('blocks')} finished blocks/tables, "
          f"{bd.get('games')} games (held out seed % 20 == 19: {bd.get('held_left_out')})"]
    if po: L += ["", f"Prior-only (sims 1/1, {po['seeds']} fresh seeds {po['seed_range']}, 3 rule bots v10, paired vs W5f {po['W5f_win']} %): win {po['win']} %, "
                 f"d win {po['d_win']:+.2f} +- {po['d_win_se']:.2f} pp, d VP {po['d_vp']:+.3f}, d margin {po['d_margin']:+.3f}"]
    if s2: L += ["", f"64/16 SCREEN ({s2['seeds']} seeds, paired vs W5f {s2['W5f_win']} %): d win {s2['d_win']:+.2f} +- {s2['d_win_se']:.2f} pp, d VP {s2['d_vp']:+.3f}. "
                 "Screen only, nothing adopted."]
    fn = (rec.get("eval") or {}).get("four_net")
    if fn and "skipped" in fn: L += ["", f"Four-net table skipped: {fn['skipped']}."]
    elif fn: L += ["", f"Four-net table (64/16, {fn['games']} games, seeds {fn['seed_range']}, one seat each, seat balanced): " + "; ".join(f"{k} win {fn[k]['win']} +- {fn[k]['win_se']} %, VP {fn[k]['vp']}" for k in FOUR_NET_NAMES if k in fn)]
    if rec.get("error"): L += ["", f"ERROR: {rec['error']}"]
    open(run / "report.md", "w").write("\n".join(L) + "\n")


class Stopped(Exception): pass


def _on_term(sig, frame): raise Stopped("SIGTERM (sched.py stop)")


def do_run(lane, name, a):
    global RUN_NAME, LOCK_FD
    RUN_NAME = name; a.sources = a.sources or LANES[lane]["sources"]
    signal.signal(signal.SIGTERM, _on_term)
    run = ROOT / name; run.mkdir(parents=True, exist_ok=True)
    LOCK_FD = lock_run(name)
    if LOCK_FD is None: slog(f"{name}: already running (lock held): not started twice"); return
    marker = inflight_path(name)
    if not a.resume_run:
        write_json(marker, {"lane": lane, "name": name, "args": run_args(a), "failures": 0, "resumes": 0, "progress": None})
    state = (read_json(run / "state.json") or {}) if a.resume_run else {}
    t0 = time.time()
    rec = state.get("rec") or {"name": name, "lane": lane, "out": str(run), "smoke": a.smoke, "started": now_berlin().isoformat(timespec="seconds"), "load_start": load1(), "free_gb_start": round(free_gb(), 1)}
    opts = state.get("opts") or {"samples": 0, "max_minutes": 300}
    block = state.get("block")

    def keep(): write_json(run / "state.json", {"rec": rec, "opts": opts, "block": block})

    try:
        L = LANES[lane]
        if not block:
            if lane == "scratch":
                if a.scratch_init == "continue": init, why = scratch_parent()
                else: init, why = f"scratch:{CK9}", "random init (true from-scratch net; user 2026-11-22)"
                s, rate, stop_min = scratch_budget()
                opts.update(scratch_init=init, samples=s, max_minutes=stop_min)
                parent, lineage = scratch_lineage(name, init)
                rec.update(init=init, init_reason=why, init_kind="random" if init.startswith("scratch:") else "continue", parent=parent, lineage=lineage,
                           budget_estimate=f"{(a.samples or s) / 1e6:.0f}M samples at {rate / 1e6:.2f}M samples/h -> {(a.samples or s) / rate:.1f} h training on 1 thread, safety stop {stop_min / 60:.1f} h")
            if lane == "warm-start":
                lin, wi = choose_warm_init(); opts["warm_init"] = wi
                rec.update(lineage=lin, init=wi["init"], init_net=wi["net"], init_reason=wi["reason"], init_league=wi["league"], init_previous=wi["previous"], init_hysteresis_kept=wi["hysteresis_kept"])
            if a.smoke: opts.update(samples=40_000 if lane == "warm-start" else 20_000, max_minutes=20)
            if a.samples:
                opts["samples"] = a.samples
                if lane == "scratch" and not a.smoke: opts["max_minutes"] = int(a.samples / rate * 60 * SCRATCH_SAFETY_FACTOR)
            slog(f"{name}: start {lane} smoke={a.smoke} th_exclude={not a.no_th_exclude} sources={a.sources} {rec.get('budget_estimate', '')} {rec.get('init_reason', '')}")
            block = alloc_block(name, a.smoke); rec["bench_block"] = block["name"]; rec["bench_seeds"] = block["seed_layout"]
            slog(f"{name}: bench block {block['name']} seeds {block['base']}..{block['base'] + BLOCK_SIZE - 1}, four-net games {a.four_net or 0}")
            keep()
        else:
            slog(f"{name}: resumed ({'snapshot kept' if rec.get('snapshot') else 'no snapshot yet'})")
            set_block(block, status="running")
        if not (rec.get("snapshot") and (run / "snapshot.json").exists()):
            shutil.rmtree(run / "data", ignore_errors=True)        # group dirs of an unfinished snapshot
            rec["snapshot"] = snapshot(run, a.sources, a.smoke, not a.no_th_exclude, L["threads"], bench_data=not a.no_bench_data, current_block=block["name"])
            keep()
            slog(f"{name}: snapshot {rec['snapshot']['train_games']} train games, {len(rec['snapshot']['duplicate_ids'])} dup ids, th listed {rec['snapshot']['th'].get('listed')}")
        if not rec.get("counts"):
            rec["counts"] = count_snapshot(run, rec["snapshot"], L["threads"])
            keep()
            slog(f"{name}: counts all {rec['counts']['total']['all']} strong {rec['counts']['total']['strong']}")
        rec["train"] = train(lane, run, rec["snapshot"], rec["counts"], opts)
        keep()
        slog(f"{name}: trained {rec['train']['steps']} steps in {rec['train']['seconds']} s")
        if (run / "held.json").exists() and read_json(run / "held.json") is None: (run / "held.json").unlink()      # cut off mid write
        rec["eval"] = evaluate(lane, run, a.smoke, block, a.four_net or 0)
        finish_block(block, True)
        rec["status"] = "ok"; rec.pop("error", None)
    except Exception as e:
        import traceback
        rec["status"] = "interrupted" if isinstance(e, Stopped) else "failed"; rec["error"] = f"{type(e).__name__}: {e}"; open(run / "error.txt", "w").write(traceback.format_exc())
    resumable = rec["status"] != "ok" and marker.exists()      # abandon / stop remove the marker first
    if rec["status"] != "ok" and not resumable and block and (BENCHDATA / block["name"] / "block.json").exists(): finish_block(block, False)
    rec.update(ended=now_berlin().isoformat(timespec="seconds"), wall_minutes=round((time.time() - t0) / 60, 1), load_end=load1(), free_gb_end=round(free_gb(), 1))
    report(run, rec)
    append_runs({k: v for k, v in rec.items() if k != "counts"} | {"counts_total": (rec.get("counts") or {}).get("total")})
    slog(f"{name}: {rec['status']} in {rec['wall_minutes']} min {rec.get('error', '')}{' (will be resumed by a later tick)' if resumable else ''}")
    if rec["status"] == "ok":
        for f in (run / "net").glob("ckpt-*"): f.unlink()
        marker.unlink(missing_ok=True); inflight_path(name, "lock").unlink(missing_ok=True)
        if not a.smoke: prune(lane)
    prune_benchdata()


# ---------------------------------------------------------------- resume
def run_args(a):
    return {"sources": a.sources, "smoke": a.smoke, "no_th_exclude": a.no_th_exclude, "samples": a.samples, "no_bench_data": a.no_bench_data,
            "scratch_init": a.scratch_init, "four_net": a.four_net}


def run_argv(lane, name, d):
    """The `sched.py run` command line of a run with options d (see run_args)."""
    return [sys.executable, str(HERE / "sched.py"), "run", lane, name, "--sources", d.get("sources") or LANES[lane]["sources"]] + (["--smoke"] if d.get("smoke") else []) + \
           (["--no-th-exclude"] if d.get("no_th_exclude") else []) + (["--samples", str(d["samples"])] if d.get("samples") else []) + \
           (["--no-bench-data"] if d.get("no_bench_data") else []) + (["--scratch-init", d["scratch_init"]] if d.get("scratch_init", "random") != "random" else []) + \
           (["--four-net", str(d["four_net"])] if d.get("four_net") is not None else [])


def spawn(lane, name, argv):
    with open(ROOT / name / "run.out", "a") as out:
        p = subprocess.Popen(argv, cwd=T, stdin=subprocess.DEVNULL, stdout=out, stderr=subprocess.STDOUT, start_new_session=True)
    (ROOT / "pids").mkdir(exist_ok=True)
    json.dump({"runner": p.pid, "name": name, "lane": lane}, open(pidfile(lane, name), "w"))
    return p


def progress_of(name):
    """What a run has on disk: it advancing between two resumes resets the failure count."""
    run = ROOT / name
    steps = [int(p.stem.split("-")[1]) for p in (run / "net").glob("ckpt-*.pt")]
    st = read_json(run / "state.json") or {}
    block = (st.get("block") or {}).get("name")
    bench = sum(p.stat().st_size for p in (BENCHDATA / block).glob("*/results.jsonl")) if block else 0
    return [max(steps, default=0), bool((st.get("rec") or {}).get("counts")), (run / "net/train.json").exists(), bench]


def resume_interrupted():
    """Start again every in-flight run that no process holds (process death, crash, reboot)."""
    for m in sorted((ROOT / "inflight").glob("*.json")):
        d = read_json(m)
        if not d: continue
        lane, name = d["lane"], d["name"]
        fd = lock_run(name)
        if fd is None: continue                                   # alive
        os.close(fd)
        alive = lane_runs(lane)
        if any(r["name"] == name for r in alive) or len(alive) >= (SCRATCH_MAX_CONCURRENT if lane == "scratch" else 1): continue
        if free_gb() < DISK_MIN_GB: slog(f"RESUME {name} waits: disk {free_gb():.1f} GB free"); continue
        now = progress_of(name)
        if d.get("progress") is not None and now != d["progress"]: d["failures"] = 0
        if d["failures"] >= MAX_RESUMES or d["resumes"] >= MAX_RESUMES_TOTAL:
            slog(f"GIVE UP on {name}: {d['failures']} resumes without progress, {d['resumes']} in all; its checkpoints stay in {ROOT / name / 'net'}")
            forget(name, "gave-up"); continue
        d.update(failures=d["failures"] + 1, resumes=d["resumes"] + 1, progress=now)
        write_json(m, d)
        p = spawn(lane, name, run_argv(lane, name, d["args"]) + ["--resume-run"])
        slog(f"RESUME {lane} {name} pid {p.pid} (resume {d['resumes']}, checkpoint step {now[0]})")


def forget(name, why):
    """Take a run out of flight: it is not resumed, its bench block is closed."""
    m = inflight_path(name)
    if m.exists(): os.replace(m, inflight_path(name, why))
    block = (read_json(ROOT / name / "state.json") or {}).get("block")
    if block and (BENCHDATA / block["name"] / "block.json").exists(): finish_block(block, False)


def abandon(name):
    """End a run for good: not resumed, its own processes stopped."""
    forget(name, "abandoned")
    for p in sorted((ROOT / "pids").glob("*.json")):
        d = read_json(p)
        if not d or d.get("name") != name: continue
        for role, marker in (("child", d.get("child_marker", "\0")), ("runner", f" {name} ")):
            pid = d.get(role)
            if pid and marker in cmdline(pid): os.kill(pid, signal.SIGTERM); slog(f"ABANDON {name}: killed {role} pid {pid}")
    slog(f"ABANDON {name}")


# ---------------------------------------------------------------- launch / tick / stop
def launch_blocker(lane):
    """Why a launch of this lane must be skipped now (None = free). One run per lane at a time, except scratch (~41 h runs): up to SCRATCH_MAX_CONCURRENT alive.
    The disk check applies to every launch, so each additional scratch run needs its own >= DISK_MIN_GB + 2 free."""
    alive = lane_runs(lane); limit = SCRATCH_MAX_CONCURRENT if lane == "scratch" else 1
    if len(alive) >= limit:
        if lane == "scratch": return f"{len(alive)} of {limit} scratch runs alive ({describe_alive(alive)}); at most {limit} scratch runs at a time"
        return f"{alive[0]['name']} still running (pid {alive[0]['runner']})"
    if free_gb() < DISK_MIN_GB + 2: return f"disk {free_gb():.1f} GB free"
    return None


def launch(lane, a, reason="manual"):
    why = launch_blocker(lane)
    if why:
        slog(f"SKIP {lane} ({reason}): {why}")
        append_runs({"lane": lane, "status": "skipped", "reason": why, "at": now_berlin().isoformat(timespec="seconds")}); return
    t = now_berlin()
    name = a.name or ("smoke-" if a.smoke else "") + (f"warm-start-{t:%Y%m%d-%H%M}" if lane == "warm-start" else f"scratch-{t:%Y%m%d}")
    while (ROOT / name).exists(): name += "-b"
    (ROOT / name).mkdir(parents=True); (ROOT / "pids").mkdir(exist_ok=True)
    for old in (ROOT / "pids").glob("*.json"):       # stale pid files of dead runs (not alive per lane_runs): tidy up
        try: d = json.load(open(old))
        except Exception: continue
        if d.get("name") not in [r["name"] for r in lane_runs(d.get("lane"))]: old.unlink(missing_ok=True)
    p = spawn(lane, name, run_argv(lane, name, run_args(a)))
    slog(f"LAUNCH {lane} {name} pid {p.pid} ({reason})")


def tick(a):
    """Launch rule: a lane is considered at its Berlin slot hours (first 30 min); it launches iff no run of that lane is alive (launch_blocker). Scratch: slot 12:00,
    so with ~41 h runs it launches at the first 12:00 after the previous run finished and skips (logged) the 12:00 slots in between."""
    if a.check: return tick_check(a)
    if (ROOT / "DISABLED").exists(): return
    t = now_berlin()
    resume_interrupted()                     # first: a resumed run counts against its lane's limit
    for lane, L in LANES.items():
        if t.hour in L["hours"] and t.minute < 30: launch(lane, a, reason=f"timer {t:%H:%M}")


def tick_check(a):
    """Dry run: what the tick would do at a Berlin time (--at, default now) given the CURRENT process state. Writes nothing."""
    t = dt.datetime.strptime(a.at, "%Y-%m-%d %H:%M").replace(tzinfo=BERLIN) if a.at else now_berlin()
    print(f"tick check for {t:%Y-%m-%d %H:%M} Berlin; DISABLED={(ROOT / 'DISABLED').exists()}")
    for lane, L in LANES.items():
        alive = lane_runs(lane); limit = SCRATCH_MAX_CONCURRENT if lane == "scratch" else 1
        print(f"  {lane}: alive {len(alive)} of {limit} allowed: {describe_alive(alive)}")
        if t.hour not in L["hours"] or t.minute >= 30: print(f"    not a slot (slot hours {list(L['hours'])}); no launch attempted"); continue
        why = launch_blocker(lane)
        print("    " + (f"SKIP: {why}" if why else f"LAUNCH {lane}-{t:%Y%m%d}" if lane == "scratch" else "LAUNCH"))
    if a.at: print("  (alive state is the current one, not a forecast)")


def pool_window_check(a):
    """Read-only dry run of the warm-start data mix: which games the next warm run would train on, counted per source. Writes nothing."""
    t0 = time.time(); train, held, stats, lines, by_id, dups, errors, info = snapshot_games(a.max_lines)
    sel, st = pool_window(train, info)
    print(json.dumps({"results_lines": lines, "snapshot_train_games": len(train), "held_left_out": len(held), **stats, "pool_window": st,
                      "warm_mix_dirs": {"v5dsnap (pool window)": len(sel), "pre-pool v5d": 0, "v5all": 0, "v5call": 0, "v5dall": 0, "U": 0, "bench data": 0},
                      "seconds": round(time.time() - t0, 1)}, indent=1))
    if a.compare:
        ref = sorted(tuple(x) for x in json.load(open(a.compare))); mine = sorted(tuple(x) for x in sel)
        print(f"compare with {a.compare}: {len(ref)} reference games, {len(mine)} selected, identical={ref == mine}, "
              f"common seeds {len({x[0] for x in ref} & {x[0] for x in mine})}")


def stop():
    cur = subprocess.run(["crontab", "-l"], capture_output=True, text=True).stdout
    new = "".join(l + "\n" for l in cur.splitlines() if CRON_TAG not in l)
    subprocess.run(["crontab", "-"], input=new, text=True, check=True)
    (ROOT / "DISABLED").write_text(now_berlin().isoformat() + "\n")
    slog("STOP: cron line removed, DISABLED written")
    for m in sorted((ROOT / "inflight").glob("*.json")):
        forget(m.stem, "stopped")          # a deliberate stop: never resumed
    for p in sorted((ROOT / "pids").glob("*.json")):
        d = json.load(open(p))
        for role, marker in (("child", d.get("child_marker", "\0")), ("runner", "sched.py run")):
            pid = d.get(role)
            if pid and marker in cmdline(pid):
                os.kill(pid, signal.SIGTERM); slog(f"STOP: killed {role} pid {pid} of {d.get('name')} ({marker})")
        p.unlink()


def enable():
    (ROOT / "DISABLED").unlink(missing_ok=True)
    cur = subprocess.run(["crontab", "-l"], capture_output=True, text=True).stdout
    keep = [l for l in cur.splitlines() if CRON_TAG not in l]
    keep.append(f"0 * * * * cd {T} && {PY} {HERE}/sched.py tick >> {ROOT}/cron.log 2>&1 {CRON_TAG}")
    subprocess.run(["crontab", "-"], input="\n".join(keep) + "\n", text=True, check=True)
    slog(f"ENABLE: cron line installed (hourly tick; warm-start at 00/06/12/18 Berlin, scratch slot 12 Berlin, up to {SCRATCH_MAX_CONCURRENT} scratch runs at a time, other lanes one)")


def status():
    print("cron:", [l for l in subprocess.run(["crontab", "-l"], capture_output=True, text=True).stdout.splitlines() if CRON_TAG in l])
    print("disabled:", (ROOT / "DISABLED").exists())
    for lane in LANES:
        r = lane_runs(lane); print(lane, f"running {len(r)}" if r else "idle", r or "")
    if (ROOT / "runs.jsonl").exists():
        for l in open(ROOT / "runs.jsonl").readlines()[-8:]:
            r = json.loads(l); print(r.get("name"), r.get("status"), r.get("wall_minutes"), (r.get("eval") or {}).get("prior_only"))


if __name__ == "__main__":
    ap = argparse.ArgumentParser(); ap.add_argument("cmd", choices=["tick", "launch", "run", "stop", "enable", "status", "warm-init", "pool-window-check", "abandon"])
    ap.add_argument("lane", nargs="?", help=f"{' | '.join(LANES)} (abandon: the run name)"); ap.add_argument("name", nargs="?")
    ap.add_argument("--resume-run", action="store_true", help="run only: continue an interrupted run (set by the tick)")
    ap.add_argument("--smoke", action="store_true"); ap.add_argument("--no-th-exclude", action="store_true")
    ap.add_argument("--sources", choices=["v5family", "v5d-only", "pool-window"], default=None, help="default per lane: warm-start pool-window, scratch v5family")
    ap.add_argument("--max-lines", type=int, default=None, help="pool-window-check: read only the first N results lines (e.g. 333764 = the paused state)")
    ap.add_argument("--compare", default=None, help="pool-window-check: games.json of a recency-window view to compare the selection with"); ap.add_argument("--samples", type=int, default=0)
    ap.add_argument("--no-bench-data", action="store_true", help="do not add earlier bench blocks / netbench-v5 to the training snapshot")
    ap.add_argument("--check", action="store_true", help="tick only: dry run of the launch decision, no launch")
    ap.add_argument("--at", default=None, help="with tick --check: Berlin time 'YYYY-MM-DD HH:MM' (default now)")
    ap.add_argument("--scratch-init", choices=["random", "continue"], default="random", help="scratch lane: random init (default) or continue the previous scratch net (old behaviour)")
    ap.add_argument("--four-net", type=int, default=None, help="games of the optional 4-net table (64/16 stage); default 0 (off)")
    a = ap.parse_args()
    if a.cmd in ("launch", "run") and a.lane not in LANES: ap.error(f"lane must be one of {list(LANES)}")
    if a.cmd == "abandon" and not a.lane: ap.error("abandon NAME")
    if a.cmd == "tick": tick(a)
    elif a.cmd == "abandon": abandon(a.lane)
    elif a.cmd == "launch": launch(a.lane, a)
    elif a.cmd == "run": do_run(a.lane, a.name, a)
    elif a.cmd == "warm-init": print(json.dumps(dict(zip(("lineage", "init"), choose_warm_init())), indent=1))   # read-only dry run: which lineage + init the next warm run would get
    elif a.cmd == "pool-window-check": pool_window_check(a)
    elif a.cmd == "stop": stop()
    elif a.cmd == "enable": enable()
    else: status()
