#!/usr/bin/env python3
"""docs/MCTS_U256GEN.md, stage G: plays /root/deploytmp/u256gen/tables.jsonl (make_u256.py) with the fixed generator binary
(/root/deploytmp/diversity/bin/mcts_tables: own-seat split OFF, taken-fix build) under the v5b recipe of the control games
(--bot-version 8, te card set, MCTS_RECORD_FEATURES=5, default 13-kind layout, reach cache, Support trades off) plus the v5d watchdog
(--game-timeout 1200 --max-decisions 15000 --starts-log; a 15-minute stall drops the in-flight tables into hung.txt and restarts).
Records shards + the answer log under /root/deploytmp/u256gen/. Fixed worker count (default 6), nice 10. Resumable by table id.
Hourly line in progress.txt (games, mean s/game, core-h, free GB); stops below 45 GB free (DISK_LOW).
usage: gen_u256.py [WORKERS=6]"""
import json, os, subprocess, sys, time
U = "/root/deploytmp/u256gen"; BIN = "/root/deploytmp/diversity/bin/mcts_tables"
W = int(sys.argv[1]) if len(sys.argv) > 1 else 6
def nlines(p):
    try: return sum(1 for _ in open(p))
    except Exception: return 0
def free_gb():
    st = os.statvfs("/root"); return st.f_bavail * st.f_frsize / 1e9
def start():
    return subprocess.Popen(["nice", "-n", "10", BIN, "--tables", f"{U}/tables.jsonl", "--out", f"{U}/results.jsonl", "--workers", str(W), "--bot-version", "8",
                             "--no-support-trade", "--game-timeout", "1200", "--max-decisions", "15000", "--starts-log", f"{U}/starts.log",
                             "--record", f"{U}/shards", "--answer-log", f"{U}/answers.jsonl"],
                            env=dict(os.environ, TI4_MCTS_CARD_SET="te", MCTS_RECORD_FEATURES="5", TI4_REACH_CACHE="1"), stderr=open(f"{U}/gen.log", "a"))
def inflight():
    done = set()
    for l in open(f"{U}/results.jsonl"):
        try: done.add(json.loads(l)["id"])
        except Exception: pass
    starts = [x.strip() for x in open(f"{U}/starts.log")] if os.path.exists(f"{U}/starts.log") else []
    return [i for i in dict.fromkeys(starts) if i not in done]
def drop_hung(ids):
    open(f"{U}/hung.txt", "a").write("".join(f"{i} {time.strftime('%H:%M')}\n" for i in ids))
    keep = [l for l in open(f"{U}/tables.jsonl") if json.loads(l)["id"] not in set(ids)]
    open(f"{U}/tables.jsonl", "w").writelines(keep)
def progress(note=""):
    secs = []
    for l in open(f"{U}/results.jsonl") if os.path.exists(f"{U}/results.jsonl") else []:
        try: secs.append(json.loads(l).get("seconds") or 0)
        except Exception: pass
    n = len(secs); m = sum(secs) / n if n else 0
    line = (f"{time.strftime('%Y-%m-%d %H:%M %Z')} stage G: games {n}/{nlines(f'{U}/tables.jsonl')}, mean {m:.1f} s/game (worker), "
            f"core-h {sum(secs) / 3600:.1f}, workers {W}, free {free_gb():.0f} GB, du {subprocess.run(['du', '-sh', U], capture_output=True, text=True).stdout.split()[0]} {note}\n")
    open(f"{U}/progress.txt", "a").write(line); print(line, end="", flush=True)
p = start(); progress("start")
last_n, last_t, last_p = nlines(f"{U}/results.jsonl"), time.time(), time.time()
while p.poll() is None:
    time.sleep(60)
    n = nlines(f"{U}/results.jsonl")
    if n != last_n: last_n, last_t = n, time.time()
    elif time.time() - last_t > 900:
        hung = inflight(); p.terminate(); p.wait(60); drop_hung(hung); progress(f"STALL: dropped {hung}")
        p = start(); last_n, last_t = nlines(f"{U}/results.jsonl"), time.time(); continue
    if time.time() - last_p > 3600:
        progress(); last_p = time.time()
    if free_gb() < 45:
        p.terminate(); p.wait(60); open(f"{U}/DISK_LOW", "w").write(str(free_gb())); progress("DISK LOW, stopped"); sys.exit(2)
progress("generator exited rc=%s" % p.returncode)
open(f"{U}/GEN_DONE", "w").write(str(p.returncode))
