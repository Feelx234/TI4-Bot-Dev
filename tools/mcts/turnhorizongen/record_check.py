#!/usr/bin/env python3
"""Check of a recorded turn-horizon run (docs/MCTS_TURNHORIZON_RECORD.md): per game, the result line's recorded seats against the table's
`recorded`, and in the game's shard the turn-horizon seat's records (count, policy target present, tree kinds, sims) next to the other seats'.
usage: /root/mcts-venv/bin/python record_check.py RES.jsonl SHARDS_DIR"""
import collections, json, sys
from pathlib import Path

import numpy as np

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from ti4mcts.data import Shard  # noqa: E402

res, shards = sys.argv[1], Path(sys.argv[2])
by_seed = {}
for d in shards.iterdir():
    by_seed.setdefault(int(d.name[1:9]), d)
tot = collections.Counter(); bad = []
th_recs, other_recs, cpu, games = [], [], [], 0
for l in open(res):
    r = json.loads(l); games += 1
    ts = r.get("th_seat")
    pred = [i for i, x in enumerate(r["recorded"]) if x]
    ok = sorted(r.get("recorded_seats") or []) == pred and (ts is None or (ts in pred) == bool(r.get("th_recorded")))
    if r.get("error"):
        bad.append((r["id"], "error", r["error"])); continue
    s = Shard(by_seed[r["seed"]])
    actor = s.meta("actor"); off = np.asarray(s.a["opt_off"], dtype=np.int64); pi = np.asarray(s.a["pi"], dtype=np.float32)
    has_pi = np.array([pi[off[i]:off[i + 1]].sum() > 0.5 for i in range(len(s))], bool)
    acts = sorted(set(actor.tolist()))
    if acts != sorted(set(pred) & set(acts)) or (ts is not None and r.get("th_recorded") and ts not in acts):
        ok = False
    if not ok:
        bad.append((r["id"], pred, r.get("recorded_seats"), acts))
    if ts is not None:
        m = actor == ts
        th_recs.append(int(m.sum()))
        tot["th_records"] += int(m.sum()); tot["th_with_pi"] += int((has_pi & m).sum())
        for k, v in collections.Counter(s.meta("tree_kind")[m].tolist()).items():
            tot[f"th_kind_{k}"] += v
        for k, v in collections.Counter(s.meta("sims")[m].tolist()).items():
            tot[f"th_sims_{k}"] += v
        o = ~m
        other_recs.append(int(o.sum()) / max(1, len(set(actor[o].tolist()))))
        tot["other_records"] += int(o.sum()); tot["other_with_pi"] += int((has_pi & o).sum())
        zo = s.a.get("zo")
    cpu.append(r.get("cpu_s") or 0)
print(json.dumps({"games": games, "checks_failed": bad, "th_records_per_game": round(float(np.mean(th_recs)), 1) if th_recs else None,
                  "th_records_min_max": [min(th_recs), max(th_recs)] if th_recs else None,
                  "other_records_per_seat_game": round(float(np.mean(other_recs)), 1) if other_recs else None,
                  "cpu_s_mean": round(float(np.mean(cpu)), 1), "cpu_s_se": round(float(np.std(cpu) / max(1, len(cpu)) ** 0.5), 1), **tot}, indent=None))
