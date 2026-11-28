"""Record selection for the strong-data lane (docs/MCTS_STRONGDATA.md). Inactive unless `TI4_SD_SELECT` names a JSON spec.

Spec: {"seatmap": NPZ, "kinds": 13, "rules": [{"prefix": DIR, "keep": [class names] | "all", "policy": [class names] | "all", "frac": F, "salt": S}, ...]}
* The first rule whose prefix starts the shard path applies; a shard under no rule is left untouched (old v3 pool, imitation, held sets).
* keep: the record classes kept as rows (`seatmap.CLASS_NAMES`); policy: the classes that keep their policy target (the others get an all-0
  target = value loss only, as the recorder's no-target rows); frac: a deterministic random share of the kept rows (hash of seed, decision
  and actor with `salt`), for the size-matched controls.
* kinds: the net's layout (13 = W5f's): records of a tree kind >= kinds are dropped and the global / option blocks of a wider shard are
  sliced to the narrow layout (every column a wider layout adds comes after the narrow layout's columns of its block).
* Group shard: a directory with `group.json` ({"sources": [shard dirs]}) is the concatenation of its sources after the selection
  (the not-yet-resharded v5d games, read in place).
"""
from __future__ import annotations

import json
import os
import sys
from dataclasses import replace
from pathlib import Path

import numpy as np

_SPEC = None
_GROUP_ROOT = None
PER_RECORD = ("sys", "sys_id", "adj", "seat", "seat_fac", "obj", "obj_id", "glob", "ask_kind", "z", "vp", "meta")
PER_OPTION = ("opt", "opt_kind", "opt_ptr", "opt_mask", "pi")


def spec():
    global _SPEC
    p = os.environ.get("TI4_SD_SELECT")
    if not p:
        return None
    if _SPEC is None or _SPEC[0] != p:
        _SPEC = (p, json.load(open(p)))
    return _SPEC[1]


def _classes(sp, shard):
    sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "strongdata"))
    import seatmap
    return seatmap.classes(sp["seatmap"], shard.meta("seed"), shard.meta("actor"), shard.meta("tree_kind"), shard.meta("sims")), seatmap.CLASS_NAMES


def _rule(sp, root: Path):
    r = str(root)
    for rule in sp.get("rules", []):
        if r.startswith(rule["prefix"]):
            return rule
    return None


def subset(shard, rows: np.ndarray, zero_pi: np.ndarray | None = None, kinds: int | None = None):
    """Shard arrays restricted to `rows` (sorted), policy targets of `zero_pi` rows (bool over the kept rows) zeroed, blocks narrowed."""
    from .schema import extra_opt

    a, s = shard.a, shard.schema
    off = np.asarray(a["opt_off"], dtype=np.int64)
    starts, ends = off[rows], off[rows + 1]
    oidx = np.concatenate([np.arange(lo, hi) for lo, hi in zip(starts.tolist(), ends.tolist())]) if len(rows) else np.zeros(0, np.int64)
    out = {k: np.asarray(a[k][rows]) for k in PER_RECORD}
    out.update({k: np.asarray(a[k][oidx]) for k in PER_OPTION})
    out["opt_off"] = np.concatenate([[0], np.cumsum(ends - starts)]).astype(np.uint32)
    if a.get("zo") is not None:
        out["zo"] = np.asarray(a["zo"][rows])
    if zero_pi is not None and zero_pi.any():
        pi = out["pi"].copy()
        o = out["opt_off"].astype(np.int64)
        for i in np.flatnonzero(zero_pi).tolist():
            pi[o[i]:o[i + 1]] = 0
        out["pi"] = pi
    schema = s
    if kinds is not None and kinds < s.kinds:
        fg = s.fg - (s.kinds - kinds)
        fa = s.fa - (extra_opt(s.kinds) - extra_opt(kinds))
        out["glob"] = np.ascontiguousarray(out["glob"][:, :fg])
        out["opt"] = np.ascontiguousarray(out["opt"][:, :fa])
        schema = replace(s, kinds=kinds, fg=fg, fa=fa, names={})
    return out, schema


def apply(shard) -> None:
    """In place: the selection of the spec on a loaded shard (no-op without a spec or a matching rule)."""
    sp = spec()
    if sp is None:
        return
    rule = _rule(sp, _GROUP_ROOT or shard.root)   # a group's sources take the group's rule
    if rule is None:
        return
    rule = rule or {"keep": "all", "policy": "all"}
    kinds = sp.get("kinds")
    cls, names = _classes(sp, shard)
    tk = shard.meta("tree_kind").astype(np.int64)
    keep = np.ones(len(shard), bool) if rule.get("keep", "all") == "all" else np.isin(cls, [names.index(c) for c in rule["keep"]])
    if kinds is not None:
        keep &= tk < kinds
    frac = float(rule.get("frac", 1.0))
    if frac < 1.0:
        seed = shard.meta("seed").astype(np.uint64)
        if rule.get("frac_unit") == "game":   # whole games (docs/MCTS_SCRATCH_LEARNING_CURVE.md): nested subsets of tables, as new data arrives
            dec = act = np.zeros_like(seed)
        else:
            dec, act = shard.meta("decision").astype(np.uint64), shard.meta("actor").astype(np.uint64)
        with np.errstate(over="ignore"):
            h = (seed * np.uint64(0x9E3779B97F4A7C15) + dec * np.uint64(0xBF58476D1CE4E5B9)
                 + act * np.uint64(0x94D049BB133111EB) + np.uint64(int(rule.get("salt", 0)))) >> np.uint64(11)
        keep &= (h.astype(np.float64) / float(1 << 53)) < frac
    rows = np.flatnonzero(keep)
    pol = rule.get("policy", "all")
    zero = None if pol == "all" else ~np.isin(cls[rows], [names.index(c) for c in pol])
    out, schema = subset(shard, rows, zero, kinds)
    shard.a = out
    shard.schema = schema
    shard.n = len(rows)
    shard.sd_classes = cls[rows]


def load_group(shard, root: Path) -> None:
    """A group directory: its sources loaded (each through `apply`) and concatenated."""
    from .data import Shard

    g = json.load(open(root / "group.json"))
    global _GROUP_ROOT
    parts, first = [], None
    _GROUP_ROOT = root
    try:
        for src in g["sources"]:
            s = Shard(src)
            first = first or s
            if len(s):
                parts.append(s)
    finally:
        _GROUP_ROOT = None
    if not parts:
        if first is None:
            raise ValueError(f"{root}: an empty group")
        parts = [first]   # every source selected away (a whole-game share): an empty shard of the narrowed layout
    schema = parts[0].schema
    for p in parts[1:]:
        if (p.schema.fg, p.schema.fa, p.schema.kinds) != (schema.fg, schema.fa, schema.kinds):
            raise ValueError(f"{root}: mixed layouts in a group ({p.root})")
    a = {}
    for k in PER_RECORD + PER_OPTION:
        a[k] = np.concatenate([np.asarray(p.a[k]) for p in parts])
    offs, base = [], 0
    for p in parts:
        o = np.asarray(p.a["opt_off"], dtype=np.int64)
        offs.append(o[:-1] + base); base += int(o[-1])
    a["opt_off"] = np.concatenate(offs + [np.array([base])]).astype(np.uint32)
    if all(p.a.get("zo") is not None for p in parts):
        a["zo"] = np.concatenate([np.asarray(p.a["zo"]) for p in parts])
    shard.a = a
    shard.schema = schema
    shard.n = len(a["ask_kind"])
    if all(hasattr(p, "sd_classes") for p in parts):
        shard.sd_classes = np.concatenate([p.sd_classes for p in parts])
