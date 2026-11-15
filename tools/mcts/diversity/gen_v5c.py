#!/usr/bin/env python3
"""v5b generation stream (user 2026-11-15; workers policy changed later: 6 while the reach agent runs train_reach.py or bench_net.sh, else 14): teacher = the reach net W4b (seat spec with hgate=1,reach=1 as tools/mcts/reach/bench_net.sh), the usual table mix
(goal/greedy/rule seats, waste/wmove, exploration), fresh seeds 4,200,000+, records v5 + the answer log into /root/deploytmp/diversity/v5b/ (shards/, results.jsonl,
answers.jsonl, MANIFEST.json). Workers: 5 baseline; 9-10 while the 1-minute load is < 12 at two checks (and no train_reach.py runs); back to 5 when the reach agent
trains. A change of workers restarts the generator (resume by table id) at most every 20 minutes."""
import json, os, subprocess, sys, time
D = "/root/deploytmp/diversity"; V = f"{D}/v5c"; BIN = f"{D}/bin/mcts_tables"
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
    return subprocess.Popen(["nice", "-n", "3", BIN, "--tables", f"{V}/tables.jsonl", "--out", f"{V}/results.jsonl", "--workers", str(w), "--bot-version", "9", "--no-support-trade",
                             "--record", f"{V}/shards", "--answer-log", f"{V}/answers.jsonl"], env=dict(os.environ, TI4_MCTS_CARD_SET="te", MCTS_RECORD_FEATURES="5", MCTS_RECORD_KINDS="21", TI4_REACH_CACHE="1"), stderr=open(f"{V}/gen.log", "a"))
TMT = [os.path.getmtime(f"{V}/tables.jsonl")]
p = start(cur); last = time.time(); print(time.strftime("%H:%M"), "start", cur, flush=True)
while p.poll() is None:
    time.sleep(60)
    if free_gb() < 45:
        p.terminate(); p.wait(60); open(f"{V}/DISK_LOW", "w").write(str(free_gb())); print(time.strftime("%H:%M"), "DISK LOW, stopped", flush=True); break
    CAP = int(open(f"{V}/WORKERS_CAP").read()) if os.path.exists(f"{V}/WORKERS_CAP") else 0
    w = CAP or (6 if busy() else 14)
    try: mt = os.path.getmtime(f"{V}/tables.jsonl")
    except Exception: mt = TMT[0]
    if mt != TMT[0] and time.time() - last > 300:  # the v5 loop appended tables: restart to read them (resume by table id)
        TMT[0] = mt; p.terminate(); p.wait(60); p = start(cur); last = time.time(); print(time.strftime("%H:%M"), "tables changed, restart", cur, flush=True); continue
    if w != cur and time.time() - last > 1200:
        p.terminate(); p.wait(60); cur = w; p = start(cur); last = time.time(); print(time.strftime("%H:%M"), "workers", cur, flush=True)
print("done")
