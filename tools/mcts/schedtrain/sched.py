#!/root/mcts-venv/bin/python
"""Scheduled training on the live v5d generation data (docs/MCTS_SCHEDULED_TRAINING.md).

    sched.py tick                       cron, every hour at :00 UTC: launches the lanes whose Berlin trigger hour it is
    sched.py launch LANE [--smoke] [--name N] [--no-th-exclude] [--sources v5family|v5d-only]
                                        start one run detached (skipped and logged if the lane is still running)
    sched.py run LANE NAME [opts]       the run itself (what launch starts)
    sched.py enable | stop | status     install the cron line | cancel the schedule and kill only these jobs (exact PIDs) | show

Lanes:
  warm-start  every 6 h (00/06/12/18 Berlin): W5f warm start, strong-weighted (strong x3 per pass), all v5-family records x1,
              4M samples, lr 3e-4, imitation 0.03/0.02 = 5% total (user 2026-11-20; was 0.10/0.05), 3 threads, nice 10
  scratch     daily 12:00 Berlin: strong records only, d48 2+2 blocks mean pool 3 heads ff 96 (ck9 architecture, 13-kind layout),
              imitation 0.07/0.03 = 10% total (user 2026-11-20; was 0.30/0.10), 1 thread, nice 10; continues the previous day's scratch net while that lineage keeps improving
Every run: per-run data snapshot (finished, deduped, non-bench v5d games; held-out seed % 20 == 19), turn-horizon seats excluded by
default, held error vs the deep references, prior-only bench (480 seeds, sims 1/1) paired vs W5f, 64/16 screen (960 seeds) only when
the held CE beats W5f clearly. Output /root/deploytmp/scheduled-training/<name>/, one line per run in runs.jsonl. Nothing is deployed.
"""
import argparse, datetime as dt, fcntl, glob, json, math, os, re, shutil, signal, subprocess, sys, time
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
from zoneinfo import ZoneInfo

HERE = Path(__file__).resolve().parent
T = str(HERE.parent)                                   # tools/mcts (this worktree: sdselect + thexclude hook)
sys.path.insert(0, str(HERE.parent / "strongdata")); sys.path.insert(0, T)
ROOT = Path(os.environ.get("SCHED_ROOT", "/root/deploytmp/scheduled-training"))
PY = "/root/mcts-venv/bin/python"; BIN = str(ROOT / "bin/mcts_tables")
D = "/root/deploytmp/diversity"; V = f"{D}/v5d"; R = "/root/deploytmp/reach"; F = "/root/deploytmp/features-v3"
W5F = f"{R}/nets/reach-w5f/weights.t4w"; CK9 = f"{D}/nets/ck9/weights.t4w"
STATIC = {"v5all": f"{D}/data/v5all-train", "v5call": f"{D}/data/v5call-train", "v5dall": f"{D}/data/v5dall-train", "U": "/root/deploytmp/u256gen/data/U-train"}
STATIC_COUNTS = "/root/deploytmp/nextcp-target/counts.json"      # those four dirs are frozen (no loop reshard since 2026-11-16)
W5F_HELD = ("/root/deploytmp/nextcp-target/held.json", "W5f")
BERLIN = ZoneInfo("Europe/Berlin")
CRON_TAG = "# ti4-scheduled-training"
LANES = {
    "warm-start": dict(hours=(0, 6, 12, 18), threads=3, eval_threads=2, samples=4_000_000, imit=(0.03, 0.02), strong_extra=2),
    "scratch": dict(hours=(12,), threads=1, eval_threads=1, imit=(0.07, 0.03), strong_extra=0),
}
SCRATCH_TRAIN_HOURS = 20.0          # 22 h window: 20 h training + snapshot / count / eval
SCRATCH_DEFAULT_RATE = 4.0e6        # samples per hour at 1 thread, conservative (scratchcurve 100 % arm: 16M in 3.36 h = 4.77M/h), until a run measured it
KEEP_PER_LANE = 3
DISK_MIN_GB = 30
CLEAR_MARGIN = 0.010                # held policy CE better than W5f by >= this on ref4 AND strong -> 64/16 screen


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
def pidfile(lane): return ROOT / "pids" / f"{lane}.json"


def cmdline(pid):
    try: return open(f"/proc/{pid}/cmdline", "rb").read().replace(b"\0", b" ").decode(errors="replace")
    except OSError: return ""


def lane_running(lane):
    p = pidfile(lane)
    if not p.exists(): return None
    try: d = json.load(open(p))
    except Exception: return None
    c = cmdline(d.get("runner", -1))
    return d if (c and "sched.py run" in c and f" {lane} " in c + " ") else None


def set_child(lane, pid, cmd):
    p = pidfile(lane); d = json.load(open(p)); d["child"] = pid; d["child_marker"] = cmd; json.dump(d, open(p, "w"))


def run_child(lane, cmd, log, env=None, cwd=None):
    """Run one step as a child whose exact PID is recorded for `stop`."""
    with open(log, "a") as lf:
        p = subprocess.Popen(cmd, cwd=cwd, env=env, stdout=lf, stderr=subprocess.STDOUT)
        set_child(lane, p.pid, Path(cmd[3] if cmd[0] == "nice" else cmd[0]).name)
        return p.wait()


# ---------------------------------------------------------------- data snapshot
def snapshot(run, sources, smoke, exclude_th, threads):
    """Finished v5d games now (deduped, no bench seeds, not in the frozen loop reshard), as group shards read in place."""
    t0 = time.time(); done_loop = set(json.load(open(f"{D}/data/v5dall-done.json")))
    by_id, dups, errors, lines = {}, [], 0, 0
    with open(f"{V}/results.jsonl") as f:
        for l in f:
            if not l.endswith("\n"): break                      # a line being written right now: not part of the snapshot
            lines += 1
            try: r = json.loads(l)
            except Exception: continue
            if r.get("error"): errors += 1; continue
            i = r["id"]
            if i in by_id: dups.append(i); continue           # duplicate result id: the first line counts
            by_id[i] = int(r["seed"])
    shard_dirs = {}
    for x in sorted(os.listdir(f"{V}/shards")):
        if not x.startswith("s") or not os.path.exists(f"{V}/shards/{x}/schema.json"): continue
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
    if smoke: train = train[:200]
    data = run / "data" / "v5dsnap-train"; data.mkdir(parents=True, exist_ok=True)
    for lo in range(0, len(train), 20):
        c = train[lo:lo + 20]; g = data / f"g{c[0][0]:08d}"; g.mkdir(exist_ok=True)
        json.dump({"sources": [x[2] for x in c]}, open(g / "group.json", "w"))
    json.dump({"results_lines": lines, "train": train, "held": held}, open(run / "games.json", "w"))
    import seatmap
    seatmap.build(str(run / "seatmap.npz"))
    th = {"exclude": exclude_th}
    out = subprocess.run([sys.executable, f"{T}/diversity/th_exclude.py", f"{V}/results.jsonl", "--out", str(run / "th_recorded_games.txt")],
                         capture_output=True, text=True)
    th.update(json.loads(out.stdout.strip().splitlines()[-1]) if out.returncode == 0 else {"error": out.stderr[-500:]})
    dirs = {"v5dsnap": str(data)}
    if sources == "v5family" and not smoke: dirs = {"v5all": STATIC["v5all"], "v5call": STATIC["v5call"], "v5dall": STATIC["v5dall"], "v5dsnap": str(data), "U": STATIC["U"]}
    elif sources == "v5d-only" and not smoke: dirs = {"v5dall": STATIC["v5dall"], "v5dsnap": str(data)}
    snap = {"taken": now_berlin().isoformat(), "results_lines": lines, "result_ids": len(by_id), "duplicate_ids": sorted(set(dups)),
            "errors_skipped": errors, "train_games": len(train), "held_games_left_out": len(held), **stats,
            "seed_range": [train[0][0], train[-1][0]] if train else None, "sources": sources, "dirs": dirs, "th": th,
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
        sch = json.load(open(os.path.join(p, "schema.json"))); mi = {k: i for i, k in enumerate(sch["meta"])}
        rd = lambda n: read_array(Path(p) / n)
        meta = rd("meta"); off = rd("opt_off").astype(np.int64); pi = rd("pi").astype(np.float64)
        cs = np.concatenate([[0.0], np.cumsum(pi)]); has = (cs[off[1:]] - cs[off[:-1]]) > 0.5
        tk = meta[:, mi["tree_kind"]]; ok = has & (tk >= 0) & (tk < 13)
        drop = np.zeros(len(meta), bool)
        if ex is not None: drop = thexclude.excluded_rows(meta[:, mi["seed"]], meta[:, mi["actor"]], ex)
        c = seatmap.classes(sm, meta[:, mi["seed"]], meta[:, mi["actor"]], tk, meta[:, mi["sims"]])
        return np.bincount(c[ok & ~drop], minlength=7), int((ok & drop).sum())

    g = json.load(open(run / "games.json"))["train"]
    tot = np.zeros(7, np.int64); dropped = 0
    with ThreadPoolExecutor(max(1, threads)) as tp:
        for c, k in tp.map(one, [x[2] for x in g], chunksize=16):
            tot += c; dropped += k
    snapc = {"games": len(g), **{seatmap.CLASS_NAMES[i]: int(tot[i]) for i in range(7)}, "all": int(tot.sum()), "th_excluded": dropped}
    st = json.load(open(STATIC_COUNTS))
    counts = {}
    for k, d in snap["dirs"].items():
        counts[k] = snapc if k == "v5dsnap" else {kk: v for kk, v in st[d].items()}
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
        init = W5F; samples = opts["samples"] or L["samples"]
        share = counts["total"]["strong"] * (1 + L["strong_extra"]) / max(1, counts["total"]["all"] + counts["total"]["strong"] * L["strong_extra"])
    else:
        rules += [{"prefix": d + "/", "keep": ["strong"], "policy": "all"} for d in v5]
        init = opts["scratch_init"]; samples = opts["samples"]; share = 1.0
    spec = run / "select.spec.json"
    json.dump({"seatmap": str(run / "seatmap.npz"), "kinds": 13, "rules": rules}, open(spec, "w"), indent=1)
    th = str(L["threads"]); env = dict(os.environ, PYTHONUNBUFFERED="1", OMP_NUM_THREADS=th, MKL_NUM_THREADS=th, TI4_FEATURE_VERSION="5", TI4_SD_SELECT=str(spec))
    for k in ("TI4_TARGET_KINDS", "TI4_ADAPT_SEEDS", "TI4_KEEP_SEEDS", "TI4_SD_EXCLUDE"): env.pop(k, None)
    if snap["th"]["exclude"]: env["TI4_SD_EXCLUDE"] = str(run / "th_recorded_games.txt")
    out = run / "net"
    cmd = ["nice", "-n", "10", PY, "-m", "ti4mcts.selfplay_train", "--init", init, "--selfplay", *sp, "--held-selfplay", f"{R}/data/v5-held",
           "--imitation", f"{F}/data/v7-train", "--held-imitation", f"{F}/data/v7-held", "--out", str(out), "--samples", str(samples),
           "--ratio", "1000000000", "--new-repeat", "1", "--lr", "3e-4", "--threads", th, "--imit-search-frac", str(L["imit"][0]),
           "--imit-keep-frac", str(L["imit"][1]), "--im-held-records", "0", "--im-held-shards", "2", "--seed", "0", "--ckpt-minutes", "0",
           "--max-minutes", str(opts["max_minutes"])]
    open(run / "train.cmd", "w").write(f"TI4_SD_SELECT={spec} TI4_SD_EXCLUDE={env.get('TI4_SD_EXCLUDE', '')} " + " ".join(cmd) + "\n")
    rc = run_child(lane, cmd, run / "train.log", env=env, cwd=T)
    if rc != 0 or not (out / "weights.t4w").exists(): raise RuntimeError(f"trainer rc={rc}")
    return {"init": init, "samples_budget": samples, "strong_share_per_pass": round(share, 4), "dirs": len(sp), **{k: v for k, v in json.load(open(out / "train.json")).items()
            if k in ("steps", "selfplay_samples", "imitation_samples", "seconds", "train_loss", "train_policy", "train_value")}}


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


def bench(lane, bdir, name, net, kind, n, workers, log):
    tag = f"{kind}-1m-{name}"; tb = bdir / f"{tag}.tables.jsonl"; res = bdir / f"{tag}.jsonl"
    sims = "64/16" if kind == "s2" else "1/1"; rows = []
    for i in range(n):
        p = (i // 24) % 4; seats = ["rule"] * 4
        seats[p] = f"mcts:net={net},sims={sims},m=8,gumbel=0,lead=product,hgate=1,reach=1"
        rows.append({"id": f"{tag}-{i}", "seed": 1_000_000 + i, "place": p, "seats": seats, "players": ["x"] * 4, "group": "a", "mine": [p]})
    open(tb, "w").writelines(json.dumps(r) + "\n" for r in rows)
    env = dict(os.environ, TI4_MCTS_CARD_SET="te", TI4_REACH_CACHE="1", TI4_MCTS_SPEED="1")
    rc = run_child(lane, ["nice", "-n", "10", BIN, "--tables", str(tb), "--out", str(res), "--workers", str(workers), "--bot-version", "10", "--no-support-trade",
                          "--rule-leadership-multi", "--game-timeout", "7200", "--max-decisions", "15000"], log, env=env)
    tb.unlink(missing_ok=True)
    return rc


def paired(bdir, kind, n, name):
    os.environ["BENCH_DIR"] = str(bdir)
    import importlib.util
    spec = importlib.util.spec_from_file_location("nextcp_summarize", f"{T}/nextcp/summarize.py"); m = importlib.util.module_from_spec(spec); spec.loader.exec_module(m)
    a, r = m.load(kind, "1m", n, name), m.load(kind, "1m", n, "W5f"); common = sorted(set(a) & set(r))
    if not common: return None
    out = {"seeds": len(common), "win": round(100 * sum(a[s]["win"] for s in common) / len(common), 2), "W5f_win": round(100 * sum(r[s]["win"] for s in common) / len(common), 2)}
    for k in ("win", "vp", "margin", "round"):
        f = 100 if k == "win" else 1; mm, se = m.ms([(a[s][k] - r[s][k]) * f for s in common]); out[f"d_{k}"] = round(mm, 3); out[f"d_{k}_se"] = round(se, 3)
    return out


def evaluate(lane, run, smoke):
    L = LANES[lane]; ev = {"held": held(lane, run, smoke)}
    bdir = (run / "bench") if smoke else (ROOT / "bench"); bdir.mkdir(parents=True, exist_ok=True)
    n_prior, n_s2 = (8, 8) if smoke else (480, 960)
    net = str(run / "net/weights.t4w")
    ref_lock = open(ROOT / "bench" / ".w5f.lock" if not smoke else bdir / ".lock", "a+")
    with_ref = lambda kind, n: (fcntl.flock(ref_lock, fcntl.LOCK_EX), bench(lane, bdir, "W5f", W5F, kind, n, L["eval_threads"], run / "eval.log"), fcntl.flock(ref_lock, fcntl.LOCK_UN))
    with_ref("prior", n_prior)      # stored reference on this binary: finished ids are skipped, so this only fills gaps
    bench(lane, bdir, run.name, net, "prior", n_prior, L["eval_threads"], run / "eval.log")
    ev["prior_only"] = paired(bdir, "prior", n_prior, run.name)
    h = ev["held"]; clear = h["ref4"]["d_policy_ce_vs_W5f"] <= -CLEAR_MARGIN and h["strong"]["d_policy_ce_vs_W5f"] <= -CLEAR_MARGIN
    ev["s2_screen_triggered"] = bool(clear or (smoke and os.environ.get("SCHED_SMOKE_S2")))
    if ev["s2_screen_triggered"]:
        with_ref("s2", n_s2)
        bench(lane, bdir, run.name, net, "s2", n_s2, L["eval_threads"], run / "eval.log")
        ev["s2_screen_64_16"] = paired(bdir, "s2", n_s2, run.name); ev["s2_label"] = "SCREEN ONLY (held error has not predicted play before); nothing adopted"
    return ev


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


def scratch_samples():
    rs = [r for r in runs_of("scratch") if r.get("train", {}).get("seconds")]
    rate = (rs[-1]["train"]["steps"] * 256 / rs[-1]["train"]["seconds"] * 3600) if rs else SCRATCH_DEFAULT_RATE
    return int(min(100e6, rate * SCRATCH_TRAIN_HOURS) // 1e6 * 1e6), rate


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
    if po: L += ["", f"Prior-only (sims 1/1, {po['seeds']} seeds, 3 rule bots v10, paired vs W5f {po['W5f_win']} %): win {po['win']} %, "
                 f"d win {po['d_win']:+.2f} +- {po['d_win_se']:.2f} pp, d VP {po['d_vp']:+.3f}, d margin {po['d_margin']:+.3f}"]
    if s2: L += ["", f"64/16 SCREEN ({s2['seeds']} seeds, paired vs W5f {s2['W5f_win']} %): d win {s2['d_win']:+.2f} +- {s2['d_win_se']:.2f} pp, d VP {s2['d_vp']:+.3f}. "
                 "Screen only, nothing adopted."]
    elif rec.get("eval"): L += ["", "64/16 screen not run (held CE does not beat W5f by >= 0.010 on both ref4 and strong)."]
    if rec.get("error"): L += ["", f"ERROR: {rec['error']}"]
    open(run / "report.md", "w").write("\n".join(L) + "\n")


class Stopped(Exception): pass


def _on_term(sig, frame): raise Stopped("SIGTERM (sched.py stop)")


def do_run(lane, name, a):
    signal.signal(signal.SIGTERM, _on_term)
    run = ROOT / name; run.mkdir(parents=True, exist_ok=True)
    t0 = time.time()
    rec = {"name": name, "lane": lane, "out": str(run), "smoke": a.smoke, "started": now_berlin().isoformat(timespec="seconds"), "load_start": load1(), "free_gb_start": round(free_gb(), 1)}
    try:
        L = LANES[lane]
        opts = {"samples": 0, "max_minutes": 300}
        if lane == "scratch":
            init, why = scratch_parent(); s, rate = scratch_samples()
            opts.update(scratch_init=init, samples=s, max_minutes=int(SCRATCH_TRAIN_HOURS * 60 + 90))
            rec.update(init=init, init_reason=why, parent=Path(init).parent.parent.name if not init.startswith("scratch:") else None,
                       budget_estimate=f"{s / 1e6:.0f}M samples at {rate / 1e6:.2f}M samples/h -> {s / rate:.1f} h training on 1 thread")
        if a.smoke: opts.update(samples=40_000 if lane == "warm-start" else 20_000, max_minutes=20)
        if a.samples: opts["samples"] = a.samples
        slog(f"{name}: start {lane} smoke={a.smoke} th_exclude={not a.no_th_exclude} sources={a.sources} {rec.get('budget_estimate', '')} {rec.get('init_reason', '')}")
        rec["snapshot"] = snapshot(run, a.sources, a.smoke, not a.no_th_exclude, L["threads"])
        slog(f"{name}: snapshot {rec['snapshot']['train_games']} train games, {len(rec['snapshot']['duplicate_ids'])} dup ids, th listed {rec['snapshot']['th'].get('listed')}")
        rec["counts"] = count_snapshot(run, rec["snapshot"], L["threads"])
        slog(f"{name}: counts all {rec['counts']['total']['all']} strong {rec['counts']['total']['strong']}")
        rec["train"] = train(lane, run, rec["snapshot"], rec["counts"], opts)
        slog(f"{name}: trained {rec['train']['steps']} steps in {rec['train']['seconds']} s")
        rec["eval"] = evaluate(lane, run, a.smoke)
        rec["status"] = "ok"
    except Exception as e:
        import traceback
        rec["status"] = "failed"; rec["error"] = f"{type(e).__name__}: {e}"; open(run / "error.txt", "w").write(traceback.format_exc())
    rec.update(ended=now_berlin().isoformat(timespec="seconds"), wall_minutes=round((time.time() - t0) / 60, 1), load_end=load1(), free_gb_end=round(free_gb(), 1))
    report(run, rec)
    append_runs({k: v for k, v in rec.items() if k != "counts"} | {"counts_total": rec.get("counts", {}).get("total")})
    slog(f"{name}: {rec['status']} in {rec['wall_minutes']} min {rec.get('error', '')}")
    if not a.smoke: prune(lane)


# ---------------------------------------------------------------- launch / tick / stop
def launch(lane, a, reason="manual"):
    r = lane_running(lane)
    if r:
        slog(f"SKIP {lane} ({reason}): {r['name']} still running (pid {r['runner']})")
        append_runs({"lane": lane, "status": "skipped", "reason": f"{r['name']} still running", "at": now_berlin().isoformat(timespec="seconds")}); return
    if free_gb() < DISK_MIN_GB + 2:
        slog(f"SKIP {lane}: disk {free_gb():.1f} GB free"); append_runs({"lane": lane, "status": "skipped", "reason": "disk", "at": now_berlin().isoformat(timespec="seconds")}); return
    t = now_berlin()
    name = a.name or ("smoke-" if a.smoke else "") + (f"warm-start-{t:%Y%m%d-%H%M}" if lane == "warm-start" else f"scratch-{t:%Y%m%d}")
    while (ROOT / name).exists(): name += "-b"
    (ROOT / name).mkdir(parents=True); (ROOT / "pids").mkdir(exist_ok=True)
    args = [sys.executable, str(HERE / "sched.py"), "run", lane, name, "--sources", a.sources] + (["--smoke"] if a.smoke else []) + \
           (["--no-th-exclude"] if a.no_th_exclude else []) + (["--samples", str(a.samples)] if a.samples else [])
    p = subprocess.Popen(args, cwd=T, stdin=subprocess.DEVNULL, stdout=open(ROOT / name / "run.out", "a"), stderr=subprocess.STDOUT, start_new_session=True)
    json.dump({"runner": p.pid, "name": name, "lane": lane}, open(pidfile(lane), "w"))
    slog(f"LAUNCH {lane} {name} pid {p.pid} ({reason})")


def tick(a):
    if (ROOT / "DISABLED").exists(): return
    t = now_berlin()
    for lane, L in LANES.items():
        if t.hour in L["hours"] and t.minute < 30: launch(lane, a, reason=f"timer {t:%H:%M}")


def stop():
    cur = subprocess.run(["crontab", "-l"], capture_output=True, text=True).stdout
    new = "".join(l + "\n" for l in cur.splitlines() if CRON_TAG not in l)
    subprocess.run(["crontab", "-"], input=new, text=True, check=True)
    (ROOT / "DISABLED").write_text(now_berlin().isoformat() + "\n")
    slog("STOP: cron line removed, DISABLED written")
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
    slog("ENABLE: cron line installed (hourly tick; warm-start at 00/06/12/18 Berlin, scratch at 12 Berlin)")


def status():
    print("cron:", [l for l in subprocess.run(["crontab", "-l"], capture_output=True, text=True).stdout.splitlines() if CRON_TAG in l])
    print("disabled:", (ROOT / "DISABLED").exists())
    for lane in LANES:
        r = lane_running(lane); print(lane, "running" if r else "idle", r or "")
    if (ROOT / "runs.jsonl").exists():
        for l in open(ROOT / "runs.jsonl").readlines()[-8:]:
            r = json.loads(l); print(r.get("name"), r.get("status"), r.get("wall_minutes"), (r.get("eval") or {}).get("prior_only"))


if __name__ == "__main__":
    ap = argparse.ArgumentParser(); ap.add_argument("cmd", choices=["tick", "launch", "run", "stop", "enable", "status"])
    ap.add_argument("lane", nargs="?", choices=list(LANES)); ap.add_argument("name", nargs="?")
    ap.add_argument("--smoke", action="store_true"); ap.add_argument("--no-th-exclude", action="store_true")
    ap.add_argument("--sources", choices=["v5family", "v5d-only"], default="v5family"); ap.add_argument("--samples", type=int, default=0)
    a = ap.parse_args()
    if a.cmd == "tick": tick(a)
    elif a.cmd == "launch": launch(a.lane, a)
    elif a.cmd == "run": do_run(a.lane, a.name, a)
    elif a.cmd == "stop": stop()
    elif a.cmd == "enable": enable()
    else: status()
