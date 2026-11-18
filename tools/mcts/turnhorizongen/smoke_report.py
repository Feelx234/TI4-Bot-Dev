#!/usr/bin/env python3
"""Smoke report of docs/MCTS_TURNHORIZON_GENERATION.md.
usage: smoke_report.py TH_DIR CTL_DIR ALT_DIR   (run_like_generator.sh output dirs of th.jsonl, ctl.jsonl, alt.jsonl)
Per run: games, errors, unfinished, mean cpu_s / wall s / end round; the turn-horizon seat's type and recorded flag; the binary's
recorded_seats vs the table's predicted 'recorded'; the actors found in the shards (the turn-horizon seat must never be one);
paired turn-horizon minus control (same seeds) on cpu_s, end round, win of the replaced seat."""
import glob, json, os, statistics as stt, sys

sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), ".."))
from ti4mcts.data import Shard  # noqa: E402

def load(d):
    return {r["seed"]: r for r in map(json.loads, open(f"{d}/res.jsonl"))}

def actors(d, seed):
    s = set()
    for p in glob.glob(f"{d}/shards/s{seed:08d}-w*"):
        try:
            s |= {int(x) for x in Shard(p).meta("actor")}
        except Exception as e:  # an empty game writes no shard arrays
            s.add(f"unreadable:{e}")
    return s

def mean(xs):
    xs = [x for x in xs if x is not None]
    return (stt.mean(xs), stt.stdev(xs) / len(xs) ** 0.5 if len(xs) > 1 else 0.0) if xs else (float("nan"), 0.0)

th_d, ctl_d, alt_d = sys.argv[1:4]
runs = {"turn-horizon": load(th_d), "paired control": load(ctl_d), "alt net": load(alt_d)}
for name, rs in runs.items():
    errs = [r["id"] for r in rs.values() if r.get("error")]
    m_cpu, m_wall, m_rd = mean([r.get("cpu_s") for r in rs.values()]), mean([r["seconds"] for r in rs.values()]), mean([r.get("round") for r in rs.values()])
    print(f"{name}: {len(rs)} games, errors {len(errs)} {errs[:3]}, unfinished {sum(1 for r in rs.values() if not r.get('finished'))}, "
          f"cpu_s {m_cpu[0]:.1f} +- {m_cpu[1]:.1f}, wall {m_wall[0]:.1f}, end round {m_rd[0]:.2f} +- {m_rd[1]:.2f}, records/game {stt.mean([r.get('records', 0) for r in rs.values()]):.0f}")
# turn-horizon seats: never recorded
bad = 0
for seed, r in runs["turn-horizon"].items():
    p = r["th_seat"]
    act = actors(th_d, seed)
    pred = {i for i, x in enumerate(r["recorded"]) if x}
    ok = (p not in act) and (r.get("recorded_seats") is not None) and set(r["recorded_seats"]) == pred and act <= pred and not r["recorded"][p]
    bad += not ok
    if not ok:
        print("  MISMATCH", r["id"], "th seat", p, "binary recorded_seats", r.get("recorded_seats"), "predicted", sorted(pred), "shard actors", sorted(act, key=str))
print(f"turn-horizon seat checks: {len(runs['turn-horizon']) - bad} / {len(runs['turn-horizon'])} ok (seat not recorded, binary == predicted, shard actors within predicted)")
print("turn-horizon seat specs:", sorted({r["seats"][r["th_seat"]] for r in runs["turn-horizon"].values()}))
print("replaced:", sorted(r["th_replaced"] for r in runs["turn-horizon"].values()))
fk = [f for r in runs["turn-horizon"].values() for f in (r.get("fakeopp") or []) if f]
print(f"fakeopp counters on {len(fk)} seats, searches/game {stt.mean([f['searches'] for f in fk]):.0f}" if fk else "no fakeopp counters")
# paired
d_cpu, d_rd, d_win, d_vp = [], [], [], []
for seed, r in runs["turn-horizon"].items():
    c = runs["paired control"].get(seed)
    if not c or r.get("error") or c.get("error"):
        continue
    p = r["th_seat"]
    d_cpu.append(r["cpu_s"] - c["cpu_s"]); d_rd.append(r["round"] - c["round"]); d_win.append(r["z"][p] - c["z"][p]); d_vp.append(r["vp"][p] - c["vp"][p])
for k, v in (("cpu_s", d_cpu), ("end round", d_rd), ("win of the replaced seat", d_win), ("VP of the replaced seat", d_vp)):
    m = mean(v)
    print(f"paired turn-horizon minus control ({len(v)} seeds) {k}: {m[0]:+.2f} +- {m[1]:.2f}")
th_s = [r["cpu_s"] / max(1, r["round"]) for r in runs["turn-horizon"].values()]
c_s = [r["cpu_s"] / max(1, r["round"]) for r in runs["paired control"].values()]
print(f"cpu_s per round: turn-horizon {stt.mean(th_s):.1f}, control {stt.mean(c_s):.1f}")
# alt net
alt = runs["alt net"]
print("alt net tags:", sorted({r.get("net_tag") for r in alt.values()}), "alt seats/table", stt.mean([r["alt_seats"] for r in alt.values()]),
      "alt net in seats:", all(any("strong-weighted-v5-only" in s for s in r["seats"]) for r in alt.values()))
