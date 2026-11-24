# League rating: opponent-conditioned fit and recency weighting (branch core-mcts-league-recency-weighted-1, 2026-11-24)

Code: `tools/mcts/diversity/league_weights.py` (pure functions), wired into `netpool_tick.py` and `update_netpool.py`; test `tools/mcts/diversity/test_league_weights.py`.
Everything is OFF by default and bit-identical when off. Nothing is deployed or pushed; the cron checkout is untouched.

## How the league rates a net today

* Source: results of `source == netpool-4net` (ids `dvn-<seed>`), finished, no error, deduped by id. Each of the four seats is a net drawn from the pool slots.
* Win probability of a net = flat mean over ALL its seat-games of `z[seat]` (1 winner, ties split, 25 % = parity). SE = sd / sqrt(n) over seat-games.
  No opponent correction, no seat or faction correction, no weighting by age. A net seated twice at one table counts once per seat.
* Users of the number: the kick rule (>= 300 seat-games, win < 15 % and 95 % upper < 20 %), the daily top-3 (`update_netpool.py`, rankable at >= 300
  seat-games), and the scheduler's warm-start init (`sched.py resolve_warm_init`: status json, >= 1,000 seat-games, not kicked, leader switch only if it
  beats the previous init by more than 1 combined SE).
* Time: result lines carry no time stamp; the position in `results.jsonl` (generation order, close to seed order) is the age in games.

## Why flat is biased: the opponent mix drifts

The pool changes (new warm/scratch nets enter each 6 h, old ones retire, the top slots change), and every new net is stronger than the pool it joins. A net's
early games are against weaker tables than its late games, so a flat mean mixes eras. Measured on 102,231 pool games: the mean opponent strength seen by a
net rises between its first and last third of games (for example scratch-20261121: +0.02 to +0.20 on the strength scale) and its observed share falls with it
(26.6 % to 23.3 %); the opponent-conditioned expectation reproduces the fall (26.6 % to 23.1 %). The drift is the opponent mix, not the net getting worse.

## Options

1. `--rating opponent-fit` (primary). Conditional logit (Bradley-Terry / Plackett-Luce winner model) over whole tables: P(seat wins) = exp(s[net]) / sum of
   exp(s) over the four seats; fractional wins for ties; Newton on the full information matrix. SE from the inverse information matrix (checked against a
   bootstrap of whole games: 0.0250 vs 0.0257 on the strength of the leader), delta-method to a win probability. The reported `win_prob` is the share of the
   net at a table of itself plus three opponents of the CURRENT pool slot mix (so it sits near the familiar 25 % parity). Cost: about 1 min of one core per
   tick on 100k games (pure Python).
2. `--recency-halflife-games H` (secondary). Weight 0.5**(age/H), age in pool games; SE uses the effective sample size (sum w)^2 / sum w^2. Works with
   either rating. H = 0 (default) is off.
3. Environment defaults `NETPOOL_RATING` and `NETPOOL_RECENCY_HALFLIFE_GAMES` set the flags for cron without editing the crontab line.
   The kick rule stays on the flat statistics in the tick. `update_netpool.py` (top 3) and the status json (scheduler init) follow the flags.
   The status json records `rating` so a consumer can see what produced `win_prob`.

## Offline results on the live results (2026-11-24, 102,231 games)

Standings (win %, top nets, >= 1,000 seat-games; fit = opponent fit against the current slot mix; hl = recency half-life in games):

| net | seat-games | flat | hl 20k | hl 10k | hl 5k | fit (SE) |
|---|---|---|---|---|---|---|
| warm-start-20261124-0600 | 10,964 | 28.62 | 28.64 | 28.67 | 28.74 | 28.28 (0.52) |
| warm-start-20261123-1200 | 10,283 | 27.28 | 27.25 | 27.23 | 27.20 | 25.47 (0.47) |
| scratch-20261122 | 37,739 | 27.17 | 26.67 | 26.26 | 25.77 | 25.70 (0.30) |
| warm-start-20261123-1800 | 10,226 | 26.82 | 26.73 | 26.63 | 26.46 | 25.60 (0.48) |
| warm-start-20261124-0000 | 14,279 | 26.58 | 26.50 | 26.43 | 26.35 | 26.00 (0.44) |
| scratch-20261121 | 44,216 | 24.54 | 23.85 | 23.45 | 23.05 | 22.26 (0.24) |
| warm-start-20261121-1200 | 41,699 | 20.13 | 18.21 | 17.44 | 17.00 | 16.63 (0.18) |

Top 3 by `update_netpool.py`: flat and half-life 10k pick 0600 + 1200(20261123) + scratch-20261122 / 0600 + 1200 + 1800 (20261123); the fit picks
0600 + 20261124-0000 + scratch-20261122 (keeps the current top group). Leader: warm-start-20261124-0600 under every rating; fit margin over the 2nd 2.3 pts, combined SE 0.7.

Held-out score = mean over test tables of sum z log P(winner), P from the estimator (higher is
better; "gain" over equal strengths), evaluated on test tables whose nets were all seen in training:

| split | flat mean | flat, half-life 10k games | opponent fit | opponent fit + half-life 10k |
|---|---|---|---|---|
| first 80 % -> last 20 % (time) | +0.0072 | +0.0090 | +0.0097 | +0.0096 |
| first 60 % -> last 40 % (time) | +0.0090 | +0.0099 | +0.0108 | +0.0107 |
| random 80 / 20 | +0.0042 | +0.0041 | +0.0069 | +0.0068 |

Opponent fit is best in every split; recency helps the flat mean a little under a time split (the drift) and adds nothing once the opponents are modelled.
Caveat found on the way: when test tables contain nets never seen in training (the newest nets), both estimators must guess; the fit then loses to flat
(its scale is wider, so a wrong guess costs more). A net needs games before its fitted strength means anything; the 1,000 seat-game floor of the scheduler
covers that.

## Proposed next checks (not run)

* The held-out screen above is the cheap one. A stronger one: pick the init by each rating at several past times and compare the later bench of the picked nets.
* Warm starts from the same init with the fit-picked vs flat-picked leader are not worth a run while the two agree on the leader (they do today).
* Risks: the fit assumes strengths are additive (a net that beats strong nets but loses to weak ones is not modelled); winner's curse still applies to the
  top of a ranking of 20 nets (selection from noisy estimates); the pool needs connected tables (it has them: draws are random with replacement).

## Decision 2026-11-24: live rating = opponent fit with shrinkage, no recency

* Defaults: `--rating` unset -> env `NETPOOL_RATING`, else the one-word file `nets/netpool-rating.txt`, else `opponent-fit`; `--prior-sd` 0.25 (env `NETPOOL_PRIOR_SD`, 0 = unshrunk); recency off.
  **Rollback to flat in one command:** `echo flat > /root/deploytmp/diversity/nets/netpool-rating.txt` (the next tick and the daily top-3 follow; delete the file to go back).
* Shrinkage: Gaussian prior N(0, 0.25^2) on every net strength (ridge 16), posterior SE from the information matrix + prior. Held-out (fit on the earlier games, score
  the later tables), gain over equal strengths: on tables whose nets were all seen, prior sd 0.4 / 0.25 / 0.15: +0.0096 / +0.0094 / +0.0090 (80/20 time), +0.0108 / +0.0109 / +0.0109 (60/40),
  +0.0068 / +0.0068 / +0.0067 (random); unshrunk +0.0097 / +0.0108 / +0.0069. So the shrinkage costs nothing measurable on rated nets; it only matters for few-game nets.
* Replay of warm-start-20261124-0600 in file order (win %, SE): 300 seat-games raw 28.3 (2.65) -> shrunk 26.9 (2.29); 600: 28.6 (1.89) -> 27.8 (1.75); 1,000: 27.6 (1.45) -> 27.2 (1.38);
  2,000: 27.9 (1.04) -> 27.7 (1.01); final 10,964: 28.28 -> 28.24 (0.52). The shrunk estimate at 300 games is modest and its SE honest.
* Unseen / few-game nets: tables with a net the fit has never seen made the unshrunk fit lose to flat (-0.003 to -0.004 against +0.001 to +0.005 for flat on the 60/40 and 40/60 splits). Shrinkage alone does not fix it
  (it only helps a little: -0.0016 at sd 0.2). The cause: new nets enter STRONGER than the pool mean, so "unseen = pool mean" is a bad guess. With "unseen = mean strength of the 3 newest rated nets"
  the fit scores +0.0094 / +0.0089 / +0.0057 (80/20, 60/40, 40/60), above flat (+0.0054 / +0.0034 / +0.0007). This is a guess for NOT-YET-RATED nets only; a net with 300+ games is barely moved by
  the choice of prior mean (<0.1 pt), so the live code keeps the pool-mean prior and relies on the seat-game floors (init >= 1,000, top-3 >= 300, kick >= 300).
* Lower confidence bound: status rows carry `lcb_win_prob` (win_prob - SE) and `strength`. Ranking by it instead of the point estimate gives the same init leader (warm-start-20261124-0600) and the same top 3 today.
