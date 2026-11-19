#!/usr/bin/env python3
"""docs/MCTS_SHORTGAMES.md, stage P: the data of the three arms (all v5-family, no v3 pool).

    prep.py reshard     the v5-family games the diversity loop has NOT resharded yet (v5d mostly, the dvu- u256 games, a few v5b / rot games)
                        -> /root/deploytmp/shortgames-target/data/rest{b,c,d}-{train,held} (one dir per kind layout: 13 / 21 / 22), held-out seed % 20 == 19
    prep.py census      record counts per game and per round of every training shard, the arm seed lists (S, C1, C2), the per-round record shares

Training data = the loop's resharded dirs (data/v5all, v5call, v5dall: read only) + the rest dirs. Every arm reads the same dirs; the arm is a seed list
(TI4_KEEP_SEEDS, selfplay_train.keep_rows): S = games that ended in round <= 6, C1 = random games (RNG seed 0) up to the same number of RECORDS as S,
C2 = every game with an end round. Games without a finished result line with `round` are in no arm."""
import collections, json, os, random, subprocess, sys
from pathlib import Path
sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import numpy as np
from shortgames.stats import games, D
T = str(Path(__file__).resolve().parents[1]); PY = "/root/mcts-venv/bin/python"
O = "/root/deploytmp/shortgames-target"
LOOP_TRAIN = [f"{D}/data/v5all-train", f"{D}/data/v5call-train", f"{D}/data/v5dall-train"]
LOOP_HELD = [f"{D}/data/v5all-held", f"{D}/data/v5call-held", f"{D}/data/v5dall-held"]
REST = {"b": [f"{D}/v5/shards", f"{D}/v5b/shards", f"{D}/eval-rot-v5/ck10/shards", f"{D}/eval-rot-v5/ck11/shards"],
        "c": [f"{D}/v5c/shards", f"{D}/eval-rot-v5k/ck12/shards"],
        "d": [f"{D}/v5d/shards", f"{D}/eval-rot-v5d/ck13/shards", f"{D}/eval-rot-v5d/ck14/shards"]}
KINDS = {"b": 13, "c": 21, "d": 22}
TRAIN = [d for d in LOOP_TRAIN + [f"{O}/data/rest{k}-train" for k in REST] if os.path.isdir(d) and os.listdir(d)]   # (rest b / c: only empty games, no dir)
HELD = [d for d in LOOP_HELD + [f"{O}/data/rest{k}-held" for k in REST] if os.path.isdir(d) and os.listdir(d)]


def reshard():
    done = set()
    for k in ("v5all", "v5call", "v5dall"): done |= set(json.load(open(f"{D}/data/{k}-done.json")))
    g = games(); os.makedirs(f"{O}/data", exist_ok=True)
    for k, dirs in REST.items():
        src = f"{O}/src-{k}"; os.makedirs(src, exist_ok=True); n = bad = 0
        for d in dirs:
            for name in sorted(os.listdir(d)):
                s = int(name[1:].split("-")[0])
                if s in done or s not in g or not os.path.exists(f"{d}/{name}/schema.json"): continue
                if json.load(open(f"{d}/{name}/schema.json")).get("kinds", 13) != KINDS[k]:
                    bad += 1; continue
                if not os.path.exists(f"{src}/{name}"): os.symlink(f"{d}/{name}", f"{src}/{name}")
                n += 1
        print(k, "games", n, "other layout skipped (empty games write the default layout)", bad, flush=True)
        if n == 0: continue
        json.dump(sorted(done), open(f"{O}/data/rest{k}-done.json", "w")) if not os.path.exists(f"{O}/data/rest{k}-done.json") else None
        subprocess.run([PY, f"{T}/reach/reshard_v5.py", "--src", src, "--train", f"{O}/data/rest{k}-train", "--held", f"{O}/data/rest{k}-held",
                        "--done", f"{O}/data/rest{k}-done.json", "--workers", "2"], check=True)


def census():
    from ti4mcts.data import read_array
    from ti4mcts.stream import find_shards
    g = games(); recs = collections.Counter(); byr = collections.defaultdict(collections.Counter); where = collections.defaultdict(set)
    for p in find_shards(TRAIN):
        sch = json.load(open(p / "schema.json"))["meta"]
        m = np.asarray(read_array(p / "meta")); si, ri = sch.index("seed"), sch.index("round")
        for s, r in zip(m[:, si].astype(np.int64).tolist(), m[:, ri].astype(np.int64).tolist()):
            recs[s] += 1; byr[s][r] += 1
        for s in set(m[:, si].astype(np.int64).tolist()): where[s].add(str(p.parent))
    dup = [s for s, w in where.items() if len(w) > 1]
    pool = sorted(s for s in recs if s in g and s % 20 != 19)
    S = [s for s in pool if g[s][1] <= 6]; nS = sum(recs[s] for s in S)
    rng = random.Random(0); sh = pool[:]; rng.shuffle(sh); C1, n = [], 0
    for s in sh:
        if n >= nS: break
        C1.append(s); n += recs[s]
    arms = {"S": S, "C1": sorted(C1), "C2": pool}
    out = {"games_in_shards": len(recs), "without_end_round": sum(1 for s in recs if s not in g), "seeds_in_two_dirs": len(dup), "arms": {}}
    for a, L in arms.items():
        open(f"{O}/data/keep-{a}.txt", "w").write(" ".join(map(str, L)))
        rr = collections.Counter(); er = collections.Counter(g[s][1] for s in L)
        for s in L: rr.update(byr[s])
        tot = sum(rr.values())
        out["arms"][a] = {"games": len(L), "records": tot, "records_per_game": round(tot / len(L), 1), "short_game_share": round(sum(g[s][1] <= 6 for s in L) / len(L), 3),
                          "record_share_by_round": {r: round(rr[r] / tot, 4) for r in sorted(rr)}, "games_by_end_round": dict(sorted(er.items())),
                          "by_stream": dict(collections.Counter(g[s][0] for s in L))}
    seeds = []
    for tf in (f"{D}/v5b/tables.jsonl", f"{D}/v5c/tables.jsonl", f"{D}/v5d/tables.jsonl"):
        for l in open(tf):
            t = json.loads(l)
            if t.get("sched") == "adaptive": seeds.append(t["seed"])
    open(f"{O}/data/adaptive_seeds.txt", "w").write(" ".join(map(str, seeds)))
    json.dump(out, open(f"{O}/data/census.json", "w"), indent=1)
    print(json.dumps(out, indent=1))


if __name__ == "__main__":
    {"reshard": reshard, "census": census}[sys.argv[1]]()
