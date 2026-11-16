"""Widen a net of the 13 old tree kinds (or of 18 or 21 kinds) to the layout of docs/MCTS_TOKENSPLIT.md (22 kinds: the fused layout of
docs/MCTS_NEWKINDS.md plus the token split; or 21, 18): zero input columns, nothing else changes.

    /root/mcts-venv/bin/python tools/mcts/expand_kinds.py IN.t4w OUT.t4w [--kinds 22|21|18] [--check SHARD_DIR]

* `glob_in` gets `kinds - 13` zero columns after the old global block (the new kinds' one-hot, written by the encoder after every other
  global column), `p1` gets the new option columns at the end (21 kinds: `NK_COLS` + `LOOK_COLS` + `PAIR_COLS`, from 13; from 18 the last two; 22 kinds: also `TS_COLS`, from 21 only those).
   The header's dims get `kinds`, the wider `fg`
  and `fa`; the config and every other tensor are copied.
* On a record of an old kind the expanded net gives exactly the old net's outputs (the extra columns are 0 there). On a new-kind record
  it plays an untrained prior: the warm start for training on data that contains the new kinds.
* `--check DIR`: forward both nets over the records of an OLD (13-kind) shard directory, the expanded one on the records padded with
  zero columns, and print the largest difference (expect 0).
"""

from __future__ import annotations

import argparse
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

import numpy as np  # noqa: E402
import torch  # noqa: E402

from ti4mcts.export import read_weights, write_weights  # noqa: E402
from ti4mcts.model import Config, Net  # noqa: E402
from ti4mcts.schema import ALL_KINDS, Schema, extra_opt  # noqa: E402
from ti4mcts.v3 import expand_kinds_state  # noqa: E402



def schema_of(dims: dict) -> Schema:
    return Schema.from_dict({**dims, "adj_bytes": (int(dims["max_sys"]) + 7) // 8, "meta": []})


def expand(src: str, dst: str, kinds: int = ALL_KINDS) -> tuple[Net, Net]:
    header, weights = read_weights(src)
    old = schema_of(header["dims"])
    if old.kinds >= kinds:
        raise SystemExit(f"{src}: has {old.kinds} kinds already")
    extra = kinds - old.kinds
    new = schema_of({**header["dims"], "kinds": kinds, "fg": old.fg + extra, "fa": old.fa + extra_opt(kinds) - extra_opt(old.kinds)})
    cfg = Config.from_dict(header["config"])
    state = {k: torch.from_numpy(np.array(v)) for k, v in weights.items()}
    net_old = Net(old, cfg)
    net_old.load_state_dict(state)
    net_new = Net(new, cfg)
    net_new.load_state_dict(expand_kinds_state(state, old, new))
    write_weights(net_new.eval(), dst)
    return net_old.eval(), net_new


def check(net_old: Net, net_new: Net, shard_dir: str, n: int = 256) -> float:
    from ti4mcts.data import Shard, fit, make_batch

    s = Shard(shard_dir)
    rows = np.arange(min(n, len(s)))
    b = make_batch(s, rows)
    b2 = dict(b)
    b2["glob"] = torch.from_numpy(fit(b["glob"].numpy(), net_new.schema.fg))
    b2["opt"] = torch.from_numpy(fit(b["opt"].numpy(), net_new.schema.fa))
    with torch.no_grad():
        o1, o2 = net_old(b), net_new(b2)
    valid = b["opt_valid"]
    worst = 0.0
    for key in ("win", "vp", "logits"):
        a, c = o1[key], o2[key]
        if key == "logits":
            a, c = a[valid], c[valid]
        worst = max(worst, float((a - c).abs().max()))
    return worst


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("src")
    ap.add_argument("dst")
    ap.add_argument("--kinds", type=int, default=ALL_KINDS)
    ap.add_argument("--check", help="an old-kind shard directory to compare the two nets on")
    a = ap.parse_args()
    net_old, net_new = expand(a.src, a.dst, a.kinds)
    print(f"wrote {a.dst}: kinds {net_new.schema.kinds}, fg {net_old.schema.fg} -> {net_new.schema.fg}, fa {net_old.schema.fa} -> {net_new.schema.fa}")
    if a.check:
        print(f"max |old - expanded| on {a.check}: {check(net_old, net_new, a.check):.3g}")


if __name__ == "__main__":
    main()
