"""The self-play loop's promotion rule (`selfplay_loop.decide`), the paired bench difference and the Plackett-Luce ladder (lane selfplay-3)."""

from __future__ import annotations

import random
import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

import selfplay_loop as loop  # noqa: E402
from ti4mcts import ladder as pl  # noqa: E402


class Decide(unittest.TestCase):
    def test_the_sprt_decides_when_it_can(self) -> None:
        worse = {"candidate": -50.0, "best": 50.0}
        better = {"candidate": 50.0, "best": -50.0}
        self.assertEqual(loop.decide("H1", worse), "promoted")
        self.assertEqual(loop.decide("H0", better), "rejected")

    def test_an_undecided_gate_is_settled_by_the_ladder(self) -> None:
        self.assertEqual(loop.decide("continue", {"candidate": 101.0, "best": 100.0}), "undecided-ladder-better")
        self.assertEqual(loop.decide("continue", {"candidate": 100.0, "best": 100.0}), "undecided-ladder-kept")
        self.assertEqual(loop.decide("continue", {"candidate": 90.0, "best": 100.0}), "undecided-ladder-kept")
        self.assertEqual(loop.decide("continue", {"candidate": None, "best": 100.0}), "undecided-ladder-kept")

    def test_paired_delta_pairs_by_seed_and_place(self) -> None:
        a = {(1, 0): (1.0, 10), (1, 1): (0.0, 7), (2, 0): (0.5, 9)}
        b = {(1, 0): (0.0, 8), (1, 1): (0.0, 7), (3, 0): (1.0, 10)}
        d = loop.paired_delta(a, b)
        self.assertEqual(d["pairs"], 2)
        self.assertAlmostEqual(d["delta_win_share"], 0.5)
        self.assertAlmostEqual(d["delta_vp"], 1.0)


class Ladder(unittest.TestCase):
    def test_stages_put_the_winner_first_and_tie_equal_points(self) -> None:
        g = pl.Game(["a", "b", "c", "d"], [0, 1, 0, 0], [7, 10, 7, 5])
        self.assertEqual(pl.stages(g), [[1], [0, 2], [3]])

    def test_the_fit_recovers_known_strengths(self) -> None:
        true = {"rule": 0.0, "g0": 150.0, "g1": 250.0}
        rng = random.Random(3)
        games = []
        for _ in range(3000):
            ps = [rng.choice(list(true)) for _ in range(4)]
            w = [10 ** (true[p] / 400) for p in ps]
            left, order = list(range(4)), []
            while left:
                r = rng.random() * sum(w[i] for i in left)
                for i in left:
                    r -= w[i]
                    if r <= 0:
                        order.append(i)
                        left.remove(i)
                        break
            vp = [0.0] * 4
            for rank, i in enumerate(order):
                vp[i] = 10.0 - rank
            z = [1.0 if i == order[0] else 0.0 for i in range(4)]
            games.append(pl.Game(ps, z, vp))
        rep = pl.ladder(games, boot=20)
        for n, t in true.items():
            v = rep["players"][n]
            self.assertAlmostEqual(v["rating"], t, delta=30.0, msg=n)
            self.assertLessEqual(v["ci95"][0], v["rating"] + 1e-9)
        self.assertEqual(rep["players"]["rule"]["rating"], 0.0)

    def test_two_seats_of_one_player_and_an_unbeaten_player_stay_finite(self) -> None:
        games = [pl.Game(["x", "x", "rule", "rule"], [1, 0, 0, 0], [10, 9, 6, 5]) for _ in range(20)]
        r = pl.fit(games)
        self.assertGreater(r["x"], 200.0)
        self.assertLess(r["x"], 3000.0)


if __name__ == "__main__":
    unittest.main()
