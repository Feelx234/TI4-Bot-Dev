# MCTS goal bots

(Framework section: see the goalbots branch; this file so far holds the Mecatol camper's section only.)

## Head `mecatol_camper` (branch core-mcts-goal-mecatol-1)

File `crates/ti4-mcts/src/goals/mecatol_camper.rs`, one registry line. Goal value: control of Mecatol Rex (8), own ground forces on it
(2 each, cap 6), own ships on it (0.8, fighters 0.4, cap 8), own units in the systems next to it (0.3, cap 10), rival units on it
(-0.3). `score_option`: +6 for the Imperial card at the draft, +2 for activating Mecatol. Covered kinds: `gk=activate+move+draft`
(set it in the spec; the head's own default is activate+draft). Rules facts: the rule bots always remove the custodians token by
round 3 (6 influence, 1 VP), so the camper's job is holding the planet; Imperial's primary scores 1 VP while the seat controls
Mecatol. No engine or rule-bot change. Metrics: `controls`, `ground`, `ships`, `custodians_removed` (the Imperial and Custodians VP
are not readable from `Seen`: the ledger is hidden; use the VP difference).

Spec strings (te cards, `--no-support-trade --rule-leadership-multi`, `--goal-monitor mecatol_camper`):

- rule base: `goal(mecatol_camper,gp=1.0,gfrom=2|3,guntil=6,ghand=8,gk=activate+move+draft):rule`
- search base: `goal(mecatol_camper,gp=0.5,gfrom=2|3,guntil=6,ghand=8,gk=activate+move+draft):mcts:net=/root/deploytmp/te-redo/nets/te-s3/weights.t4w,sims=64/16,m=8,gumbel=0,lead=product`

240 seeds 1,000,000.., place (i/24)%4, three rule opponents, 0 errors in every row, 0 lookahead failures:

| row | win % | VP (rule seats) | s/game | goal decisions/game |
|---|---|---|---|---|
| rule (4 rule bots) | 28.3 | 7.35 (7.14) | 5.7 | |
| camper gp 1.0 rule base | 22.9 | 6.99 (7.37) | 8.6 | 17.3 |
| camper gp 0.5 rule base | 23.3 | 7.03 (7.29) | 4.0 | 9.6 |
| te-s3 64/16 lead=product (plain) | 56.2 | 8.56 (6.50) | 7.4 | |
| camper gp 1.0 search base | 48.3 | 8.15 (6.94) | 10.2 | 18.8 |
| camper gp 0.5 search base | 54.2 | 8.29 (6.79) | 9.7 | 10.9 |

(timings are on a shared, loaded box.) Share of games in which the seat controls Mecatol at the start of round R:

| R | rule seat | camper gp1 rule | camper gp.5 rule | net plain | camper gp1 search | camper gp.5 search | rule seats (in camper games) |
|---|---|---|---|---|---|---|---|
| 3 | .25 | .26 | .28 | .28 | .28 | .29 | .15-.19 |
| 4 | .33 | .36 | .34 | .47 | .51 | .46 | .15-.22 |
| 5 | .23 | .43 | .37 | .58 | .61 | .55 | .13-.21 |
| 6 | .25 | .40 | .35 | .49 | .66 | .57 | .11-.22 |
| 7 | .21 | .38 | .28 | .46 | .61 | .57 | .13-.24 |

Finding: on a rule base the head clearly camps (about 1.5 to 2 times the rule bot's control in rounds 5-7). The search base already
holds Mecatol about half the time by itself, so the head adds 10-17 points of control at gp 1.0 and costs 8 points of win share;
gp 0.5 keeps the win share (54 %) with a smaller shift. Mecatol control drops after `guntil` (handback). Win share on a rule base is
23 % (a rule bot: 25-28 %): at the decency line.
