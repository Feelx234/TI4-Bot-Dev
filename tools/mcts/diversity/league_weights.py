"""Optional league ratings for the net pool (docs/MCTS_LEAGUE_RATING.md): an opponent-conditioned fit (primary) and recency weighting (secondary). Pure functions, no I/O.

Default everywhere is OFF: rating "flat" / halflife_games 0 = the old per-seat-game mean and SE, bit-identical. Time is the position of the game in results.jsonl
(generation order; result lines carry no time stamp), counted in pool games: the newest game has age 0, a game H pool games older has weight 0.5."""
import math


def game_weights(n_games, halflife_games):
    """Weight of each of n_games in file order (oldest first); None when off (halflife_games <= 0)."""
    if not halflife_games or halflife_games <= 0: return None
    return [0.5 ** ((n_games - 1 - i) / halflife_games) for i in range(n_games)]


def weighted_mean_se(xs, ws=None):
    """(n_seat_games, mean, SE, n_eff). ws None: exactly the old flat mean and SE (n_eff = n). Weighted: SE = sqrt(weighted variance / n_eff), n_eff = (sum w)^2 / sum w^2."""
    k = len(xs)
    if ws is None:
        m = sum(xs) / k if k else float("nan")
        se = math.sqrt(sum((x - m) ** 2 for x in xs) / (k - 1) / k) if k > 1 else float("nan")
        return k, m, se, float(k)
    sw = sum(ws)
    if not k or sw <= 0: return k, float("nan"), float("nan"), 0.0
    m = sum(w * x for w, x in zip(ws, xs)) / sw
    neff = sw * sw / sum(w * w for w in ws)
    if neff <= 1.0 + 1e-9: return k, m, float("nan"), neff
    var = sum(w * (x - m) ** 2 for w, x in zip(ws, xs)) / sw * neff / (neff - 1)
    return k, m, math.sqrt(var / neff), neff


def _solve(A, B):
    """Solve A X = B (A n x n, B n x m) by Gauss-Jordan with partial pivoting; returns X."""
    n = len(A); M = [list(A[i]) + list(B[i]) for i in range(n)]
    for c in range(n):
        p = max(range(c, n), key=lambda r: abs(M[r][c])); M[c], M[p] = M[p], M[c]
        d = M[c][c]; M[c] = [x / d for x in M[c]]
        for r in range(n):
            if r != c and M[r][c]:
                f = M[r][c]; M[r] = [x - f * y for x, y in zip(M[r], M[c])]
    return [row[n:] for row in M]


def _info(gi, s, k):
    """Gradient and information (negative Hessian) of the conditional-logit log-likelihood at s."""
    g = [0.0] * k; H = [[0.0] * k for _ in range(k)]
    for ids, z, w in gi:
        e = [math.exp(s[i]) for i in ids]; tot = sum(e); P = [x / tot for x in e]; Z = sum(z)
        for p, i in enumerate(ids):
            g[i] += w * (z[p] - P[p] * Z)
            for q, j in enumerate(ids): H[i][j] += w * Z * ((P[p] if p == q else 0.0) - P[p] * P[q])
    return g, H


def bt_fit(games, ws=None, iters=15, ridge=1e-3, reference=None, prior_sd=None, prior_mean=0.0):
    """Opponent-conditioned rating: a conditional logit (Bradley-Terry / Plackett-Luce winner model) over whole four-seat tables.
    games: list of (types, z), z = win share per seat (1 winner, ties split). P(seat p wins) = exp(s[types[p]]) / sum_q exp(s[types[q]]), s per NET (a net seated
    twice counts per seat). Maximum likelihood of sum z_p log P_p by Newton (optional per-game weights), strengths centred to mean 0 (a tiny ridge keeps the
    information matrix regular). `reference`: dict net -> weight of the opponents' mix (default: every fitted net equally); a net's `win_prob` is its share at a
    table of itself + 3 opponents of that mix (opponent strength = the weighted mean of exp(s)), so it is comparable with the 25 % parity of the flat estimate.
    `prior_sd` (default None = the tiny numerical ridge, the unshrunk fit): a Gaussian prior N(0, prior_sd^2) on every strength (ridge = 1/prior_sd^2), i.e. shrinkage
    toward the pool mean; se_strength is then the posterior SE, so a net with few games gets a modest strength and a wide SE.
    -> dict net -> {"lcb_strength" (strength - se_strength), "lcb_win_prob" (win_prob - se), "strength", "se_strength" (SE of s - mean s from the inverse information), "win_prob", "se" (delta method f (1-f) se_strength), "seat_games"}."""
    if prior_sd: ridge = 1.0 / (prior_sd * prior_sd)
    names = sorted({n for t, _ in games for n in t}); idx = {n: i for i, n in enumerate(names)}; k = len(names)
    cnt = {n: 0 for n in names}
    for t, _ in games:
        for n in t: cnt[n] += 1
    ws = ws or [1.0] * len(games); s = [0.0] * k
    gi = [([idx[n] for n in t], z, w) for (t, z), w in zip(games, ws)]
    for it in range(iters):
        g, H = _info(gi, s, k)
        for i in range(k): g[i] -= ridge * (s[i] - prior_mean); H[i][i] += ridge
        step = [r[0] for r in _solve(H, [[x] for x in g])]
        s = [a + max(-1.5, min(1.5, b)) for a, b in zip(s, step)]
        mu = sum(s) / k; s = [x - mu for x in s]
        if max(abs(b) for b in step) < 1e-7: break
    _, H = _info(gi, s, k)
    for i in range(k): H[i][i] += ridge
    cov = _solve(H, [[1.0 if i == j else 0.0 for j in range(k)] for i in range(k)])
    allm = sum(sum(r) for r in cov) / (k * k)
    if reference: rw = {n: reference.get(n, 0.0) for n in names}; tw = sum(rw.values()) or 1.0; opp = sum(rw[n] * math.exp(s[idx[n]]) for n in names) / tw
    else: opp = sum(math.exp(x) for x in s) / k
    out = {}
    for n in names:
        i = idx[n]; v = cov[i][i] - 2 * sum(cov[i]) / k + allm; se_s = math.sqrt(max(v, 0.0))
        f = math.exp(s[i]) / (math.exp(s[i]) + 3 * opp)
        out[n] = {"lcb_strength": s[i] - se_s, "lcb_win_prob": f - f * (1 - f) * se_s, "strength": s[i], "se_strength": se_s, "win_prob": f, "se": f * (1 - f) * se_s, "seat_games": cnt[n]}
    return out


def table_loglik(games, p_of_net):
    """Mean over games of sum_p z_p log P_p, P_p = p_of_net[net] normalised over the four seats (a net without a value gets the mean value). Held-out score of an estimator."""
    fb = sum(p_of_net.values()) / len(p_of_net); tot = 0.0
    for t, z in games:
        v = [p_of_net.get(n, fb) for n in t]; s = sum(v); tot += sum(zz * math.log(x / s) for zz, x in zip(z, v) if zz)
    return tot / len(games)


DEFAULT_RATING = "opponent-fit"; DEFAULT_PRIOR_SD = 0.25   # user decision 2026-11-24: live rating = opponent fit with shrinkage, no recency


def default_rating(nets_dir):
    """Rating used when no flag is given: env NETPOOL_RATING, else the one-word file `<nets_dir>/netpool-rating.txt` (rollback switch: write `flat` into it), else DEFAULT_RATING."""
    import os
    v = os.environ.get("NETPOOL_RATING")
    if not v:
        try: v = open(os.path.join(nets_dir, "netpool-rating.txt")).read().strip()
        except OSError: v = ""
    return v if v in ("flat", "opponent-fit") else DEFAULT_RATING
