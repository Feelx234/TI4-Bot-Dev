"""The feature schema written by `ti4-mcts-features` (`crates/ti4-mcts-features/src/schema.rs`).

The trainer never computes features: it reads the shards Rust wrote and refuses a schema it was not built for.
"""

from __future__ import annotations

import json
from dataclasses import dataclass, field, replace
from pathlib import Path

from . import shardpack

#: The feature version this trainer understands (`encode::FEATURE_VERSION` on the Rust side).
FEATURE_VERSION = 3
#: Older versions it still loads (the widths come from the schema; version 1 lacks the Xxcha kinds and the planet / agent option columns).
READABLE_VERSIONS = (1, 2, 3, 4, 5)

#: Block widths of the versions the reach work added (docs/MCTS_REACH_FEATURES.md); the later version extends the earlier one in every block
#: (columns appended), so a view of a version is a prefix of the wider records: `{version: (fs, fp, fo, fg)}`.
VERSION_WIDTHS = {3: (173, 205, 28, 31), 4: (173, 218, 28, 32), 5: (189, 221, 28, 32)}
#: The tree kinds of every net before docs/MCTS_NEWKINDS.md; a schema with more (`kinds`, 18) has `kinds - BASE_KINDS` more global columns
#: (after every other global column) and `NK_COLS` more option columns (after every other option column).
BASE_KINDS = 13
NK_COLS = 29
#: The fused layout (21 kinds, docs/MCTS_NEWKINDS.md "Fusion") appends to every option row the look-ahead columns and the pair columns
#: (the follow-up option's first `FA + NK_COLS` columns and a flag), FA being the option width of the 13-kind layout (81).
KINDS_18 = 18
KINDS_21 = 21
#: The token split (docs/MCTS_TOKENSPLIT.md) appends `TS_COLS` option columns after the pair columns: 22 kinds.
ALL_KINDS = 22
FA_BASE = 81
LOOK_COLS = 3
PAIR_COLS = FA_BASE + NK_COLS + 1
TS_COLS = 10
LAYOUT_KINDS = (BASE_KINDS, KINDS_18, KINDS_21, ALL_KINDS)


def extra_opt(kinds: int) -> int:
    """Option columns a layout of `kinds` kinds has beyond the 13-kind layout."""
    if kinds not in LAYOUT_KINDS:
        raise ValueError(f"no layout with {kinds} kinds (have {LAYOUT_KINDS})")
    return (NK_COLS if kinds > BASE_KINDS else 0) + (LOOK_COLS + PAIR_COLS if kinds > KINDS_18 else 0) + (TS_COLS if kinds > KINDS_21 else 0)


@dataclass(frozen=True)
class Schema:
    feature_version: int
    max_sys: int
    seats: int
    max_obj: int
    ptrs: int
    adj_bytes: int
    kind_buckets: int
    fs: int
    fp: int
    fo: int
    fg: int
    fa: int
    meta: tuple[str, ...]
    kinds: int = BASE_KINDS
    names: dict = field(default_factory=dict, compare=False)

    @classmethod
    def from_dict(cls, d: dict) -> "Schema":
        return cls(
            feature_version=int(d["feature_version"]),
            max_sys=int(d["max_sys"]),
            seats=int(d["seats"]),
            max_obj=int(d["max_obj"]),
            ptrs=int(d["ptrs"]),
            adj_bytes=int(d["adj_bytes"]),
            kind_buckets=int(d["kind_buckets"]),
            fs=int(d["fs"]),
            fp=int(d["fp"]),
            fo=int(d["fo"]),
            fg=int(d["fg"]),
            fa=int(d["fa"]),
            meta=tuple(d["meta"]),
            kinds=int(d.get("kinds", BASE_KINDS)),
            names=d.get("names", {}),
        )

    @classmethod
    def load(cls, shard_dir: str | Path) -> "Schema":
        s = cls.from_dict(json.loads(shardpack.read_bytes(shard_dir, "schema.json")))
        s.check()
        return s

    def check(self) -> None:
        if self.feature_version not in READABLE_VERSIONS:
            raise ValueError(f"feature version {self.feature_version}: this trainer reads version {FEATURE_VERSION}")
        for block, width in (("sys", self.fs), ("seat", self.fp), ("obj", self.fo), ("glob", self.fg), ("opt", self.fa)):
            names = self.names.get(block) or []
            if names and len(names) != width:
                raise ValueError(f"schema: {len(names)} {block} names for width {width}")
        if self.adj_bytes * 8 < self.max_sys:
            raise ValueError("schema: the adjacency rows are too short")

    def dims(self) -> dict:
        """The dimensions a model is built for (stored in the exported weights)."""
        d = {k: getattr(self, k) for k in ("feature_version", "max_sys", "seats", "max_obj", "ptrs", "kind_buckets", "fs", "fp", "fo", "fg", "fa")}
        if self.kinds != BASE_KINDS:
            # Written only for the new kinds: the header of an old net stays as it was (Rust reads a missing `kinds` as 13).
            d["kinds"] = self.kinds
        return d

    def as_version(self, version: int) -> "Schema":
        """The schema of the same shards seen as feature `version` (widths of `VERSION_WIDTHS`; the column names are dropped)."""
        fs, fp, fo, fg = VERSION_WIDTHS[version]
        extra = self.kinds - BASE_KINDS
        if extra and VERSION_WIDTHS[version][3] != self.fg - extra:
            # The kind columns sit after the version's global columns, so a narrower global view would not be a prefix.
            raise ValueError(f"a {self.kinds}-kind schema of version {self.feature_version} has no prefix view as version {version}")
        return replace(self, feature_version=version, fs=fs, fp=fp, fo=fo, fg=fg + extra, names={})

    def meta_index(self, name: str) -> int:
        return self.meta.index(name)

    def to_dict(self) -> dict:
        d = self.dims()
        d.update({"adj_bytes": self.adj_bytes, "meta": list(self.meta), "names": self.names})
        return d
