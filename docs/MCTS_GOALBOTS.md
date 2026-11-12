# Goal bots (weird bots for the diversity mix)

Framework: `crates/ti4-mcts/src/goals/mod.rs` (`goal(HEAD,gp,gfrom,guntil,ghand,gs,gk):INNER`). Bench: `tools/mcts/goals/goal_tables.py`, `mcts_tables --goal-monitor NAME`, `goal_analyze.py`.

## home_invasion (`goals/home_invasion.rs`)

Target: of the enemy seats whose home planets are not all ours, the home with the smallest `10 * hops from our home + defence` (nearest, ties
toward the weakest); re-picked from the position each time, so a fallen home moves the aim on. Value: own ships and ground forces weighted by hop
distance to the target (1.0 / 0.7 / 0.4 / 0.15 at 0..3 hops), +1.5 per ground force on a target home planet, +8 per enemy home planet controlled,
-0.25 per point of defence in the target system. Lever: Activate only (adding `gk=activate+move` gave no visible gain at 2x the covered questions).
Metrics: `fleet_dist` (hops of the largest fleet to the target), `gf_adjacent`, `enemy_homes_held`, `gf_on_enemy_home`, `ships_in_target`,
`in_enemy_home` (own units in some enemy home system), `target_defence`.

Table: te cards, `--no-support-trade`, `--rule-leadership-multi`, bot version 7, seeds 1,000,000-1,000,239, 1 worker; seat spec with
`gfrom=2|3,guntil=6,ghand=8`; net = te-s3 `sims=64/16,m=8,gumbel=0,lead=product`. 0 errors in every row.

| seat | win share | VP (rule seats) | s/game | goal decisions/game | games with units in an enemy home (seat / rule seat) | took an enemy home planet |
|---|---|---|---|---|---|---|
| rule (4 rule bots) | 28.3 % | 7.35 (7.14) | 2.6 | - | 10 / 10 % | 8 / 7 % |
| goal gp 0.5 : rule | 26.7 % | 7.33 (7.14) | 5.3 | 5.1 | 20 / 10 % | 12 / 8 % |
| goal gp 1.0 : rule | 21.2 % | 7.06 (7.13) | 9.0 | 10.3 | 32 / 9 % | 25 / 6 % |
| goal gp 0.5 : te-s3 | 54.2 % | 8.23 (6.57) | 9.9 | 5.3 | 19 / 9 % | 14 / 6 % |
| goal gp 1.0 : te-s3 | 50.0 % | 8.07 (6.71) | 10.2 | 11.0 | 32 / 9 % | 26 / 6 % |

Fleet distance of the largest fleet to the target home (hops, seat vs rule seats), round 4-6: gp 1.0 on rule 3.4/3.7, 3.3/3.8, 3.2/3.7; on te-s3
3.1/3.8, 3.0/3.7, 3.0/3.8 (rule bots sit at about 3.7 throughout). Enemy home planets held at the start of round 6: 0.27-0.30 for gp 1.0 vs 0.03-0.05
for the rule seats. (The te-s3 baseline row was not re-run; the lane's reference is about 51 %.)
