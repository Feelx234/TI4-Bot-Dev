#!/usr/bin/env python3
"""v5b generation stream (user 2026-11-15; workers policy changed later: 6 while the reach agent runs train_reach.py or bench_net.sh, else 14): teacher = the reach net W4b (seat spec with hgate=1,reach=1 as tools/mcts/reach/bench_net.sh), the usual table mix
(goal/greedy/rule seats, waste/wmove, exploration), fresh seeds 4,200,000+, records v5 + the answer log into /root/deploytmp/diversity/v5b/ (shards/, results.jsonl,
answers.jsonl, MANIFEST.json). Workers: 5 baseline; 9-10 while the 1-minute load is < 12 at two checks (and no train_reach.py runs); back to 5 when the reach agent
trains. A change of workers restarts the generator (resume by table id) at most every 20 minutes."""
import json, os, re, subprocess, sys, time
D = "/root/deploytmp/diversity"; V = f"{D}/v5d"; BIN = os.environ.get("GEN_BIN", f"{D}/bin-int2/mcts_tables")  # int-31 build (speed-int + rule bot v10, PGO x86-64-v3; docs/MCTS_INT_V10.md); was bin-int (speed-int, v9 only)
RB = os.environ.get("GEN_BOT_VERSION", "10")  # rule bot v10 = the harness default since 2026-11-17 (user); GEN_BOT_VERSION=9 + GEN_BIN=.../bin-int/mcts_tables = the old stream
assert os.path.exists(BIN), BIN
def nlines(p):
    try: return sum(1 for _ in open(p))
    except Exception: return 0
load = lambda: float(open("/proc/loadavg").read().split()[0])
def busy():
    """The reach agent's big jobs: a train_reach.py python process or a bench_net.sh shell."""
    out = subprocess.run(["ps", "-eo", "args"], capture_output=True, text=True).stdout
    return any(("train_reach.py" in l and "python" in l) or l.startswith("/bin/bash ./bench_net.sh") for l in out.splitlines())
def free_gb():
    st = os.statvfs("/root"); return st.f_bavail * st.f_frsize / 1e9
CAP = int(open(f"{V}/WORKERS_CAP").read()) if os.path.exists(f"{V}/WORKERS_CAP") else 0  # user cap (speed agents): a fixed worker count in all states while the file exists
cur, last = CAP or (6 if busy() else 14), 0
def start(w):
    mark_start()
    return subprocess.Popen(["nice", "-n", "3", BIN, "--tables", f"{V}/tables.jsonl", "--out", f"{V}/results.jsonl", "--workers", str(w), "--bot-version", RB, "--no-support-trade", "--game-timeout", "1200", "--max-decisions", "15000", "--starts-log", f"{V}/starts.log",
                             "--record", f"{V}/shards", "--answer-log", f"{V}/answers.jsonl"], env=dict(os.environ, TI4_MCTS_CARD_SET="te", MCTS_RECORD_FEATURES="5", MCTS_RECORD_KINDS="22", TI4_REACH_CACHE="1"), stderr=open(f"{V}/gen.log", "a"))
TMT = [os.path.getmtime(f"{V}/tables.jsonl")]
ID = re.compile(r"[a-z]+-\d+"); TS = re.compile(r"\b(\d{10})\b")
SEEN = {"off": 0, "first": {}}  # starts.log offset at the current generator's start; first time the watchdog saw an id without a unix time
def mark_start():
    SEEN["off"] = os.path.getsize(f"{V}/starts.log") if os.path.exists(f"{V}/starts.log") else 0; SEEN["first"] = {}
def inflight():
    """{id: start time} of the tables the current generator started (starts.log past its offset at start) and not finished (results.jsonl).
    Ids are regex-split (an old binary wrote lines two workers could interleave, "dve-1dvu-2"); a line's unix time is its start (an old
    binary's line without one: the time the watchdog first saw it)."""
    done = set()
    for l in open(f"{V}/results.jsonl"):
        try: done.add(json.loads(l)["id"])
        except Exception: pass
    start, now = {}, time.time()
    if os.path.exists(f"{V}/starts.log"):
        with open(f"{V}/starts.log") as f:
            f.seek(SEEN["off"])
            for l in f:
                ts = TS.findall(l)
                for i in ID.findall(TS.sub(" ", l)):
                    start[i] = float(ts[-1]) if ts else SEEN["first"].setdefault(i, now)
    return {i: t for i, t in start.items() if i not in done}
def drop_hung(ids):
    # tables in flight too long: removed from the list (they hang a worker inside a decision), logged
    open(f"{V}/hung.txt", "a").write("".join(f"{i} {time.strftime('%H:%M')}\n" for i in ids))
    keep = [l for l in open(f"{V}/tables.jsonl") if json.loads(l)["id"] not in set(ids)]
    open(f"{V}/tables.jsonl", "w").writelines(keep)
HUNG_S = 1500  # a table in flight longer than this is hung (the binary's --game-timeout is 1200 s): drop it, restart the generator
p = start(cur); last = time.time(); print(time.strftime("%H:%M"), "start", cur, flush=True)
while p.poll() is None:
    time.sleep(60)
    hung = sorted(i for i, t in inflight().items() if time.time() - t > HUNG_S)
    if hung:  # per-table watchdog (was: 15 minutes without any finished game): only the tables in flight > HUNG_S are dropped
        p.terminate(); p.wait(60); drop_hung(hung); print(time.strftime("%H:%M"), "HUNG: dropped", len(hung), "tables", hung, flush=True)
        p = start(cur); last = time.time(); continue
    if free_gb() < 30:
        p.terminate(); p.wait(60); open(f"{V}/DISK_LOW", "w").write(str(free_gb())); print(time.strftime("%H:%M"), "DISK LOW, stopped", flush=True); break
    CAP = int(open(f"{V}/WORKERS_CAP").read()) if os.path.exists(f"{V}/WORKERS_CAP") else 0
    w = CAP or (6 if busy() else 14)
    if w != cur and time.time() - last > 1200:
        p.terminate(); p.wait(60); cur = w; p = start(cur); last = time.time(); print(time.strftime("%H:%M"), "workers", cur, flush=True)
print("done")
