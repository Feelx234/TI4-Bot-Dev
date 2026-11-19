"""Drop the records of chosen (game seed, seat) pairs at load time (docs/MCTS_TURNHORIZON_RECORD.md). Inactive unless `TI4_SD_EXCLUDE` names a file.

The file holds one excluded seat per line: `SEED SEAT [anything else]` (whitespace separated; `#` starts a comment). It is what
`tools/mcts/diversity/th_exclude.py` writes for the recorded turn-horizon seats of the v5d stream: every record whose `meta` columns
`seed` and `actor` (the absolute seat that recorded it) match a line is dropped; the other seats of the same game stay.

Hooked into `data.Shard` right after the arrays are read, so it applies to every stage that loads shards through it: the generator's
per-game shards, resharded training / held shards (reshard keeps `meta`), `replay_extract` output (it carries `meta` over) and the
sources of a group shard (each source is a `Shard`). Several files: separate them with `:`.
"""
from __future__ import annotations

import os

import numpy as np

PER_OPTION = ("opt", "opt_kind", "opt_ptr", "opt_mask", "pi")

_CACHE: tuple[str, np.ndarray] | None = None


def load(spec: str) -> np.ndarray:
    """Sorted unique keys seed * 8 + seat of the files in `spec` (`:`-separated)."""
    keys = []
    for p in spec.split(":"):
        if not p:
            continue
        for line in open(p):
            line = line.split("#", 1)[0].split()
            if len(line) >= 2:
                seed, seat = int(line[0]), int(line[1])
                if not 0 <= seat < 8:
                    raise ValueError(f"{p}: seat {seat} out of range")
                keys.append(seed * 8 + seat)
    return np.unique(np.asarray(keys, dtype=np.int64))


def keys() -> np.ndarray | None:
    global _CACHE
    spec = os.environ.get("TI4_SD_EXCLUDE")
    if not spec:
        return None
    if _CACHE is None or _CACHE[0] != spec:
        _CACHE = (spec, load(spec))
    return _CACHE[1]


def excluded_rows(seed: np.ndarray, actor: np.ndarray, ex: np.ndarray) -> np.ndarray:
    """Bool per record: its (seed, actor) is in `ex`."""
    k = seed.astype(np.int64) * 8 + actor.astype(np.int64)
    return np.isin(k, ex)


def subset_arrays(a: dict, rows: np.ndarray, n: int) -> dict:
    """The arrays restricted to `rows` (sorted record indices). Per-record arrays (first dimension n, any name: zo, tl, ...) and the
    option block (`PER_OPTION` sliced by `opt_off`) are cut; anything else is kept as is."""
    off = np.asarray(a["opt_off"], dtype=np.int64)
    starts, ends = off[rows], off[rows + 1]
    oidx = np.concatenate([np.arange(lo, hi) for lo, hi in zip(starts.tolist(), ends.tolist())]) if len(rows) else np.zeros(0, np.int64)
    out = {}
    for k, v in a.items():
        if v is None or k == "opt_off":
            out[k] = v
        elif k in PER_OPTION:
            out[k] = np.asarray(v[oidx])
        elif hasattr(v, "shape") and len(v.shape) and v.shape[0] == n:
            out[k] = np.asarray(v[rows])
        else:
            out[k] = v
    out["opt_off"] = np.concatenate([[0], np.cumsum(ends - starts)]).astype(np.uint32)
    return out


def apply(shard) -> int:
    """In place on a loaded shard (`.a`, `.schema`, `.n`): drop the excluded records. Returns the number dropped (0 without the env)."""
    ex = keys()
    if ex is None or len(ex) == 0 or shard.n == 0:
        return 0
    mi = shard.schema.meta_index
    m = shard.a["meta"]
    drop = excluded_rows(np.asarray(m[:, mi("seed")]), np.asarray(m[:, mi("actor")]), ex)
    if not drop.any():
        return 0
    rows = np.flatnonzero(~drop)
    shard.a = subset_arrays(shard.a, rows, shard.n)
    shard.n = len(rows)
    shard.th_excluded = int(drop.sum())
    return shard.th_excluded
