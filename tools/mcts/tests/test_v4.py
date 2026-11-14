"""Feature version 4 on the trainer side (docs/MCTS_REACH_FEATURES.md): the v3 view of a v4 shard is its prefix, an old v3 shard is zero-filled
(presence flag 0) in a v4 net, the warm start from a v3 net is exact on v3 records."""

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
from ti4mcts.schema import VERSION_WIDTHS, Schema  # noqa: E402
from ti4mcts.synth import DEFAULT_DIMS, META, synthetic, write_shard  # noqa: E402


def schema_v(version):
    fs, fp, fo, fg = VERSION_WIDTHS[version]
    d = dict(DEFAULT_DIMS)
    d.update({"feature_version": version, "fs": fs, "fp": fp, "fo": fo, "fg": fg})
    d["meta"], d["names"] = META, {}
    return Schema.from_dict(d)


class Views(unittest.TestCase):
    def tearDown(self):
        data.set_target_version(None)

    def shards(self, tmp, n=8):
        s3, s4 = schema_v(3), schema_v(4)
        a4 = synthetic(n, seed=2, schema=s4)
        write_shard(Path(tmp) / "v4", a4, s4, compress=False)
        a3 = {k: np.array(v) for k, v in a4.items()}
        a3["seat"], a3["glob"] = a4["seat"][..., :s3.fp], a4["glob"][..., :s3.fg]
        write_shard(Path(tmp) / "v3", a3, s3, compress=False)
        return s3, s4

    def test_v3_view_of_a_v4_shard_is_the_v3_shard(self):
        with tempfile.TemporaryDirectory() as tmp:
            self.shards(tmp)
            rows = np.arange(8)
            self.assertEqual(data.make_batch(data.Shard(Path(tmp) / "v4"), rows)["seat"].shape[-1], 218)
            data.set_target_version(3)
            v = data.make_batch(data.Shard(Path(tmp) / "v4"), rows)
            w = data.make_batch(data.Shard(Path(tmp) / "v3"), rows)
            for k in ("sys", "seat", "obj", "glob"):
                self.assertTrue(torch.equal(v[k], w[k]), k)

    def test_old_v3_shard_is_zero_filled_in_a_v4_net(self):
        with tempfile.TemporaryDirectory() as tmp:
            self.shards(tmp)
            data.set_target_version(4)
            w = data.make_batch(data.Shard(Path(tmp) / "v3"), np.arange(8))
            self.assertEqual(w["seat"].shape[-1], 218)
            self.assertEqual(w["glob"].shape[-1], 32)
            self.assertTrue(bool((w["seat"][..., 205:] == 0).all()))
            self.assertTrue(bool((w["glob"][..., 31] == 0).all()), "reach_present = 0")
            v = data.make_batch(data.Shard(Path(tmp) / "v4"), np.arange(8))
            self.assertTrue(torch.equal(v["seat"][..., :205], w["seat"][..., :205]))

    def test_warm_start_from_v3_is_exact_on_v3_records_and_on_the_masked_view(self):
        s3, s4 = schema_v(3), schema_v(4)
        cfg = Config(d=16, heads=2, ff=32, pool="mean")
        torch.manual_seed(0)
        old = Net(s3, cfg).eval()
        new = Net(s4, cfg).eval()
        new.load_state_dict(v3.expand_state(old.state_dict(), s3, s4))
        with tempfile.TemporaryDirectory() as tmp:
            self.shards(tmp)
            b3 = data.make_batch(data.Shard(Path(tmp) / "v3"), np.arange(8))
            data.set_target_version(4)
            b4 = data.make_batch(data.Shard(Path(tmp) / "v3"), np.arange(8))
            b4r = data.make_batch(data.Shard(Path(tmp) / "v4"), np.arange(8))
        with torch.no_grad():
            o, n, nr = old(b3), new(b4), new(b4r)
        for k in ("win", "vp", "logits"):
            self.assertLess(float((o[k] - n[k]).abs().max()), 1e-5, k)
            # zero-initialised new weights: even real reach columns change nothing until trained
            self.assertLess(float((o[k] - nr[k]).abs().max()), 1e-5, k)


if __name__ == "__main__":
    unittest.main()
