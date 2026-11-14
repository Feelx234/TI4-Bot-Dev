"""Group per-game shards into training shards and held-out shards by game seed.

python tools/mcts/features_v3/reshard.py --src DIR [DIR...] --train OUT_TRAIN --games-per-shard 20 \
    [--held OUT_HELD --held-from OLD_SHARD [OLD_SHARD...] --held-groups] [--workers 4]

* `--src`: directories of per-game shards (`mcts_selfplay --per-shard 1`, `mcts_dataset --per-shard 1`).
* `--held-from`: shards of the OLD (v2) data that were held out; the games (seeds) in them are the held-out games. With `--held-groups` the held
  games are written as one held shard per old held shard (same games, same grouping); the others are grouped `--games-per-shard` at a time
  in seed order into `OUT_TRAIN/t<first seed>`.
* Concatenation keeps the arrays of every shard as they are (the records of a game stay together and in order).
"""
from __future__ import annotations

import argparse
import gzip
import json
import shutil
import sys
from concurrent.futures import ProcessPoolExecutor
from pathlib import Path

import numpy as np

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from ti4mcts.data import ARRAYS, read_array  # noqa: E402
from ti4mcts.stream import find_shards  # noqa: E402


def load(p: Path) -> dict:
    out = {name: np.asarray(read_array(p / name)) for name in ARRAYS}
    zo = p / "zo.npy.gz"
    if zo.exists() or (p / "zo.npy").exists():
        out["zo"] = np.asarray(read_array(p / "zo"))
    if (p / "tl.npy.gz").exists() or (p / "tl.npy").exists():  # the solo line's time labels
        out["tl"] = np.asarray(read_array(p / "tl"))
    return out


def seeds_of(p: Path) -> list[int]:
    m = read_array(p / "meta")
    schema = json.loads((p / "schema.json").read_text())
    i = schema["meta"].index("seed")
    return sorted({int(x) for x in np.asarray(m[:, i])})


def concat(parts: list[dict]) -> dict:
    # A game without a recorded seat writes an EMPTY shard whose schema is the default (v3) layout: skip empty parts so that v4/v5 games concatenate.
    parts = [p for p in parts if len(p["ask_kind"]) > 0] or parts[:1]
    out = {}
    names = list(parts[0].keys())
    for name in names:
        if name == "opt_off":
            continue
        out[name] = np.concatenate([p[name] for p in parts], axis=0)
    off, base = [np.zeros(1, dtype=np.uint32)], 0
    for p in parts:
        o = np.asarray(p["opt_off"], dtype=np.int64)
        off.append((o[1:] + base).astype(np.uint32))
        base += int(o[-1])
    out["opt_off"] = np.concatenate(off)
    return out


def write(dst: Path, arrays: dict, schema_src: Path) -> None:
    dst.mkdir(parents=True, exist_ok=True)
    for name, a in arrays.items():
        with gzip.open(dst / f"{name}.npy.gz", "wb", compresslevel=3) as f:
            np.lib.format.write_array(f, np.ascontiguousarray(a))
    shutil.copy(schema_src / "schema.json", dst / "schema.json")


def job(args):
    dst, srcs = args
    dst = Path(dst)
    if (dst / "schema.json").exists():
        return str(dst)
    tmp = dst.with_name(dst.name + ".tmp")
    loaded = [(s, load(Path(s))) for s in srcs]
    first = next((s for s, p in loaded if len(p['ask_kind']) > 0), srcs[0])
    write(tmp, concat([p for _, p in loaded]), Path(first))
    tmp.rename(dst)
    return str(dst)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--src", nargs="+", required=True)
    ap.add_argument("--train", required=True)
    ap.add_argument("--games-per-shard", type=int, default=20)
    ap.add_argument("--held", default=None)
    ap.add_argument("--held-from", nargs="*", default=[])
    ap.add_argument("--workers", type=int, default=4)
    ap.add_argument("--held-every", type=int, default=0, help="hold out every N-th game (by seed order), grouped --games-per-shard at a time (te redo)")
    a = ap.parse_args()
    shards = find_shards(a.src)
    by_seed = {}
    for p in shards:
        for s in seeds_of(p):
            by_seed.setdefault(s, []).append(p)
    held_seeds, held_jobs = set(), []
    if a.held:
        for i, old in enumerate(find_shards(a.held_from) if a.held_from else []):
            ss = [s for s in seeds_of(old) if s in by_seed]
            held_seeds |= set(ss)
            if ss:
                held_jobs.append((str(Path(a.held) / f"h{i:02d}_{Path(old).name}"), [str(p) for s in ss for p in by_seed[s]]))
    if a.held and a.held_every:
        extra = [s for i, s in enumerate(sorted(by_seed)) if i % a.held_every == a.held_every - 1 and s not in held_seeds]
        held_seeds |= set(extra)
        for lo in range(0, len(extra), a.games_per_shard):
            chunk = extra[lo:lo + a.games_per_shard]
            held_jobs.append((str(Path(a.held) / f"e{chunk[0]:08d}"), [str(p) for s in chunk for p in by_seed[s]]))
    jobs_held = held_jobs
    train_seeds = [s for s in sorted(by_seed) if s not in held_seeds]
    jobs = list(jobs_held)
    for lo in range(0, len(train_seeds), a.games_per_shard):
        chunk = train_seeds[lo:lo + a.games_per_shard]
        jobs.append((str(Path(a.train) / f"t{chunk[0]:08d}"), [str(p) for s in chunk for p in by_seed[s]]))
    Path(a.train).mkdir(parents=True, exist_ok=True)
    if a.held:
        Path(a.held).mkdir(parents=True, exist_ok=True)
    with ProcessPoolExecutor(a.workers) as ex:
        n = sum(1 for _ in ex.map(job, jobs))
    print(json.dumps({"games": len(by_seed), "held_games": len(held_seeds), "train_games": len(train_seeds), "shards_written": n}))


if __name__ == "__main__":
    main()
