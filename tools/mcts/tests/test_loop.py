"""The self-play loop's promotion rule (`selfplay_loop.decide`, docs/L8_2_RESUME.md) and the paired bench difference it reads."""

from __future__ import annotations

import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

import selfplay_loop as loop  # noqa: E402


class Decide(unittest.TestCase):
    def test_the_sprt_decides_when_it_can(self) -> None:
        worse = {"pairs": 384, "delta_win_share": -0.2}
        better = {"pairs": 384, "delta_win_share": 0.2}
        self.assertEqual(loop.decide("H1", worse), "promoted")
        self.assertEqual(loop.decide("H0", better), "rejected")

    def test_an_undecided_gate_is_settled_by_the_paired_bench(self) -> None:
        self.assertEqual(loop.decide("continue", {"pairs": 384, "delta_win_share": 0.01}), "undecided-bench-better")
        self.assertEqual(loop.decide("continue", {"pairs": 384, "delta_win_share": 0.0}), "undecided-bench-kept")
        self.assertEqual(loop.decide("continue", {"pairs": 384, "delta_win_share": -0.01}), "undecided-bench-kept")
        self.assertEqual(loop.decide("continue", {"pairs": 0}), "undecided-bench-kept")

    def test_paired_delta_pairs_by_seed_and_place(self) -> None:
        a = {(1, 0): (1.0, 10), (1, 1): (0.0, 7), (2, 0): (0.5, 9)}
        b = {(1, 0): (0.0, 8), (1, 1): (0.0, 7), (3, 0): (1.0, 10)}
        d = loop.paired_delta(a, b)
        self.assertEqual(d["pairs"], 2)
        self.assertAlmostEqual(d["delta_win_share"], 0.5)
        self.assertAlmostEqual(d["delta_vp"], 1.0)


if __name__ == "__main__":
    unittest.main()
