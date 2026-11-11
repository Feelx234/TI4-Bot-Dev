"""Tests of the MCTS trainer: `VENV/bin/python -m unittest discover -s tools/mcts/tests` from the repository root.

A real shard written by `mcts_shards` is used when `TI4_MCTS_SHARD` names one; everything else runs on synthetic shards.
"""

from __future__ import annotations

import os
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

import numpy as np  # noqa: E402
import torch  # noqa: E402

from ti4mcts import data, export, reference, synth  # noqa: E402
from ti4mcts.model import Config, Net, losses, parameter_count  # noqa: E402
from ti4mcts.schema import Schema  # noqa: E402

torch.set_num_threads(2)


class Tmp(unittest.TestCase):
    def setUp(self):
        self._tmp = tempfile.TemporaryDirectory()
        self.tmp = Path(self._tmp.name)

    def tearDown(self):
        self._tmp.cleanup()


class SchemaAndData(Tmp):
    def test_gzip_and_plain_shards_give_the_same_batches(self):
        synth.write_synthetic(self.tmp / "gz", 300, seed=1, compress=True)
        synth.write_synthetic(self.tmp / "plain", 300, seed=1, compress=False)
        a, b = data.Shard(self.tmp / "gz"), data.Shard(self.tmp / "plain")
        rows = np.arange(0, 300, 7)
        ba, bb = data.make_batch(a, rows), data.make_batch(b, rows)
        for k in ba:
            self.assertTrue(torch.equal(ba[k], bb[k]), k)

    def test_batch_shapes_and_option_padding(self):
        s = data.Shard(synth.write_synthetic(self.tmp / "s", 200, seed=2))
        b = data.make_batch(s, np.arange(16))
        sc = s.schema
        self.assertEqual(tuple(b["sys"].shape), (16, sc.max_sys, sc.fs))
        self.assertEqual(tuple(b["adj"].shape), (16, sc.max_sys, sc.max_sys))
        self.assertTrue(torch.equal(b["adj"], b["adj"].transpose(1, 2)))
        ks = (np.asarray(s.a["opt_off"])[1:17] - np.asarray(s.a["opt_off"])[:16])
        self.assertEqual(b["opt"].shape[1], ks.max())
        self.assertEqual(b["opt_valid"].sum(dim=1).tolist(), ks.tolist())
        # Padding is never allowed.
        self.assertFalse((b["opt_mask"] & ~b["opt_valid"]).any())

    def test_held_out_games_are_disjoint(self):
        s = data.Shard(synth.write_synthetic(self.tmp / "s", 1000, seed=3))
        split = data.split_by_game([s], held_share=0.2, seed=0)
        keys = s.game_keys()
        train = set(keys[split.train[0][1]].tolist())
        held = set(keys[split.held[0][1]].tolist())
        self.assertTrue(held)
        self.assertFalse(train & held)
        self.assertEqual(len(split.train[0][1]) + len(split.held[0][1]), 1000)

    def test_a_wrong_feature_version_is_refused(self):
        d = synth.default_schema().to_dict()
        d["feature_version"] = 99
        with self.assertRaises(ValueError):
            Schema.from_dict(d).check()

    def test_a_real_shard_loads_when_given(self):
        root = os.environ.get("TI4_MCTS_SHARD")
        if not root:
            self.skipTest("TI4_MCTS_SHARD not set")
        s = data.Shard(root)
        b = data.make_batch(s, np.arange(min(64, len(s))))
        self.assertEqual(s.schema.fs, len(s.schema.names["sys"]))
        # Every record with a target has it on an allowed option, and the features are finite.
        has = b["has_pi"]
        self.assertTrue(((b["pi"] > 0) <= (b["opt_valid"] & b["opt_mask"])).all())
        self.assertTrue(torch.isfinite(b["sys"]).all() and torch.isfinite(b["opt"]).all())
        self.assertTrue(has.any())
        z = b["z"].sum(dim=1)
        self.assertTrue(torch.allclose(z, torch.ones_like(z), atol=1e-2))


class Model(Tmp):
    def test_forward_shapes_and_size(self):
        s = data.Shard(synth.write_synthetic(self.tmp / "s", 64, seed=4))
        net = Net(s.schema)
        out = net(data.make_batch(s, np.arange(8)))
        self.assertEqual(tuple(out["win"].shape), (8, 4))
        self.assertEqual(out["logits"].shape[0], 8)
        n = parameter_count(net)
        self.assertTrue(100_000 < n < 400_000, n)

    def test_padding_and_masked_slots_do_not_change_the_outputs(self):
        s = data.Shard(synth.write_synthetic(self.tmp / "s", 64, seed=5))
        net = Net(s.schema).eval()
        b = data.make_batch(s, np.arange(6))
        with torch.no_grad():
            out = net(b)
            # Garbage in the empty system slots and in the padded options changes nothing that is read.
            b2 = {k: v.clone() for k, v in b.items()}
            b2["sys"][~b2["sys_mask"]] = 7.0
            b2["opt"][~b2["opt_valid"]] = 3.0
            out2 = net(b2)
        self.assertTrue(torch.allclose(out["win"], out2["win"], atol=1e-5))
        v = b["opt_valid"]
        self.assertTrue(torch.allclose(out["logits"][v], out2["logits"][v], atol=1e-5))

    def test_imitation_learns_the_planted_teacher(self):
        root = synth.write_synthetic(self.tmp / "s", 6000, seed=6)
        s = data.Shard(root)
        torch.manual_seed(0)
        net = Net(s.schema, Config(d=32, ff=64, sys_blocks=1))
        opt = torch.optim.AdamW(net.parameters(), lr=2e-3)
        rng = np.random.default_rng(0)
        split = data.split_by_game([s], held_share=0.1, seed=0)
        first = None
        for epoch in range(3):
            for b in data.batches([s], split.train, 128, rng):
                l = losses(net(b), b)
                opt.zero_grad()
                l.total.backward()
                opt.step()
                first = first if first is not None else float(l.total.detach())
        net.eval()
        agree, n = 0.0, 0
        with torch.no_grad():
            for b in data.batches([s], split.held, 256):
                l = losses(net(b), b)
                agree += l.agree * l.agree_n
                n += l.agree_n
        from ti4mcts.train import chance_agreement

        chance = chance_agreement([s], split.held)
        self.assertGreater(agree / n, chance + 0.2, f"held-out agreement {agree / n:.3f} vs chance {chance:.3f}")


class Stream(Tmp):
    def test_streaming_trains_splits_by_shard_and_weights_the_values(self):
        from ti4mcts import stream

        for i in range(6):
            synth.write_synthetic(self.tmp / "d" / f"g{i:03d}", 400, seed=20 + i)
        shards = stream.find_shards([self.tmp / "d"])
        train, held = stream.split_shards(shards, held_every=3, held_max=1)
        self.assertEqual(len(held), 1)
        self.assertNotIn(held[0], train)
        s = stream.load(shards[0], per_game=2.0)
        keys = s.game_keys()
        for k in np.unique(keys)[:5]:
            w = s.w_value[keys == k]
            self.assertAlmostEqual(float(w.sum()), min(2.0, float((keys == k).sum())), places=4)
        kw = stream.kind_weights(s)
        self.assertTrue(((kw >= 0.5) & (kw <= 3.0)).all())
        r = stream.train_stream([str(self.tmp / "d")], self.tmp / "run", epochs=1, batch=64, pool=2, held_every=3, held_max=1,
                                cfg=Config(d=16, heads=2, ff=32, sys_blocks=1), fixtures=10, log=lambda *_: None)
        h = r["history"][-1]["held"]
        self.assertGreater(h["records"], 0)
        self.assertIn("value_ce_faction_prior", h)
        self.assertTrue((self.tmp / "run" / "weights.t4w").exists())


class SelfPlay(Tmp):
    def test_a_generation_trains_on_the_window_with_the_imitation_mix(self):
        from ti4mcts import selfplay_train

        s0 = data.Shard(synth.write_synthetic(self.tmp / "gen1" / "s000", 300, seed=40))
        for i in range(1, 3):
            synth.write_synthetic(self.tmp / "gen1" / f"s{i:03d}", 300, seed=40 + i)
        # A self-play shard carries the outcome as `zo` (here: the synthetic z).
        for d in (self.tmp / "gen1").iterdir():
            np.save(d / "zo.npy", np.asarray(data.read_array(d / "z"), dtype=np.float16))
        for i in range(6):
            synth.write_synthetic(self.tmp / "imit" / f"g{i:03d}", 300, seed=60 + i)
        net = Net(s0.schema, Config(d=16, heads=2, ff=32, sys_blocks=1))
        export.write_weights(net, self.tmp / "init.t4w")
        r = selfplay_train.train_generation(self.tmp / "init.t4w", [self.tmp / "gen1"], [self.tmp / "imit"], self.tmp / "net", samples=900, ratio=2.0,
                                            imit_frac=0.25, batch=64, pool=2, log=lambda *_: None)
        self.assertTrue((self.tmp / "net" / "weights.t4w").exists())
        self.assertEqual(len(r["held_selfplay"]), 1)
        self.assertEqual(r["new_records"], 600)
        self.assertGreater(r["selfplay_samples"], 0)
        self.assertGreater(r["imitation_samples"], 0)
        for k in ("policy_ce_vs_search", "value_ce_vs_td", "value_ce_vs_outcome", "imitation_top1"):
            self.assertIn(k, r["after"])
        self.assertEqual(r["after"]["selfplay_records"], 300)
        # The trained net loads back with the shards' schema.
        export.load_net(self.tmp / "net" / "weights.t4w", s0.schema)

    def test_the_imitation_share_by_kind_takes_only_the_keep_kinds_when_the_search_share_is_zero(self):
        from ti4mcts import selfplay_train

        s0 = data.Shard(synth.write_synthetic(self.tmp / "gen1" / "s000", 300, seed=40))
        synth.write_synthetic(self.tmp / "gen1" / "s001", 300, seed=41)
        # 12 imitation shards: the held-out split (every 20th, from index 10) holds one.
        for i in range(12):
            synth.write_synthetic(self.tmp / "imit" / f"g{i:03d}", 150, seed=60 + i)
        net = Net(s0.schema, Config(d=16, heads=2, ff=32, sys_blocks=1))
        export.write_weights(net, self.tmp / "init.t4w")
        r = selfplay_train.train_generation(self.tmp / "init.t4w", [self.tmp / "gen1"], [self.tmp / "imit"], self.tmp / "net", samples=600, ratio=2.0,
                                            batch=64, pool=2, log=lambda *_: None, imit_search_frac=0.0, imit_keep_frac=0.2,
                                            im_held_records=0, im_held_shards=1)
        self.assertEqual(r["imit_by_kind"], {"search_frac": 0.0, "keep_frac": 0.2, "keep_kinds": ["move", "closing"]})
        keep = sum(1 for k in data.Shard(self.tmp / "imit" / "g000").meta("tree_kind") if k in (2, 4))
        self.assertGreater(keep, 0)
        self.assertGreater(r["imitation_samples"], 0)
        self.assertGreater(r["after"]["imitation_records"], 0)
        # The held-out imitation shard is scored whole, per kind; the two groups partition it.
        by = r["after"]["imitation_top1_by_kind"]
        self.assertEqual(sum(v["n"] for v in by.values()), r["after"]["imitation_records"])
        self.assertIsNotNone(r["after"]["imitation_top1_keep_kinds"])
        self.assertIsNotNone(r["after"]["imitation_top1_search_kinds"])


class Export(Tmp):
    def test_the_weights_round_trip_and_the_numpy_reference_matches(self):
        s = data.Shard(synth.write_synthetic(self.tmp / "s", 80, seed=7))
        torch.manual_seed(1)
        net = Net(s.schema).eval()
        # Not the zero init of the biases: give every parameter a value.
        with torch.no_grad():
            for p in net.parameters():
                p.add_(torch.randn_like(p) * 0.05)
        export.write_weights(net, self.tmp / "w.t4w")
        header, w = export.read_weights(self.tmp / "w.t4w")
        self.assertEqual(set(w), set(net.state_dict()))
        back = export.load_net(self.tmp / "w.t4w", s.schema)
        b = data.make_batch(s, np.arange(12))
        with torch.no_grad():
            o1, o2 = net(b), back(b)
        for k in ("win", "vp", "logits"):
            self.assertTrue(torch.equal(o1[k], o2[k]), k)
        for i in range(12):
            ref = reference.forward(header, w, reference.record(s, i))
            k = int(b["opt_valid"][i].sum())
            np.testing.assert_allclose(ref["win"], o1["win"][i].numpy(), atol=1e-4, rtol=0)
            np.testing.assert_allclose(ref["vp"], o1["vp"][i].numpy(), atol=1e-4, rtol=0)
            np.testing.assert_allclose(ref["logits"], o1["logits"][i, :k].numpy(), atol=1e-4, rtol=0)

    def test_both_readouts_match_the_reference_on_edge_records(self):
        """`pool` mean and attn: PyTorch = the NumPy reference on records cut down to one system, no objective, empty seats."""
        sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
        from make_tiny_fixture import edge_cases

        a = edge_cases(synth.synthetic(16, seed=21))
        synth.write_shard(self.tmp / "e", a, synth.default_schema(), compress=False)
        s = data.Shard(self.tmp / "e")
        b = data.make_batch(s, np.arange(16))
        for pool in ("mean", "attn"):
            torch.manual_seed(2)
            net = Net(s.schema, Config(d=24, heads=3, ff=32, pool=pool, pool_queries=2)).eval()
            with torch.no_grad():
                for p in net.parameters():
                    p.add_(torch.randn_like(p) * 0.1)
                o = net(b)
            export.write_weights(net, self.tmp / f"{pool}.t4w")
            raw = (self.tmp / f"{pool}.t4w").read_bytes()
            self.assertEqual(int.from_bytes(raw[4:8], "little"), 2 if pool == "attn" else 1)
            header, w = export.read_weights(self.tmp / f"{pool}.t4w")
            self.assertEqual(any(k.startswith("pool_") for k in w), pool == "attn")
            for i in range(16):
                ref = reference.forward(header, w, reference.record(s, i))
                k = int(b["opt_valid"][i].sum())
                np.testing.assert_allclose(ref["win"], o["win"][i].numpy(), atol=1e-4, rtol=0)
                np.testing.assert_allclose(ref["vp"], o["vp"][i].numpy(), atol=1e-4, rtol=0)
                np.testing.assert_allclose(ref["logits"], o["logits"][i, :k].numpy(), atol=1e-4, rtol=0)

    def test_a_config_without_pool_is_a_mean_net(self):
        """Weights written before the `pool` field (format 1, run-v1/v2) load as the mean readout."""
        self.assertEqual(Config().pool, "attn")
        self.assertEqual(Config.from_dict({"d": 16, "heads": 2}).pool, "mean")
        s = data.Shard(synth.write_synthetic(self.tmp / "s", 40, seed=9))
        net = Net(s.schema, Config(d=16, heads=2, ff=32, pool="mean"))
        export.write_weights(net, self.tmp / "m.t4w")
        raw = bytearray((self.tmp / "m.t4w").read_bytes())
        n = int.from_bytes(raw[8:12], "little")
        import json as _json

        head = _json.loads(raw[12:12 + n].decode())
        del head["config"]["pool"], head["config"]["pool_queries"]
        text = _json.dumps(head).encode()
        text += b" " * (n - len(text))
        (self.tmp / "old.t4w").write_bytes(bytes(raw[:12]) + text + bytes(raw[12 + n:]))
        back = export.load_net(self.tmp / "old.t4w", s.schema)
        self.assertEqual(back.cfg.pool, "mean")
        b = data.make_batch(s, np.arange(8))
        with torch.no_grad():
            self.assertTrue(torch.equal(net.eval()(b)["win"], back(b)["win"]))

    def test_the_fixtures_reproduce_their_outputs(self):
        s = data.Shard(synth.write_synthetic(self.tmp / "s", 120, seed=8))
        net = Net(s.schema).eval()
        m = export.write_fixtures(net, s, self.tmp / "fx", n=50)
        self.assertEqual(m["records"], 50)
        inputs = data.Shard(self.tmp / "fx" / "inputs")
        self.assertTrue((self.tmp / "fx" / "inputs" / "sys.npy").exists(), "plain .npy inputs for Rust")
        header, w = export.read_weights(self.tmp / "fx" / "weights.t4w")
        win = np.load(self.tmp / "fx" / "out_win.npy")
        logits = np.load(self.tmp / "fx" / "out_logits.npy")
        off = np.asarray(inputs.a["opt_off"])
        self.assertEqual(logits.shape[0], int(off[-1]))
        for i in range(0, 50, 7):
            ref = reference.forward(header, w, reference.record(inputs, i))
            np.testing.assert_allclose(ref["win"], win[i], atol=1e-4, rtol=0)
            np.testing.assert_allclose(ref["logits"], logits[off[i]:off[i + 1]], atol=1e-4, rtol=0)


if __name__ == "__main__":
    unittest.main()
