"""Checks for league_weights.py (run: python3 tools/mcts/diversity/test_league_weights.py; plain asserts, 1 thread, a few seconds)."""
import math, os, random, sys
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import league_weights as L

# 1. off = the old flat mean / SE, bit-identical
xs = [1.0, 0.0, 0.0, 0.5, 0.0, 1.0, 0.0]
k = len(xs); m = sum(xs) / k; se = math.sqrt(sum((x - m) ** 2 for x in xs) / (k - 1) / k)
assert L.weighted_mean_se(xs) == (k, m, se, float(k))
assert L.game_weights(10, 0) is None and L.game_weights(10, 0.0) is None
# 2. weights: newest 1, one half-life older 0.5; unit weights give the flat answer; effective n shrinks with a short half-life
w = L.game_weights(5, 2); assert w[-1] == 1.0 and abs(w[-3] - 0.5) < 1e-12
n1, m1, se1, ne1 = L.weighted_mean_se(xs, [1.0] * k); assert abs(m1 - m) < 1e-12 and abs(se1 - se) < 1e-12 and abs(ne1 - k) < 1e-9
_, _, _, ne2 = L.weighted_mean_se(xs, L.game_weights(k, 2)); assert ne2 < k
# 3. effective share of the newest 10 % of games rises with a shorter half-life
for H, lo in ((50000, 0.10), (10000, 0.30), (5000, 0.45)):
    ww = L.game_weights(100000, H); share = sum(ww[-10000:]) / sum(ww); assert share > lo, (H, share)
# 4. conditional-logit fit recovers known strengths from simulated tables, incl. a drifting opponent mix that fools the flat mean
rng = random.Random(7); true = {"weak": -0.5, "mid": 0.0, "strong": 0.4, "best": 0.6}; names = list(true)
games = []
for i in range(30000):
    mix = ["weak", "mid", "strong", "best"] if i < 15000 else ["strong", "best", "strong", "best"]   # late mix is strong
    t = [rng.choice(names) if rng.random() < 0.5 else rng.choice(mix) for _ in range(4)]
    e = [math.exp(true[n]) for n in t]; r = rng.random() * sum(e); acc = 0.0
    for p, x in enumerate(e):
        acc += x
        if r <= acc: break
    games.append((t, [1.0 if q == p else 0.0 for q in range(4)]))
fit = L.bt_fit(games); mu = sum(true.values()) / 4
for n in names: assert abs(fit[n]["strength"] - (true[n] - mu)) < 3 * fit[n]["se_strength"] + 0.03, (n, fit[n], true[n] - mu)
assert fit["best"]["win_prob"] > fit["strong"]["win_prob"] > fit["mid"]["win_prob"] > fit["weak"]["win_prob"]
assert all(0 < v["se"] < 0.02 for v in fit.values())
# 5. table log-likelihood: equal strengths = log(1/4)
assert abs(L.table_loglik(games[:50], {n: 1.0 for n in names}) - math.log(0.25)) < 1e-9
# 6. shrinkage: a net with few games is pulled toward the pool mean, its posterior SE is below the unshrunk one but its LCB stays below the point estimate
few = [(["new", "mid", "weak", "best"], [1.0, 0, 0, 0]) for _ in range(8)] + games[:6000]
raw, shr = L.bt_fit(few), L.bt_fit(few, prior_sd=0.25)
assert abs(shr["new"]["strength"]) < abs(raw["new"]["strength"]) and shr["new"]["se_strength"] < raw["new"]["se_strength"]
assert shr["new"]["lcb_win_prob"] < shr["new"]["win_prob"] and shr["new"]["lcb_strength"] < shr["new"]["strength"]
# 7. rating switch: default opponent-fit, file or env flips it to flat
import tempfile
d = tempfile.mkdtemp(); os.environ.pop("NETPOOL_RATING", None); assert L.default_rating(d) == "opponent-fit"
open(d + "/netpool-rating.txt", "w").write("flat\n"); assert L.default_rating(d) == "flat"
os.environ["NETPOOL_RATING"] = "opponent-fit"; assert L.default_rating(d) == "opponent-fit"
print("league_weights tests ok")
