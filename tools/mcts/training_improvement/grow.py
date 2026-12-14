#!/usr/bin/env python3
"""grow.py IN.t4w OUT.t4w [--sys-blocks 3 --joint-blocks 2 --ff 192 --head-hidden 128 --seed 0] : a BIGGER net computing exactly the same function
as IN (same d, heads): new blocks have zero output projections (identity), new feed-forward / head units have zero outgoing weights (random
incoming weights, so they get gradients). Prints the parameter counts and checks on random inputs that the outputs are unchanged."""
import argparse, sys
from pathlib import Path
import numpy as np
import torch
sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from ti4mcts.data import Shard, make_batch
from ti4mcts.export import load_net, read_weights, write_weights
from ti4mcts.model import Config, Net, parameter_count
from ti4mcts.schema import Schema


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("src"); ap.add_argument("out")
    ap.add_argument("--sys-blocks", type=int, default=3); ap.add_argument("--joint-blocks", type=int, default=2)
    ap.add_argument("--ff", type=int, default=192); ap.add_argument("--head-hidden", type=int, default=128); ap.add_argument("--seed", type=int, default=0)
    ap.add_argument("--check-shard", required=True, help="a shard (directory or packed) of the net's feature version, for the identity check")
    a = ap.parse_args()
    shard = Shard(a.check_shard)
    header, _ = read_weights(a.src)
    dims = header["dims"]
    schema = shard.schema
    assert all(int(dims[k]) == getattr(schema, k) for k in ("fs", "fp", "fo", "fg", "fa")) and int(dims.get("kinds", 13)) == schema.kinds, ("shard schema differs from the net: set TI4_SD_SELECT", dims, schema.dims())
    old = load_net(a.src, schema)
    torch.manual_seed(a.seed)
    cfg = Config.from_dict({**header["config"], "sys_blocks": a.sys_blocks, "joint_blocks": a.joint_blocks, "ff": a.ff, "head_hidden": a.head_hidden})
    new = Net(schema, cfg)
    src, dst = old.state_dict(), new.state_dict()
    for name, t in dst.items():
        if name in src:
            s = src[name]
            if s.shape == t.shape:
                t.copy_(s)
                continue
            assert s.dim() == t.dim() and all(x <= y for x, y in zip(s.shape, t.shape)), (name, s.shape, t.shape)
            # A widened layer: the old part is copied; outgoing weights of the new units (columns of the layer that reads them) are zero.
            if name.endswith("ff2.weight") or name in ("v_win.weight", "v_vp.weight", "p2.weight"):
                t.zero_()
            t[tuple(slice(0, n) for n in s.shape)] = s
        else:
            assert name.startswith(("sys_blocks.", "joint_blocks.")), name
            if name.endswith((".out.weight", ".out.bias", ".ff2.weight", ".ff2.bias")):
                t.zero_()
    new.load_state_dict(dst)
    new.eval(); old.eval()
    b = make_batch(shard, np.arange(min(64, len(shard))))
    with torch.no_grad():
        x, y = old(b), new(b)
    diff = {k: float((x[k] - y[k]).masked_fill(~b["opt_valid"], 0).abs().max()) if k == "logits" else float((x[k] - y[k]).abs().max()) for k in ("win", "vp", "logits")}
    assert max(diff.values()) < 1e-4, diff
    write_weights(new, a.out)
    print(f"{a.out}: {parameter_count(old)} -> {parameter_count(new)} parameters; config {cfg.to_dict()}; max output difference {diff}; dims {dims}")


main()
