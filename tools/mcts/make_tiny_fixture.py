"""Write the small parity fixtures of the Rust forward pass (`crates/ti4-mcts-net/tests/fixtures/`).

Small models (d 16, 2 heads) with random weights (every parameter perturbed, so no path is zero):

    /root/mcts-venv/bin/python tools/mcts/make_tiny_fixture.py SHARD_DIR crates/ti4-mcts-net/tests/fixtures/tiny
        the original fixture: 24 records of a real shard, mean readout (weights format 1; kept as committed)
    /root/mcts-venv/bin/python tools/mcts/make_tiny_fixture.py --pool-fixtures SHARD_DIR crates/ti4-mcts-net/tests/fixtures
        the readout fixtures: `tiny-attn`, `tiny-mean-edge` (24 real records of SHARD_DIR, the shard's feature version, every
        other record cut down to an edge case: a single system token, no objective, empty seats, or all three) and `tiny-v2-attn`,
        `tiny-v2-mean` (synthetic records at the feature version 2 widths, the same edge cases)
"""

from __future__ import annotations

import sys
import tempfile
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

import numpy as np  # noqa: E402
import torch  # noqa: E402

from ti4mcts.data import Shard  # noqa: E402
from ti4mcts.export import write_fixtures  # noqa: E402
from ti4mcts.model import Config, Net  # noqa: E402
from ti4mcts.schema import Schema  # noqa: E402
from ti4mcts.synth import DEFAULT_DIMS, META, subset, synthetic, write_shard  # noqa: E402

#: The feature version 2 widths (`crates/ti4-mcts-features/src/encode.rs` at 6b29e90d4: 13 tree kinds, FG 23, FA 81). The readout does not
#: depend on them: these fixtures only check that the forward pass reads its widths from the header.
V2_WIDTHS = {"feature_version": 2, "fg": 23, "fa": 81}


def small(schema, pool: str, seed: int) -> Net:
    torch.manual_seed(seed)
    net = Net(schema, Config(d=16, heads=2, ff=32, sys_blocks=2, joint_blocks=1, fac_dim=4, obj_dim=4, kind_dim=4, head_hidden=16, pool=pool, pool_queries=3))
    with torch.no_grad():
        for p in net.parameters():
            p.add_(torch.randn_like(p) * 0.1)
    return net


def edge_cases(a: dict) -> dict:
    """Cut records down: `i % 8` 1: a single system token; 3: no objective; 5: two empty seats (one the actor's); 7: all three."""
    a = {k: np.array(v) for k, v in a.items()}
    off = a["opt_off"].astype(np.int64)
    for i in range(len(a["sys_id"])):
        lo, hi = off[i], off[i + 1]
        m = i % 8
        if m in (1, 7):
            keep = int(np.flatnonzero(a["sys_id"][i] >= 0)[0])
            a["sys_id"][i, :] = -1
            a["sys_id"][i, keep] = 0
            p = a["opt_ptr"][lo:hi, 0]
            a["opt_ptr"][lo:hi, 0] = np.where(p == keep, p, -1)
        if m in (3, 7):
            a["obj_id"][i, :] = -1
            a["opt_ptr"][lo:hi, 1] = -1
        if m in (5, 7):
            a["seat_fac"][i, [0, 2]] = -1
    return a


def pool_fixtures(shard_dir: str, out_root: Path) -> None:
    shard = Shard(shard_dir)
    rows = np.sort(np.random.default_rng(3).choice(len(shard), size=24, replace=False)).tolist()
    real = edge_cases(subset({k: np.asarray(v) for k, v in shard.a.items()}, rows))
    d = dict(DEFAULT_DIMS)
    d.update(V2_WIDTHS)
    d["meta"], d["names"] = META, {}
    v2 = Schema.from_dict(d)
    syn = edge_cases(synthetic(16, seed=11, schema=v2))
    with tempfile.TemporaryDirectory() as tmp:
        write_shard(Path(tmp) / "real", real, shard.schema, compress=False)
        write_shard(Path(tmp) / "v2", syn, v2, compress=False)
        rs, vs = Shard(Path(tmp) / "real"), Shard(Path(tmp) / "v2")
        for name, s, pool, seed in (("tiny-attn", rs, "attn", 7), ("tiny-mean-edge", rs, "mean", 8), ("tiny-v2-attn", vs, "attn", 9), ("tiny-v2-mean", vs, "mean", 10)):
            print(name, write_fixtures(small(s.schema, pool, seed), s, out_root / name, n=len(s), seed=3))


def v3_fixtures(shard_dir: str, out_root: Path) -> None:
    """`tiny-v3-mean` and `tiny-v3-attn`: 24 real feature-version-3 records of SHARD_DIR (every other one an edge case)."""
    shard = Shard(shard_dir)
    assert shard.schema.feature_version == 3, "give a feature-version-3 shard"
    rows = np.sort(np.random.default_rng(3).choice(len(shard), size=24, replace=False)).tolist()
    real = edge_cases(subset({k: np.asarray(v) for k, v in shard.a.items()}, rows))
    with tempfile.TemporaryDirectory() as tmp:
        write_shard(Path(tmp) / "real", real, shard.schema, compress=False)
        rs = Shard(Path(tmp) / "real")
        for name, pool, seed in (("tiny-v3-mean", "mean", 12), ("tiny-v3-attn", "attn", 13)):
            print(name, write_fixtures(small(rs.schema, pool, seed), rs, out_root / name, n=len(rs), seed=3))


def main() -> None:
    if sys.argv[1] == "--v3-fixtures":
        v3_fixtures(sys.argv[2], Path(sys.argv[3]))
        return
    if sys.argv[1] == "--pool-fixtures":
        pool_fixtures(sys.argv[2], Path(sys.argv[3]))
        return
    shard, out = Shard(sys.argv[1]), Path(sys.argv[2])
    m = write_fixtures(small(shard.schema, "mean", 7), shard, out, n=24, seed=3)
    print(m)


if __name__ == "__main__":
    main()
