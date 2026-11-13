"""Time labels for shards that were recorded without them (docs/MCTS_SOLO.md, the 4-player time heads), computed from the records themselves:
round and phase (glob), every seat's victory points (seat block, VP / 10), the actor and its relative seat order (meta), and the result line of the game
(final points, finished). No replay.

Per record of seat s at (round r, phase p) the labels are those of `mcts_tables --time-labels`, with two approximations: the seat's own action count is
unknown, so a win or a milestone in the same round's action phase falls in slot A1 (A2 is never labelled), and the clock inside the action phase is
taken at its middle (f = 0.44). Columns of the label array (width `WIDTH`):

    0 slot  1 event  2 offset  3 phase  4 vp  5 t  6 round  7 actions(0)  8..16 milestone slot of levels 1..9, 17 reserved,  18 first-win slot  19 first-win offset
    (the milestone code: >= 0 the slot where level k was reached; -1 masked (level at or below the current VP); <= -2 censored, -(slot + 2) = the last slot
    the seat is known to have survived without reaching it; a censored slot of -1 survives nothing)

and `ms` (the old regression outputs): the remaining time to each level, NaN when unobserved.
"""

from __future__ import annotations

import json
from pathlib import Path

import numpy as np

SLOTS = 17
WIDTH = 20
LEVELS = 9
ACTION_MID = 0.44


def clock(round_: int, phase: int) -> float:
    f = (0.04, ACTION_MID, 0.86, 0.96)[phase]
    return (round_ - 1) + f


def slot_of(r: int, p: int, rw: int, pw: int) -> int:
    """The hazard slot of an event at (rw, pw) seen from a record at (r, p); the unknown action count puts a same-round action event in A1."""
    d = rw - r
    if d <= 0:
        if pw >= 2 or p >= 2:
            return 2
        return 0
    return min(3 + 2 * (d - 1) + (1 if pw >= 2 else 0), SLOTS)


def load_game(shard_dir: Path, result: dict):
    """Arrays of one game shard sorted by decision: round, phase, actor, absolute VP per seat, plus the per-record actor; and the game facts."""
    from .data import Shard

    s = Shard(shard_dir)
    names = s.schema.names if hasattr(s.schema, "names") else json.loads((Path(shard_dir) / "schema.json").read_text())["names"]
    gi, si = names["glob"], names["seat"]
    glob = np.asarray(s.a["glob"], dtype=np.float32)
    seat = np.asarray(s.a["seat"], dtype=np.float32)
    rnd = np.rint(glob[:, gi.index("round")] * 10).astype(np.int64) if glob[:, gi.index("round")].max() <= 2.0 else glob[:, gi.index("round")].astype(np.int64)
    meta_round = np.asarray(s.meta("round"), dtype=np.int64)
    rnd = meta_round
    phase = np.stack([glob[:, gi.index(f"phase_{p}")] for p in ("Strategy", "Action", "Status", "Agenda")], 1).argmax(1)
    actor = np.asarray(s.meta("actor"), dtype=np.int64)
    dec = np.asarray(s.meta("decision"), dtype=np.int64)
    rel = np.stack([np.asarray(s.meta(f"rel{k}"), dtype=np.int64) for k in range(4)], 1)
    vp_rel = seat[:, :, si.index("vp")] * 10.0
    vp_abs = np.zeros((len(dec), 4), dtype=np.float32)
    for i in range(len(dec)):
        for k in range(4):
            vp_abs[i, rel[i, k]] = vp_rel[i, k]
    order = np.argsort(dec, kind="stable")
    return {"order": order, "round": rnd[order], "phase": phase[order], "actor": actor[order], "vp": np.rint(vp_abs[order]).astype(np.int64), "n": len(dec), "rel": rel[order]}


_TABLE = None


def _table() -> dict:
    global _TABLE
    if _TABLE is None:
        _TABLE = json.loads((Path(__file__).parent / "relabel_table.json").read_text())
    return _TABLE


def _cell(r: int, p: int) -> tuple[int, int]:
    """The (round, VP-bearing phase) cell a moment belongs to: strategy -> the round's action cell, agenda -> its status cell."""
    return (r, 1 if p <= 1 else 2)


def _cells_between(a: tuple[int, int] | None, b: tuple[int, int]) -> list[tuple[int, int]]:
    start = a if a is not None else (1, 1)
    out, cur = [], start
    while cur <= b:
        out.append(cur)
        cur = (cur[0], 2) if cur[1] == 1 else (cur[0] + 1, 1)
    return out or [b]


def relabel(g: dict, result: dict, rng: np.random.Generator | None = None) -> tuple[np.ndarray, np.ndarray]:
    """(labels [n, WIDTH], ms [n, 10]) in the ORIGINAL record order of the shard. The phase of the winning moment (and of every milestone moment) is
    SAMPLED from what the records allow (`relabel_table.json`: the empirical share of status-phase wins given the last record's round distance and
    phase, estimated on the solo games, where the truth is known), so the labels are right in distribution."""
    rng = rng or np.random.default_rng(int(result.get("seed", 0)))
    n = g["n"]
    r, p, actor, vp = g["round"], g["phase"], g["actor"], g["vp"]
    finished = bool(result.get("finished"))
    final = np.asarray(result["vp"], dtype=np.float32)
    rw = int(result.get("round", r[-1]))
    dd = min(max(rw - int(r[-1]), 0), 2)
    cnt = _table().get(f"{dd}|{int(p[-1])}", {"1": 1})
    pw = 2 if rng.random() < cnt.get("1", 0) / max(1, sum(cnt.values())) else 1
    winner = int(np.argmax(final)) if finished and final.max() >= 10 else -1
    reach = {}
    for s in range(4):
        prev_cell = None
        k_seen = 0
        for j in range(n):
            v = int(vp[j, s])
            cur = _cell(int(r[j]), int(p[j]))
            while k_seen < min(v, 10):
                k_seen += 1
                cands = _cells_between(prev_cell, cur)
                reach[(s, k_seen)] = cands[int(rng.integers(len(cands)))]
            prev_cell = cur
        # points gained after the seat's last record (the result line knows the final points): reached between the last record and the end
        while finished and k_seen < min(int(final[s]), 10):
            k_seen += 1
            cands = _cells_between(prev_cell, (rw, pw))
            reach[(s, k_seen)] = cands[int(rng.integers(len(cands)))]
    if winner >= 0:
        reach[(winner, 10)] = (rw, pw)
    lab = np.zeros((n, WIDTH), dtype=np.float32)
    ms = np.full((n, 10), np.nan, dtype=np.float32)
    for i in range(n):
        s = int(actor[i])
        ri, pi = int(r[i]), int(p[i])
        ti = clock(ri, pi)
        vp_now = int(vp[i, s])
        end_slot = slot_of(ri, pi, rw, pw)
        if s == winner:
            lab[i, 0], lab[i, 1], lab[i, 2] = end_slot, 1.0, clock(rw, pw) - ti
        else:
            lab[i, 0], lab[i, 1], lab[i, 2] = (end_slot - 1 if finished else SLOTS - 1), 0.0, 0.0
        lab[i, 3], lab[i, 4], lab[i, 5], lab[i, 6], lab[i, 7] = pi, vp_now, ti, ri, 0
        lab[i, 18] = end_slot if finished else SLOTS
        lab[i, 19] = clock(rw, pw) - ti if finished else 0.0
        for k in range(1, LEVELS + 1):
            c = 8 + k - 1
            if k <= vp_now:
                lab[i, c] = -1
            elif (s, k) in reach:
                lk = reach[(s, k)]
                lab[i, c] = slot_of(ri, pi, lk[0], lk[1])
                ms[i, k - 1] = clock(*lk) - ti
            else:
                lab[i, c] = -((end_slot - 1 if finished else SLOTS - 1) + 2)
        if (s, 10) in reach and 10 > vp_now:
            ms[i, 9] = clock(*reach[(s, 10)]) - ti
    out, out_ms = np.zeros_like(lab), np.zeros_like(ms)
    out[g["order"]], out_ms[g["order"]] = lab, ms
    return out, out_ms
