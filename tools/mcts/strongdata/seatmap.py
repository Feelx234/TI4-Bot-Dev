#!/usr/bin/env python3
"""docs/MCTS_STRONGDATA.md: the seat map (seed -> per-seat teacher description) and the vectorised record class.

  seatmap.py build OUT.npz      every v5-family table file (v5, v5b, v5c, v5d, u256gen, the recorded eval-rot sets)

Per seed and absolute seat: net class (0 none/rule, 1 W5-class net, 2 older net, 3 greedy seat: records nothing), the plain budget level
(0 none, 1 = 16/4, 2 = 64/16, 3 = 256/64) and two bitmasks over the 22 tree kinds: the `kb=...@256/64` kinds and the `kb=...@16/4` kinds.
Record classes (`classes()`): 1 strong (W5-class net searched at 256/64 and the record's meta sims >= 128), 2 w5mid (W5-class at 64/16),
3 w5low (W5-class at 16/4), 4 old256, 5 old64, 6 old16, 0 unknown (seed not in the map / rule / anything else).
"""
import glob, json, os, re, sys
import numpy as np

DT = "/root/deploytmp"; D = f"{DT}/diversity"
CLASS_NAMES = ["unknown", "strong", "w5mid", "w5low", "old256", "old64", "old16"]
STRONG_NETS = ("/reach/nets/reach-w5f/", "/reach/nets/ck1", "/tokensplit/ck10-k22", "/newkinds/ck10-k21", "/diversity/nets/warm-start-", "/diversity/nets/scratch-",
               "/scheduled-training/warm-start-", "/netbench-v5/nets/w5f", "/netbench-v5/nets/warm-start-")   # reach/nets/ck10..ck14; scheduled + netbench-v5 warm starts (their bench seats)
KINDS22 = ["draft", "menu", "closing", "activate", "move", "score", "imperial", "peace", "agent_planet", "agent_infantry", "secondary", "research", "construct",
           "diplomacy", "jolnar_hero", "target", "retreat", "jolnar_agent", "window", "legendary_use", "retreat_announce", "token_split"]
LVL = {"16/4": 1, "64/16": 2, "256/64": 3}


def table_files():
    fs = [f"{D}/v5/tables.jsonl", f"{D}/v5/ext.tables.jsonl", f"{D}/v5b/tables.jsonl", f"{D}/v5c/tables.jsonl", f"{D}/v5d/tables.jsonl", f"{DT}/u256gen/tables.jsonl"]
    for r in ("eval-rot-v5", "eval-rot-v5k", "eval-rot-v5d"):
        fs += sorted(glob.glob(f"{D}/{r}/*/tables.jsonl"))
    fs += [f"{DT}/netbench-v5/tables.jsonl", f"{DT}/netbench-v5/tables-ext.jsonl"]
    fs += sorted(glob.glob(f"{DT}/scheduled-training/benchdata/*/*/tables.jsonl"))       # docs/MCTS_FRESH_SEED_BENCH.md: recorded scheduled-run bench stages
    return [f for f in fs if os.path.exists(f)]


def describe(spec):
    if "mcts:" not in spec: return 0, 0, 0, 0
    inner = spec.split("mcts:")[-1]
    if "greedy=" in inner: return 3, 0, 0, 0
    nets = re.findall(r"net=([^,]+)", inner)
    nc = 1 if nets and any(s in nets[-1] for s in STRONG_NETS) else 2
    m = re.search(r"sims=(\d+/\d+)", inner); lvl = LVL.get(m.group(1), 0) if m else 0
    hi = lo = 0
    for kb in re.findall(r"kb=([^,]+)", inner):
        ks, b = kb.split("@")
        bits = sum(1 << KINDS22.index(k) for k in ks.split("+") if k in KINDS22)
        if b == "256/64": hi |= bits
        elif b == "16/4": lo |= bits
        elif b == "64/16": pass
    return nc, lvl, hi, lo


def build(out, extra=()):
    seen = {}
    for f in list(dict.fromkeys(list(table_files()) + [x for x in extra if os.path.exists(x)])):
        for l in open(f):
            t = json.loads(l)
            if t["seed"] in seen: continue
            seen[t["seed"]] = [describe(s) for s in t["seats"]][:4]
    seeds = np.array(sorted(seen), dtype=np.int64)
    arr = np.array([seen[s] for s in seeds.tolist()], dtype=np.int64)   # [N, 4, 4]
    np.savez(out, seeds=seeds, nc=arr[:, :, 0], lvl=arr[:, :, 1], hi=arr[:, :, 2], lo=arr[:, :, 3])
    print("seeds", len(seeds))


_MAP = {}


def load_map(path):
    if path not in _MAP:
        z = np.load(path); _MAP[path] = {k: z[k] for k in z.files}
    return _MAP[path]


def classes(path, seed, actor, kind, sims):
    """Vectorised record class (see the module doc)."""
    m = load_map(path)
    seed = np.asarray(seed, np.int64); actor = np.clip(np.asarray(actor, np.int64), 0, 3); kind = np.asarray(kind, np.int64); sims = np.asarray(sims, np.int64)
    i = np.searchsorted(m["seeds"], seed); i = np.clip(i, 0, len(m["seeds"]) - 1)
    found = m["seeds"][i] == seed
    nc = np.where(found, m["nc"][i, actor], 0); lvl = m["lvl"][i, actor]
    bit = np.where((kind >= 0) & (kind < 22), np.left_shift(1, np.clip(kind, 0, 21)), 0)
    eff = np.where((m["hi"][i, actor] & bit) != 0, 3, np.where((m["lo"][i, actor] & bit) != 0, 1, lvl))
    out = np.zeros(len(seed), np.int8)
    w5 = nc == 1; old = nc == 2
    out[w5 & (eff == 3) & (sims >= 128)] = 1
    out[w5 & (eff == 3) & (sims < 128)] = 3
    out[w5 & (eff == 2)] = 2
    out[w5 & (eff == 1)] = 3
    out[old & (eff == 3)] = 4
    out[old & (eff == 2)] = 5
    out[old & (eff == 1)] = 6
    return out


if __name__ == "__main__":
    if sys.argv[1] == "build": build(sys.argv[2])
