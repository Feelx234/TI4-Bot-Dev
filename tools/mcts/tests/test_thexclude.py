"""Exclusion of the recorded turn-horizon seats (docs/MCTS_TURNHORIZON_RECORD.md):
`VENV/bin/python -m unittest tools/mcts/tests/test_thexclude.py` from the repository root."""

from __future__ import annotations

import json
import os
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "diversity"))

import numpy as np  # noqa: E402

from ti4mcts import data, synth, thexclude  # noqa: E402


def planted(root: Path, n: int = 240) -> dict:
    """A synthetic shard of 3 games (seeds 100, 101, 102) with actors 0-3; option rows tagged by their record."""
    s = synth.default_schema()
    a = synth.synthetic(n, seed=3, schema=s)
    m = {name: i for i, name in enumerate(s.meta)}
    a["meta"][:, m["seed"]] = 100 + (np.arange(n) % 3)
    a["meta"][:, m["actor"]] = (np.arange(n) // 3) % 4
    a["meta"][:, m["decision"]] = np.arange(n)
    off = a["opt_off"].astype(np.int64)
    pi = np.zeros(len(a["pi"]), np.float32)
    for r in range(n):  # every option's pi = its record number: the cut keeps options with their record
        pi[off[r]:off[r + 1]] = r
    a["pi"] = pi.astype(a["pi"].dtype)
    synth.write_shard(root, a, s)
    return a


class Exclude(unittest.TestCase):
    def setUp(self):
        self._tmp = tempfile.TemporaryDirectory()
        self.tmp = Path(self._tmp.name)
        os.environ.pop("TI4_SD_EXCLUDE", None)

    def tearDown(self):
        os.environ.pop("TI4_SD_EXCLUDE", None)
        self._tmp.cleanup()

    def test_only_the_listed_seats_records_are_dropped(self):
        a = planted(self.tmp / "sh")
        full = data.Shard(self.tmp / "sh")
        self.assertEqual(len(full), 240)
        ex = self.tmp / "ex.txt"
        ex.write_text("# seed seat id\n101 2 dve-101\n102 0 dve-102  # comment\n999 1 other\n")
        os.environ["TI4_SD_EXCLUDE"] = str(ex)
        cut = data.Shard(self.tmp / "sh")
        seed, actor = cut.meta("seed"), cut.meta("actor")
        pairs = set(zip(seed.tolist(), actor.tolist()))
        self.assertNotIn((101, 2), pairs)
        self.assertNotIn((102, 0), pairs)
        # every other (seed, seat) stays complete, including the other seats of games 101 and 102
        m0 = a["meta"]
        si, ai = full.schema.meta_index("seed"), full.schema.meta_index("actor")
        want = [r for r in range(240) if (m0[r, si], m0[r, ai]) not in {(101, 2), (102, 0)}]
        self.assertEqual(cut.meta("decision").tolist(), want)
        self.assertEqual(cut.th_excluded, 240 - len(want))
        # options travel with their records, the offsets are consistent, batches build
        off = np.asarray(cut.a["opt_off"], dtype=np.int64)
        self.assertEqual(off[-1], len(cut.a["pi"]))
        for i, r in enumerate(want):
            self.assertTrue(np.all(np.asarray(cut.a["pi"][off[i]:off[i + 1]]) == r))
        b = data.make_batch(cut, np.arange(len(cut)))
        self.assertEqual(int(b["glob"].shape[0]), len(want))

    def test_no_env_or_no_match_keeps_everything(self):
        planted(self.tmp / "sh")
        self.assertEqual(len(data.Shard(self.tmp / "sh")), 240)
        ex = self.tmp / "ex.txt"
        ex.write_text("5 1 x\n")
        os.environ["TI4_SD_EXCLUDE"] = str(ex)
        s = data.Shard(self.tmp / "sh")
        self.assertEqual(len(s), 240)
        self.assertFalse(hasattr(s, "th_excluded"))

    def test_the_list_from_result_lines_takes_only_recorded_turn_horizon_seats(self):
        import th_exclude

        rows = [
            {"id": "dve-1", "seed": 1, "th_seat": 2, "th_recorded": True, "recorded_seats": [0, 2], "error": None},
            {"id": "dve-2", "seed": 2, "th_seat": 1, "recorded_seats": [0], "error": None},          # played before the switch
            {"id": "dve-3", "seed": 3, "th_seat": None, "error": None},
            {"id": "dve-4", "seed": 4, "th_seat": 3, "th_recorded": True, "recorded_seats": [3], "error": "boom"},
            {"id": "dvu-5", "seed": 5, "error": None},
        ]
        res = self.tmp / "res.jsonl"
        res.write_text("".join(json.dumps(r, separators=(",", ":")) + "\n" for r in rows))
        out = self.tmp / "ex.txt"
        th_exclude.main([str(res), "--out", str(out)])
        lines = [l for l in out.read_text().splitlines() if not l.startswith("#")]
        self.assertEqual(lines, ["1 2 dve-1"])
        self.assertEqual(thexclude.load(str(out)).tolist(), [1 * 8 + 2])

    def test_the_switch_changes_only_the_record_flag(self):
        import th_record_switch

        seat = "mcts:net=/x.t4w,sims=128/32,m=8,gumbel=0,lead=product,hgate=1,reach=1,fakeopp=1,fakeopp_horizon=turn,fakeopp_blend=0"
        t1 = {"id": "dve-1", "seed": 1, "seats": ["rule", seat, "mcts:net=/y"], "th_seat": 1, "th_record": False, "recorded": [False, False, True]}
        t2 = dict(t1, id="dve-2", seed=2)
        t3 = {"id": "dvu-3", "seed": 3, "seats": ["rule"]}
        tb = self.tmp / "t.jsonl"
        tb.write_text("".join(json.dumps(t) + "\n" for t in (t1, t2, t3)))
        (self.tmp / "r.jsonl").write_text(json.dumps({"id": "dve-2"}) + "\n")
        th_record_switch.main([str(tb), str(self.tmp / "o.jsonl"), "--done", str(self.tmp / "r.jsonl")])
        o = (self.tmp / "o.jsonl").read_text().splitlines()
        i = tb.read_text().splitlines()
        self.assertEqual(o[1:], i[1:])  # the played table and the other table: byte-identical
        u = json.loads(o[0])
        self.assertEqual(u["seats"][1], seat + ",fakeopp_record=1")
        self.assertEqual((u["th_record"], u["th_recorded"], u["recorded"]), (True, True, [False, True, True]))
        self.assertEqual({k: v for k, v in u.items() if k not in ("seats", "th_record", "th_recorded", "recorded")},
                         {k: v for k, v in t1.items() if k not in ("seats", "th_record", "recorded")})


if __name__ == "__main__":
    unittest.main()
