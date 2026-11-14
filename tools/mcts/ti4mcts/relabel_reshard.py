"""Reshard per-game 4-player shards WITH relabelled time labels (docs/MCTS_SOLO.md): groups of games become one shard directory holding the usual arrays plus
`tl.npy.gz` (20 columns as `time_train4`: label columns 0..7, the milestone remainders 8..17, first-win 18, 19) and `lv.npy.gz` (9 milestone slot codes).

    python -m ti4mcts.relabel_reshard --shards DIR.. --results RES.jsonl.. --train OUT/train --held OUT/held [--games-per-shard 20] [--workers 4]
Every 10th game by seed (seed % 10 == 9) is held out."""

from __future__ import annotations

import argparse
import gzip
import json
import shutil
import sys
from concurrent.futures import ProcessPoolExecutor
from pathlib import Path

import numpy as np

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent / "features_v3"))
sys.path.insert(0, str(HERE.parent))

from ti4mcts.relabel import load_game, relabel  # noqa: E402
from ti4mcts.stream import find_shards  # noqa: E402
import reshard as rs  # noqa: E402


def job(args):
    dst, items = args
    dst = Path(dst)
    if (dst / "schema.json").exists():
        return str(dst)
    parts, tls, lvs = [], [], []
    for shard, res in items:
        shard = Path(shard)
        g = load_game(shard, res)
        lab, ms = relabel(g, res)
        tl = np.zeros((g["n"], 20), dtype=np.float32)
        tl[:, :8] = lab[:, :8]
        tl[:, 8:18] = ms
        tl[:, 18:20] = lab[:, 18:20]
        parts.append(rs.load(shard))
        tls.append(tl)
        lvs.append(lab[:, 8:17].astype(np.int64))
    arrays = rs.concat(parts)
    tmp = dst.with_name(dst.name + ".tmp")
    rs.write(tmp, arrays, Path(items[0][0]))
    for name, a in (("tl", np.concatenate(tls)), ("lv", np.concatenate(lvs))):
        with gzip.open(tmp / f"{name}.npy.gz", "wb", compresslevel=3) as f:
            np.lib.format.write_array(f, np.ascontiguousarray(a))
    tmp.rename(dst)
    return str(dst)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--shards", nargs="+", required=True)
    ap.add_argument("--results", nargs="+", required=True)
    ap.add_argument("--train", required=True)
    ap.add_argument("--held", required=True)
    ap.add_argument("--games-per-shard", type=int, default=20)
    ap.add_argument("--workers", type=int, default=4)
    a = ap.parse_args()
    results = {}
    for rp in a.results:
        for line in open(rp):
            try:
                g = json.loads(line)
            except ValueError:  # a line cut by a writer that is still running
                continue
            if not g.get("error") and g.get("finished") and g.get("records", 1) > 0:
                results[int(g["seed"])] = g
    games = []
    for p in find_shards(a.shards):
        name = Path(p).name
        if name[0] == "s" and int(name[1:9]) in results:
            games.append((int(name[1:9]), str(p)))
    games.sort()
    held = [(s, p) for s, p in games if s % 10 == 9]
    train = [(s, p) for s, p in games if s % 10 != 9]
    jobs = []
    for out, lst in ((a.held, held), (a.train, train)):
        Path(out).mkdir(parents=True, exist_ok=True)
        for lo in range(0, len(lst), a.games_per_shard):
            chunk = lst[lo:lo + a.games_per_shard]
            jobs.append((str(Path(out) / f"r{chunk[0][0]:08d}"), [(p, results[s]) for s, p in chunk]))
    with ProcessPoolExecutor(a.workers) as ex:
        n = sum(1 for _ in ex.map(job, jobs))
    print(json.dumps({"games": len(games), "held": len(held), "train": len(train), "shards": n}))


if __name__ == "__main__":
    main()
