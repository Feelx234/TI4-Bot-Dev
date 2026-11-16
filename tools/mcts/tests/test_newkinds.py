"""docs/MCTS_NEWKINDS.md on the trainer side: the kind expansion is exact on old-kind records, the schema reads and writes `kinds`."""

from __future__ import annotations

import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

import numpy as np  # noqa: E402
import torch  # noqa: E402

from ti4mcts import data, v3  # noqa: E402
from ti4mcts.model import Config, Net  # noqa: E402
from ti4mcts.schema import BASE_KINDS, NK_COLS, TS_COLS, Schema, extra_opt  # noqa: E402
from ti4mcts.stream import TREE_KINDS  # noqa: E402
from ti4mcts.synth import DEFAULT_DIMS, META, synthetic, write_shard  # noqa: E402


def schema_of(fg, fa, kinds):
    d = dict(DEFAULT_DIMS)
    d.update({"feature_version": 3, "fs": 20, "fp": 30, "fo": 10, "fg": fg, "fa": fa, "kinds": kinds})
    d["meta"], d["names"] = META, {}
    return Schema.from_dict(d)


class Kinds(unittest.TestCase):
    def test_the_names_are_the_rust_order(self):
        self.assertEqual(len(TREE_KINDS), 22)
        self.assertEqual(TREE_KINDS[BASE_KINDS:], ["diplomacy", "jolnar_hero", "target", "retreat", "jolnar_agent", "window", "legendary_use", "retreat_announce", "token_split"])
        self.assertEqual(extra_opt(21), NK_COLS + 3 + 81 + NK_COLS + 1)
        # docs/MCTS_TOKENSPLIT.md: 22 kinds append the token-split columns after the pair columns.
        self.assertEqual(extra_opt(22), extra_opt(21) + TS_COLS)

    def test_the_schema_keeps_old_headers_unchanged(self):
        old = schema_of(12, 40, BASE_KINDS)
        self.assertNotIn("kinds", old.dims())
        new = schema_of(17, 40 + NK_COLS, 18)
        self.assertEqual(new.dims()["kinds"], 18)
        self.assertEqual(Schema.from_dict(new.to_dict()).kinds, 18)

    def test_expanded_net_gives_the_old_outputs_on_old_kind_records(self):
        for k_old, k_new in ((13, 18), (13, 21), (18, 21), (13, 22), (18, 22), (21, 22)):
            with self.subTest(k_old=k_old, k_new=k_new):
                self._expanded(k_old, k_new)

    def _expanded(self, k_old, k_new):
        old = schema_of(12 + k_old - 13, 40 + extra_opt(k_old), k_old)
        new = schema_of(12 + k_new - 13, 40 + extra_opt(k_new), k_new)
        torch.manual_seed(0)
        cfg = Config(d=16, heads=2, ff=32, pool="mean")
        net_old = Net(old, cfg).eval()
        net_new = Net(new, cfg).eval()
        net_new.load_state_dict(v3.expand_state(net_old.state_dict(), old, new))
        with tempfile.TemporaryDirectory() as tmp:
            a_old = synthetic(12, seed=3, schema=old)
            write_shard(Path(tmp) / "old", a_old, old, compress=False)
            a_new = {k: np.array(v) for k, v in a_old.items()}
            # An old-kind record of the new layout: the old columns, then zeros (the encoder writes 0 there).
            for key, w_old, w_new in (("glob", old.fg, new.fg), ("opt", old.fa, new.fa)):
                x = a_old[key]
                a_new[key] = np.concatenate([x, np.zeros(x.shape[:-1] + (w_new - w_old,), x.dtype)], axis=-1)
            write_shard(Path(tmp) / "new", a_new, new, compress=False)
            bo = data.make_batch(data.Shard(Path(tmp) / "old"), np.arange(12))
            bn = data.make_batch(data.Shard(Path(tmp) / "new"), np.arange(12))
        with torch.no_grad():
            oo, on = net_old(bo), net_new(bn)
        for k in ("win", "vp", "logits"):
            self.assertLess(float((oo[k] - on[k]).abs().max()), 1e-5, k)

    def test_an_old_shard_viewed_with_18_kinds_feeds_the_expanded_net(self):
        old = schema_of(12, 40, BASE_KINDS)
        new = schema_of(17, 40 + NK_COLS, 18)
        torch.manual_seed(1)
        cfg = Config(d=16, heads=2, ff=32, pool="mean")
        net_old = Net(old, cfg).eval()
        net_new = Net(new, cfg).eval()
        net_new.load_state_dict(v3.expand_state(net_old.state_dict(), old, new))
        with tempfile.TemporaryDirectory() as tmp:
            write_shard(Path(tmp) / "old", synthetic(10, seed=4, schema=old), old, compress=False)
            bo = data.make_batch(data.Shard(Path(tmp) / "old"), np.arange(10))
            data.set_target_kinds(18)
            try:
                self.assertEqual(data.target_schema(old).fa, new.fa)
                bn = data.make_batch(data.Shard(Path(tmp) / "old"), np.arange(10))
            finally:
                data.set_target_kinds(None)
        self.assertEqual((bn["glob"].shape[-1], bn["opt"].shape[-1]), (new.fg, new.fa))
        with torch.no_grad():
            oo, on = net_old(bo), net_new(bn)
        for k in ("win", "vp", "logits"):
            self.assertLess(float((oo[k] - on[k]).abs().max()), 1e-5, k)


    def test_a_21_kind_shard_viewed_with_22_kinds_is_a_zero_fill(self):
        old = schema_of(12 + 8, 40 + extra_opt(21), 21)
        with tempfile.TemporaryDirectory() as tmp:
            a = synthetic(6, seed=5, schema=old)
            write_shard(Path(tmp) / "old", a, old, compress=False)
            bo = data.make_batch(data.Shard(Path(tmp) / "old"), np.arange(6))
            data.set_target_kinds(22)
            try:
                t = data.target_schema(old)
                self.assertEqual((t.kinds, t.fg, t.fa), (22, old.fg + 1, old.fa + TS_COLS))
                bn = data.make_batch(data.Shard(Path(tmp) / "old"), np.arange(6))
            finally:
                data.set_target_kinds(None)
        self.assertTrue(torch.equal(bn["opt"][..., : old.fa], bo["opt"]))
        self.assertEqual(float(bn["opt"][..., old.fa :].abs().sum()), 0.0)


if __name__ == "__main__":
    unittest.main()
