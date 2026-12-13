#!/usr/bin/env python3
"""docs/MCTS_STRONGDATA.md step 1: the teacher class of every recorded record (seat spec of the acting seat + the record's own sims).

  classify.py survey OUT.json [--sample N]   counts by source x class x kind, the meta `sims` per class (read-only, meta/pi/opt_off only)

Class of a record (acting seat = table seats[actor], the absolute seat; mcts_tables builds seat s from specs[s]):
  strong : search of a W5-class net (W5f, ck10-ck14, ck10-k21, ck10-k22) at 256/64 (uniform `sims=256/64`, or a `kb=...@256/64` kind of
           the adaptive schedule); goal-wrapped seats count by their inner search (a seat with a gw>0 goal bonus records nothing)
  w5mid  : W5-class net at 64/16 (plain seat, or a kind without a kb key of an adaptive seat)
  w5low  : W5-class net at 16/4 (plain 16/4 seats, and the cheap kinds of the adaptive schedule = the adapt_mask rows)
  old256 / old64 / old16 : an older net (W5e, W4b, ck1-ck9, te-s3, scratch-v3, net-gb, net-d1, loop3, RV*) at that budget
"""
import gzip, json, os, re, sys, collections
import numpy as np
from concurrent.futures import ProcessPoolExecutor
from pathlib import Path
sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from ti4mcts import shardpack  # noqa: E402  (shard directory or packed shard)

DT = "/root/deploytmp"; D = f"{DT}/diversity"
SOURCES = {  # source -> (shard dirs, table files)
    "v5": ([f"{D}/v5/shards"], [f"{D}/v5/tables.jsonl", f"{D}/v5/ext.tables.jsonl"]),
    "v5b": ([f"{D}/v5b/shards"], [f"{D}/v5b/tables.jsonl"]),
    "v5c": ([f"{D}/v5c/shards"], [f"{D}/v5c/tables.jsonl"]),
    "v5d": ([f"{D}/v5d/shards"], [f"{D}/v5d/tables.jsonl"]),
    "u256gen": ([f"{DT}/u256gen/shards"], [f"{DT}/u256gen/tables.jsonl"]),
}
STRONG_NETS = ("/reach/nets/reach-w5f/", "/reach/nets/ck1", "/tokensplit/ck10-k22", "/newkinds/ck10-k21", "/diversity/nets/warm-start-", "/diversity/nets/scratch-",
               "/scheduled-training/warm-start-", "/netbench-v5/nets/w5f", "/netbench-v5/nets/warm-start-")  # reach/nets/ck10..ck14
KINDS22 = ["draft", "menu", "closing", "activate", "move", "score", "imperial", "peace", "agent_planet", "agent_infantry", "secondary", "research", "construct",
           "diplomacy", "jolnar_hero", "target", "retreat", "jolnar_agent", "window", "legendary_use", "retreat_announce", "token_split"]


def net_class(spec):
    m = re.findall(r"net=([^,]+)", spec)
    if not m: return None
    return "w5" if any(s in m[-1] for s in STRONG_NETS) else "old"


def seat_budget(spec, kind):
    """The budget the acting seat searched `kind` at (from the spec string)."""
    inner = spec.split("mcts:")[-1]
    for kb in re.findall(r"kb=([^,]+)", inner):
        ks, b = kb.split("@")
        if kind in ks.split("+"): return b
    m = re.search(r"sims=(\d+/\d+)", inner)
    return m.group(1) if m else None


def label(spec, kind):
    if spec is None or "mcts:" not in spec: return "rule"
    if "greedy=" in spec.split("mcts:")[-1]: return "greedy"
    n = net_class(spec); b = seat_budget(spec, kind)
    lvl = {"256/64": "256", "64/16": "64", "16/4": "16"}.get(b, b)
    if n == "w5": return {"256": "strong", "64": "w5mid", "16": "w5low"}.get(lvl, "w5_" + str(lvl))
    return "old" + str(lvl)


def load_tables(files):
    t = {}
    for f in files:
        if not os.path.exists(f): continue
        for l in open(f):
            r = json.loads(l); t.setdefault(r["seed"], r)
    return t


def read(p, name): return shardpack.read_array(os.path.join(p, name))


def one(p):
    try:
        sch = json.loads(shardpack.read_bytes(p, "schema.json"))
        meta = read(p, "meta"); off = read(p, "opt_off").astype(np.int64); pi = read(p, "pi").astype(np.float32)
    except Exception as e:
        return p, None, str(e)
    mi = {k: i for i, k in enumerate(sch["meta"])}
    cs = np.concatenate([[0.0], np.cumsum(pi, dtype=np.float64)])
    has = (cs[off[1:]] - cs[off[:-1]]) > 0.5
    return p, (sch.get("kinds", 13), meta[:, mi["seed"]], meta[:, mi["actor"]], meta[:, mi["tree_kind"]], meta[:, mi["sims"]], has), None


def survey(out, sample=None):
    res = {}
    for src, (dirs, tfiles) in SOURCES.items():
        tables = load_tables(tfiles)
        paths = sorted(os.path.join(d, x) for d in dirs for x in shardpack.entries(d))
        if sample: paths = paths[::max(1, len(paths) // sample)]
        seen = set(); C = collections.Counter(); S = collections.Counter(); K = collections.Counter(); games = collections.Counter(); miss = 0
        with ProcessPoolExecutor(2) as ex:
            for p, r, err in ex.map(one, paths, chunksize=64):
                if r is None: continue
                kinds, seed, actor, tk, sims, has = r
                if not len(seed): continue
                s0 = int(seed[0])
                if s0 in seen: continue   # a table generated twice: first copy (as reshard)
                seen.add(s0)
                t = tables.get(s0)
                if t is None: miss += 1; continue
                grp = "dvu" if str(t.get("id", "")).startswith("dvu") else ("adaptive" if t.get("sched") == "adaptive" else "base")
                games[grp] += 1
                for a, k, sm, h in zip(actor.tolist(), tk.tolist(), sims.tolist(), has.tolist()):
                    kn = KINDS22[k] if 0 <= k < 22 else "delegated"
                    lab = label(t["seats"][a], kn)
                    pol = "pi" if h else "nopi"
                    C[(grp, lab, pol)] += 1
                    S[(lab, str(sm))] += 1
                    K[(lab, kn, pol)] += 1
        res[src] = {"games": dict(games), "missing_table": miss, "by_class": {"|".join(k): v for k, v in C.items()},
                    "sims_by_class": {"|".join(k): v for k, v in S.items()}, "by_kind": {"|".join(k): v for k, v in K.items()}}
        print(src, json.dumps(res[src]["games"]), miss, flush=True)
        json.dump(res, open(out, "w"), indent=1)


if __name__ == "__main__":
    if sys.argv[1] == "survey":
        survey(sys.argv[2], int(sys.argv[sys.argv.index("--sample") + 1]) if "--sample" in sys.argv else None)
