"""The Plackett-Luce rating ladder (plan docs/MCTS_BOT_PLAN.md 4.3; lane selfplay-3).

Every 4-player game is a ranking of its seats: the winner first, then by victory points (more is better); seats with equal points
(other than the winner) tie. A seat is an instance of a *player* (a net generation, `rule`); one player may hold several seats of one
game (the gate's 2 vs 2), which the model allows (each seat is its own draw).

Model: player i has a strength g_i > 0; a ranking is drawn stage by stage, at each stage the next seat is taken from those left with
probability g_i / sum(g left). Ties (Breslow): a group T taken together at one stage has likelihood prod_{i in T} g_i / (sum left)^|T|.
Fit by Hunter's MM algorithm (2004): g_i <- W_i / sum over the stages where i is still in play of |T_stage| / sum(g left at the stage), W_i
the number of stages i is taken at. A weak prior (one virtual tie game of every player against the anchor, `prior` stages each way)
keeps players who never lost (or never won) finite.

Ratings are on the Elo scale: 400 log10(g_i / g_anchor), so the anchor (`rule`, the rule bot) is 0. A rating difference d means: in a
two-player comparison the higher one is ranked first with probability 1 / (1 + 10^(-d/400)); at a 4-player table a player 200 points
above three equal others is ranked first with probability 3.16 / (3.16 + 3) = 51 % (equal: 25 %).

Intervals: a bootstrap over games (resample the games with replacement, refit; 2.5 / 97.5 percentiles).
"""

from __future__ import annotations

import math
from dataclasses import dataclass

import numpy as np


@dataclass
class Game:
    players: list[str]  # per seat
    z: list[float]      # per seat: 1 for the winner (a capped game: the leaders share it)
    vp: list[float]     # per seat


def stages(g: Game) -> list[list[int]]:
    """The ranking of a game as tie groups of seat indexes, best first."""
    key = [(-float(g.z[i] > 0), -float(g.vp[i])) for i in range(len(g.players))]
    order = sorted(range(len(g.players)), key=lambda i: key[i])
    out: list[list[int]] = []
    for i in order:
        if out and key[out[-1][0]] == key[i]:
            out[-1].append(i)
        else:
            out.append([i])
    return out


def fit(games: list[Game], anchor: str = "rule", prior: float = 1.0, iters: int = 1000, tol: float = 1e-9, names: list[str] | None = None) -> dict[str, float]:
    """MM fit; returns Elo-scale ratings with the anchor at 0."""
    names = sorted({p for g in games for p in g.players} | set(names or []) | {anchor})
    idx = {n: i for i, n in enumerate(names)}
    a = idx[anchor]
    taken_id, taken_st, left_id, left_st, n_taken = [], [], [], [], []
    st = 0

    def add(taken: list[int], left: list[int]) -> None:
        nonlocal st
        taken_id.extend(taken)
        taken_st.extend([st] * len(taken))
        left_id.extend(left)
        left_st.extend([st] * len(left))
        n_taken.append(len(taken))
        st += 1

    for g in games:
        left = list(range(len(g.players)))
        for grp in stages(g):
            if len(left) <= 1:
                break
            add([idx[g.players[i]] for i in grp], [idx[g.players[i]] for i in left])
            left = [i for i in left if i not in grp]
    # The prior: per player, `prior` virtual pairs of stages against the anchor, one taken by each side.
    for n in names:
        if n != anchor:
            for _ in range(int(prior)):
                add([idx[n]], [idx[n], a])
                add([a], [idx[n], a])
    k = len(names)
    taken_id, left_id, left_st = np.array(taken_id, dtype=np.int64), np.array(left_id, dtype=np.int64), np.array(left_st, dtype=np.int64)
    n_taken = np.array(n_taken, dtype=np.float64)
    wins = np.bincount(taken_id, minlength=k).astype(np.float64)
    gam = np.ones(k)
    for _ in range(iters):
        tot = np.bincount(left_st, weights=gam[left_id], minlength=st)
        den = np.bincount(left_id, weights=(n_taken / tot)[left_st], minlength=k)
        new = np.where(den > 0, wins / np.maximum(den, 1e-300), gam)
        new = np.maximum(new, 1e-12)
        new /= new[a]
        done = np.max(np.abs(np.log(new) - np.log(gam))) < tol
        gam = new
        if done:
            break
    return {n: 400.0 * math.log10(gam[idx[n]]) for n in names}


def ladder(games: list[Game], anchor: str = "rule", boot: int = 200, seed: int = 0, prior: float = 1.0) -> dict:
    """Ratings with bootstrap 95 % intervals, and the games and seats per player."""
    names = sorted({p for g in games for p in g.players} | {anchor})
    point = fit(games, anchor, prior, names=names)
    rng = np.random.default_rng(seed)
    samples = {n: [] for n in names}
    for _ in range(boot if games else 0):
        pick = rng.integers(0, len(games), size=len(games))
        r = fit([games[i] for i in pick], anchor, prior, iters=200, tol=1e-7, names=names)
        for n in names:
            samples[n].append(r[n])
    seats = {n: 0 for n in names}
    wins = {n: 0.0 for n in names}
    ngames = {n: 0 for n in names}
    for g in games:
        for p, z in zip(g.players, g.z):
            seats[p] += 1
            wins[p] += float(z)
        for p in set(g.players):
            ngames[p] += 1
    out = {}
    for n in names:
        s = np.array(samples[n]) if samples[n] else np.array([point[n]])
        out[n] = {"rating": point[n], "ci95": [float(np.percentile(s, 2.5)), float(np.percentile(s, 97.5))], "sd": float(s.std()),
                  "games": ngames[n], "seats": seats[n], "win_share": wins[n] / seats[n] if seats[n] else None}
    return {"anchor": anchor, "games": len(games), "bootstrap": boot, "players": out}


def p_beats(da: float) -> float:
    """Two-player probability that a player rated `da` above another is ranked first."""
    return 1.0 / (1.0 + 10.0 ** (-da / 400.0))
