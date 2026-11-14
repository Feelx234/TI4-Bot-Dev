#!/usr/bin/env python3
"""(copy of diversity/reshard_div.py that imports this worktree's reshard.py, which skips empty games) Incremental reshard of the diversity games: held-out = seed % 20 == 19 (whole games, fixed across checkpoints), the rest grouped 20 games per
training shard. usage: reshard_div.py --src DIR... --train OUT_TRAIN --held OUT_HELD --done STATE.json [--workers N]
Only seeds not in the STATE are processed; the state is updated. Seeds in --exclude-range LO HI (the fixed evaluation set) are skipped."""
import argparse, json, sys
from concurrent.futures import ThreadPoolExecutor  # threads: the forkserver of Python 3.14 reset connections (ck1 reshard failure)
from pathlib import Path
_T = str(Path(__file__).resolve().parents[1])
sys.path.insert(0, _T + "/features_v3")
sys.path.insert(0, _T)
import reshard as R
from ti4mcts.stream import find_shards

ap = argparse.ArgumentParser()
ap.add_argument("--src", nargs="+", required=True); ap.add_argument("--train", required=True); ap.add_argument("--held", required=True)
ap.add_argument("--done", required=True); ap.add_argument("--workers", type=int, default=2)
ap.add_argument("--exclude-range", nargs=2, type=int, default=[6000000, 6999999])
a = ap.parse_args()
done = set(json.load(open(a.done))) if Path(a.done).exists() else set()
by = {}
for p in find_shards(a.src):
    for s in R.seeds_of(p):
        if s not in done and not (a.exclude_range[0] <= s <= a.exclude_range[1]):
            by.setdefault(s, [p])  # one shard per game; a table generated twice (parallel generation) keeps its first copy
tr = [s for s in sorted(by) if s % 20 != 19]; he = [s for s in sorted(by) if s % 20 == 19]
jobs = []
for lo in range(0, len(tr), 20):
    c = tr[lo:lo + 20]; jobs.append((str(Path(a.train) / f"t{c[0]:08d}"), [str(p) for s in c for p in by[s]]))
for lo in range(0, len(he), 20):
    c = he[lo:lo + 20]; jobs.append((str(Path(a.held) / f"e{c[0]:08d}"), [str(p) for s in c for p in by[s]]))
Path(a.train).mkdir(parents=True, exist_ok=True); Path(a.held).mkdir(parents=True, exist_ok=True)
with ThreadPoolExecutor(a.workers) as ex:
    n = sum(1 for _ in ex.map(R.job, jobs))
json.dump(sorted(done | set(by)), open(a.done, "w"))
print(json.dumps({"new_games": len(by), "train": len(tr), "held": len(he), "shards": n}))
