"""Feature version 3 on the trainer side: the warm start is exact, the groups cover the v3 columns, the masks zero the right columns."""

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
from ti4mcts.schema import Schema  # noqa: E402
from ti4mcts.synth import DEFAULT_DIMS, META, synthetic, write_shard  # noqa: E402


def schema_of(fs, fp, fo, fg, version):
    d = dict(DEFAULT_DIMS)
    d.update({"feature_version": version, "fs": fs, "fp": fp, "fo": fo, "fg": fg})
    d["meta"], d["names"] = META, {}
    return Schema.from_dict(d)


class WarmStart(unittest.TestCase):
    def test_expanded_net_gives_the_old_outputs_on_new_records(self):
        old = schema_of(20, 30, 10, 12, 2)
        new = schema_of(26, 37, 14, 15, 3)
        torch.manual_seed(0)
        cfg = Config(d=16, heads=2, ff=32, pool="mean")
        net_old = Net(old, cfg).eval()
        net_new = Net(new, cfg).eval()
        net_new.load_state_dict(v3.expand_state(net_old.state_dict(), old, new))
        with tempfile.TemporaryDirectory() as tmp:
            a_old = synthetic(12, seed=3, schema=old)
            write_shard(Path(tmp) / "old", a_old, old, compress=False)
            a_new = {k: np.array(v) for k, v in a_old.items()}
            rng = np.random.default_rng(1)
            # The same records with the old columns first and random values in the appended ones.
            for key, w_old, w_new in (("sys", old.fs, new.fs), ("seat", old.fp, new.fp), ("obj", old.fo, new.fo), ("glob", old.fg, new.fg)):
                x = a_old[key]
                extra = rng.normal(size=x.shape[:-1] + (w_new - w_old,)).astype(x.dtype)
                a_new[key] = np.concatenate([x, extra], axis=-1)
            write_shard(Path(tmp) / "new", a_new, new, compress=False)
            bo = data.make_batch(data.Shard(Path(tmp) / "old"), np.arange(12))
            bn = data.make_batch(data.Shard(Path(tmp) / "new"), np.arange(12))
        with torch.no_grad():
            oo, on = net_old(bo), net_new(bn)
        for k in ("win", "vp", "logits"):
            self.assertLess(float((oo[k] - on[k]).abs().max()), 1e-5, k)


class Groups(unittest.TestCase):
    def test_every_v3_name_is_in_exactly_one_group_and_masks_zero_them(self):
        # Names as the encoder writes them (a few of each kind are enough for the patterns).
        names = {
            "sys": ["present"] * 112 + ["p0_ln_ships", "p1_space_hits", "lanchester_space", "cannon_mine", "p2_movable", "serves_objective", "hops_mecatol",
                                         "best_planet_worth", "p3_production", "p1_capacity_free", "p2_supply_over", "pp_slots", "pp_hp_added"],
            "seat": ["x"] * 156 + ["ready_resources", "ln_trade_goods", "fleet_hits", "production_best", "agent_locked", "hero_spent", "planets_ready",
                                    "pp_best_slots", "pp_warfare_money_left", "supply_headroom", "tokens_total"],
            "obj": ["x"] * 18 + ["threshold", "bought", "gap_p0", "gap_le1_p3"],
            "glob": ["x"] * 23 + ["stage1_revealed", "seats_passed", "best_rival_vp", "vp_gap_to_best_rival", "warfare_mine", "warfare_spent"],
        }
        s = schema_of(len(names["sys"]), len(names["seat"]), len(names["obj"]), len(names["glob"]), 3)
        s = Schema.from_dict({**s.to_dict(), "names": names})
        cols = v3.v3_columns(s)
        self.assertEqual(cols["_unassigned"], [])
        self.assertEqual(sum(len(v) for v in cols.values()), 13 + 11 + 4 + 6)
        keep = v3.keep_masks(s, ["production_potential"])
        self.assertEqual(float(keep["sys"][112 + 11]), 0.0)
        self.assertEqual(float(keep["glob"][23 + 4]), 0.0)
        self.assertEqual(float(keep["sys"][112]), 1.0)
        self.assertEqual(float(v3.keep_masks(s, ["all"])["obj"][18:].sum()), 0.0)
        self.assertEqual(float(v3.keep_masks(s, ["all"])["obj"][:18].sum()), 18.0)


if __name__ == "__main__":
    unittest.main()
