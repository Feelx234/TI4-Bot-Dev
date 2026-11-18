# Study: a tree search without opponent turns (adversarial review, 2026-11-18)

Branch `study-turn-abstraction-search-1` off `core-mcts-diversity-1`. Design review: reasoning first, light analysis on existing games
(1-2 cores, nice 10, no bench, no training, nothing pushed). Page: see the end of this file.

**The proposal (Felix, verbatim).** "In my opinion the most beneficial thing would be a treesearch where opponent turns are not
simulated at all. Treesearch does a three way split at each opponent: strategy 1, strategy 2, and other. Other covers all other
things. While the net predicts what will happen the enemy only does a fake turn [we need new engine options for this] the fake
options are skip = other: do nothing, play strategy 1 /2 this fake strategy does nothing besides activating the secondary for the
searching seat. We then continue focussing on our turn which we plan in more detail so that hopefully we get proper multi turn
planning. From the treesearch. Depth is still a thing potentially 3 width 3 choices between turns. But the enemies never actually
change the board during treesearch. The value head gets new tokens which represent the enemies actions taken during their turns so
the number of tokens grows with the depth of the search. During training we use a teacher net which predicts from the actual state
and the new net which predicts from the board state at the beginning of the treesearch plus the decision tokens for the enemy seats."

## 0. Verdict first

1. **The diagnosis behind the plan is right.** Two thirds of the tree's depth go to other seats' questions (11.3 of the 16.7 tree
   questions of one own-turn cycle), so 6.2 % of the simulations see the own next turn. A tree made of own decisions only is the
   one structural answer to that, and keeping the secondaries exact is well chosen: an own strategy token is spent in 22 % of the
   interludes, the most frequent direct effect of an enemy turn on the own seat's budget.
2. **The plan as written is not the right next step.** It rests on three premises that nothing has measured: (a) seeing the own
   next turn is worth points at all (the round-deep search tied, the plan table and the max backup were negative), (b) a plan ranked
   in a frozen world keeps its rank in the real one, (c) the tokens {card 1, card 2, other} carry the value-relevant part of what
   the enemies do. The census of this study speaks against (c) and puts a price on (b): between two own turns a system of the own
   zone changes in 58 % of the cases, a planet changes hands in 43 %, an own planet is lost in 8.9 %; the same token string covers
   all of these. In a linear probe the tokens explain 2-4 % of the value's move from one own turn to the next, twelve coarse
   summaries of what really changed 11-12 %.
3. **The real insight is "search over own turns with a cheap interlude", not "enemies never change the board".** Most of its value
   is reachable with no engine-core work: the dummy seats of the solo line (`crates/ti4-engine-search/src/dummy.rs`) already are
   fake opponents that play their strategy cards, take empty tactical actions and pass, inside the search's forks.
4. **Order.** First the real-policy interlude test (does the horizon pay when the interlude is faithful?), in parallel the
   frozen-world plan-ranking probe (does freezing the enemies change which plan is best?) and the token feasibility test
   (supervised, existing records). About 20 core-hours and 3-4 days of code, each with a kill rule. Tokens, a student net and new
   engine options come after those, if at all. The form I expect to survive: a frozen-world own-turn tree for depth plus a
   real-policy check of the best two or three plans at the root.

What is measured here and what is judgment is marked per section; section 8 lists the limits.

## 1. The proposal, restated precisely

| piece | reading | open point the text does not settle |
|---|---|---|
| own node | an own tree question as today (menu, activation, move, closing, secondary, score, ...); the edge is the own answer, applied by the real engine on a fork | none |
| enemy node | at every action-phase turn of another seat a three-way node: the seat's first unplayed strategy card, its second, "other". The net's new head gives the three probabilities ("the net predicts what will happen") | decision node of that seat (it maximises) or chance node (expectation)? Since no branch changes the board, only a chance node is meaningful |
| fake turn, "other" | the seat's turn ends with no effect | TI4 has no such action. A seat that never plays or passes keeps the action phase open: a fourth outcome "pass" is needed, or "other" turns into a pass once both cards are played |
| fake turn, "card" | the card is marked played for that seat; the primary does nothing; the secondary window opens for the searching seat only (an own `secondary` tree question, resolved by the real rules: token spent, effect applied) | primaries with a direct effect on the searching seat are lost: Diplomacy (a system locked for me), Imperial (their point), Politics (speaker), Trade (my commodities refilled) |
| own turn | planned in detail with the real engine: activation, movement, combat against the frozen units, invasion, production. Enemy answers inside an own action (hits, retreats, reaction cards) stay with the rule-bot delegate | none |
| round end | not stated. When the own seat passes, the fake world must pass every enemy, run the status phase (enemy scoring: a token? the real engine would score them), the agenda (votes, laws) and the next draft (which cards the enemies take decides what "card 1 / card 2" are and what is left for me) | all of it; about half of the depth-3 lines cross a round's end (own turns per round 5.7-6.0) |
| leaf | the student value head reads the fork's board (root board + own moves, enemy pieces as at the root) plus one token per enemy turn on the path (seat, order, choice) | the sentence "predicts from the board state at the beginning of the treesearch" taken literally leaves the own moves out; I read it as "the board without enemy changes" |
| depth, width | 3 own turns deep, 3 choices per own turn: 27 own-turn sequences | an own turn is 3.9 tree questions, not one edge (section 2) |
| training | teacher = a value net on the real state at the later moment; student = value from the frozen-world state + enemy tokens, trained to match the teacher (or the outcome) | the frozen-world state exists in no record; it must be produced by replaying the own answers in the fake engine (section 3.4) |

## 2. Steelman: what it fixes, with our numbers

**The horizon problem is measured, and it is structural** (`STUDY_MOVE_ISOLATION.md`, `MCTS_PLANTABLE.md`).

* 93 % of the actions of the next own turn are already on offer now; the search ranks the next action first or second among the
  non-played options in 84-97 %. It knows the SET of good moves.
* It cannot see "now or later": 6.2 % of the simulations at 64/16 reach the own next turn (13.6 % at 256/64), 0.9 % (3.1 %) the one
  after. Q(played) - Q(played later) is 3.7 points, Q(played) - Q(never played) 4.4: no signal that separates the two.
* Everything that tried to carry the missing knowledge around the tree failed: carried priors and Q values (best of 11 settings
  +0.1 points of agreement with the deep search against a bar of +3), max backup (-4.4 +- 2.3 win points), a persistence head (AUC
  up to 0.83, as a prior +0.6 points, noise). What is left is to put the next own turn INTO the tree.

**Where the depth goes** (this study, 40 games W5f 64/16 against 3 rule bots v10, action phase, per own turn):

| tree questions of one own-turn cycle | count |
|---|---:|
| own, inside the own turn (menu 1.0, move 0.76, closing 0.63, activation 0.51, card and ability targets 0.5, ...) | 3.9 |
| other seats', until the next own turn (menu 3.0, move 2.2, closing 2.1, secondary 1.7, activation 1.5, ...) | 11.3 |
| own, during the others' turns (secondary 0.66, transactions, reactions) | 1.5 |
| **a full cycle today** | **16.7** (68 % foreign) |
| the proposal: own turn + 3 three-way nodes + the own secondaries | about 7.6 |
| the same with one sampled joint outcome per interlude | about 5.6 |

A line of the same length therefore spans 2.2 to 3 times as many own turns. This, not the cost per simulation, is the gain.

**The economics, quantified** (`NET_REVIEW.md`: 736 us of game CPU per simulation; segment 319 us = 43 %, evaluator 291 us = 40 %,
of it encoder 20 % and forward pass 14 %; the real game outside the search 13 %).

* Upper bound: a segment of zero cost gives 417 us per simulation, 1.76 times the simulations at equal time.
* Realistic: the own turn's resolution stays (activation and movement roots have the most expensive segments, 530 us against 285
  at a menu root), and so do fork, clone and drop (55 us). My estimate is a remaining segment of 120-180 us: 1.2 to 1.35 times the
  simulations, worth +1.5 to +2.5 win points on the measured budget curve (2x CPU = +4 to +6). The evaluator does not get cheaper;
  nine extra tokens at depth 3 on 48 make the forward pass about 20-25 % dearer (3-4 % of a simulation).
* So "no opponent simulation" does not change the economics by price. It changes them by what a simulation buys: an own-turn step
  instead of, two times out of three, somebody else's.

**The frozen board is often a fair picture of the own neighbourhood** (census, 150 generation games, 5,084 interludes inside a
round): in 42 % of the interludes no system of the own zone (own systems and their neighbours) changes; own units are lost in
11.4 %; the system of the next own activation was activatable a turn earlier in 100 %. Against rule bots the direct interference is
the exception.

**The secondary is the right thing to keep exact.** 0.72 own secondary questions per interlude, 0.31 followed; an own strategy token
is spent in 21.8 % of the interludes. 35 % of the other seats' actions are strategic actions.

**It fits the objectives work.** `STUDY_OBJECTIVES_PLAN.md` asks for closing plans that span turns and for an evaluation at the
status phase; "hold-back moves and parked ships then show their point inside the tree". A tree of own turns is the natural carrier
of such a plan; today the plan is at best a prior.

**And the policy is not the bottleneck.** The prior is near its teacher; the one lever that moved strength is budget
(`EXPERIMENTS_2026_11.md`: 256 simulations everywhere +12.7 +- 2.5). A change that spends the budget on own turns is aimed at the
right place.

## 3. Attack: what breaks

### 3.1 The board does change between own turns (measured)

Census: `turn_gap` (new, read-only replay) on 150 games of `/root/deploytmp/u256gen` (one net seat at 256/64 or 64/16 against 3
rule bots), state compared at the end of an own turn and at the next own action menu. Per interlude inside a round (2.72 actions of
other seats):

| what changed during the interlude | mean | share of interludes |
|---|---:|---:|
| systems with a unit or control change | 3.12 | 82 % |
| ... in the own zone (own systems + neighbours) | 1.26 | 58 % |
| ... in a system with own units or planets | 0.45 | 31.5 % |
| planets changing controller (others take a free one 0.47, another seat's 0.15, an own one 0.12) | 0.76 | 43 % |
| an own planet lost | 0.12 | 8.9 % |
| own units removed | 0.25 | 11.4 % |
| other seats' units added (ships 0.88, ground forces 1.29, structures 0.24) | 2.41 | 50 % |
| other seats' units removed (ships 0.57, ground 0.55) | 1.15 | |
| victory points of other seats | 0.11 | 9.7 % |

For scale: the own turn itself changes 1.52 systems. Over three own turns (the proposed depth), assuming independence: the own zone
is untouched in 7 % of the lines, own units are lost in 30 %, an own planet in 24 %. Per round (rounds 3-5, per game): the other
seats take 2.3-3.2 planets, the own seat loses 0.7-1.2, the others add 13-18 units and lose 6-11, score 2.6-2.9 points.

The interlude over a round's end (600 cases): 5.8 systems change, other seats score in 85 % (2.4 points on average), an own planet
is lost in 15.5 %, the own pools change (tactic +1.7). The most value-relevant moment of a round would exist only as tokens.

### 3.2 What the three-way split throws away

| class of the other seats' actions (interludes inside a round) | share |
|---|---:|
| tactical action | 45.7 % |
| strategic action (card 1 / card 2) | 34.8 % |
| component action (action cards, leaders, faction abilities) | 8.7 % |
| pass | 10.8 % |
| **"other" (tactical + component)** | **54.4 %** (65 % with pass) |

34 % of the interludes hold no strategic action at all. "Other" is the class in which everything spatial happens: expansion,
attacks, blockades, the race for a contested planet, Mecatol. The same token string stands for very different worlds:

| tokens of an interlude (O other, S card, P pass) | n | own-zone systems changed, mean (sd) | a planet changed hands | own units lost | others scored |
|---|---:|---:|---:|---:|---:|
| O O S | 1,378 | 1.61 (1.56) | 61 % | 16 % | 17 % |
| O S S | 817 | 1.40 (1.51) | 53 % | 10 % | 15 % |
| O O O | 725 | 1.87 (1.69) | 67 % | 18 % | 4 % |
| S S S | 194 | 1.22 (1.31) | 37 % | 6 % | 12 % |

In interludes of "other" actions only, the own zone is untouched in 34 %, 1-2 systems change in 41 %, three or more in 26 %. (The
S S S row shows board changes too: primaries build, move and score.)

**Value probe** (40 diagnostic games at 64/16 and 12 at 256/64 with recorded root values; linear regression, adjusted R^2 of the own
seat's value move from one own menu to the next, sd 5.2 and 4.3 points):

| inputs | 64/16 (1,241 turns) | 256/64 (369 turns) |
|---|---:|---:|
| position only (value, round) | 0.001 | 0.005 |
| + abstract tokens (counts of cards, other actions, passes) | 0.017 | 0.037 |
| + tokens per seat and which cards | 0.017 | 0.031 |
| + twelve summaries of what really changed | 0.118 | 0.105 |
| + both | 0.143 | 0.130 |

The tokens carry a few percent of the move, the coarse real summaries three to seven times as much. Both are small against the
whole: most of the move is the own turn's outcome, dice and value noise. In the 64/16 games the interlude's move is +3.5 points when
nothing was lost and nobody scored (1,000 cases), -2.4 after an own planet was lost (93), -0.7 after own units were removed (124);
in the 12 games at 256/64 the same contrasts are smaller (+4.2 against +3.1 and +2.7, 26-29 cases). For comparison: the search's
median Q gap between candidates is 0.6 points.

A side finding: the Q of the last own pick lies 1.9 points (2.9 at 256/64) below the net's value at the menu, and the next menu
reads 3.0 (4.2) above that Q. The tree's picture of the interlude is pessimistic by 3-4 points against what the rule bots then do.
Either the max^n enemy nodes play harder than the bots, or the net reads positions with another seat to move lower. Not resolved
here; the real-policy interlude test (section 5) separates the two.

### 3.3 The part that cancels and the part that matters (judgment)

A search ranks plans. What the enemies do independently of my plan moves every plan's value alike and cancels in the ranking. What
separates two plans is the interaction: the planet I wanted is taken, the fleet I left behind is attacked, the slice I vacated is
entered, the objective I am one planet short of is contested. The abstraction keeps the common part (as tokens and as the student's
expectation) and deletes the interaction. The one interaction it keeps is the secondary. The plain value net at the end of an own
turn already is the expectation over the coming interlude, so for depth 1 the plan adds only what the tokens add.

### 3.4 Training: the student's input does not exist in any record

* **What the target is.** Teacher = value of the real state at the later own decision. The student regresses
  E[teacher | frozen-world state, tokens]. That conditional expectation exists, so the student is "learnable", and it is unbiased
  under the distribution it was trained on: these own policies, these opponents, this card set.
* **The input mismatch.** At search time the leaf is the root board with own moves applied and no enemy change. Recorded games hold
  only real states. To make training inputs, the own answers of a recorded game must be replayed in the fake engine. Answer logs are
  option indexes; in a different world the option lists differ, so the replay needs an identity mapping (as `plan.rs` does), and it
  fails whenever the own move reacted to an enemy change: a combat against a fleet that in reality had left, an invasion of a planet
  that in reality was taken first. The 58 % of interludes with a change in the own zone bound how often that can happen.
* **Survivorship.** Records hold own plans that reality allowed. A plan that an enemy would have broken appears in the data only as
  the plan that was played instead. The student therefore learns the value of multi-turn plans conditional on their having been
  possible, which is the optimism of open-loop planning, now in the labels.
* **Off-distribution plans.** The search will propose sequences no record contains (three turns of uncontested expansion past enemy
  fleets). There the student extrapolates, and the search maximises over its errors.
* **Opponent dependence.** "Other" means what rule bots v10 do in the data. Against other opponents (nets, humans on the alpha,
  the goal bots) the same token means something else, and the evaluation policy of 2026-11-16 targets general play.
* **The teacher is our weakest part.** Held value CE is flat since te-s3; on uncertain positions the value net barely ranks (AUC
  0.56); Monte Carlo targets were a null on strength. The plan moves more of the work onto the value head (it must now also price
  three turns of unseen enemy action) and bounds the student by that teacher.
* **What "other" would have to contain** for the student to be accurate: at least the acting seat, tactical or component, whether
  the action touched the own zone, planets taken from me, units of mine removed, points scored. Each refinement helps the value and
  none helps the transition: the fake board still shows my planet as mine, so the legal moves and combats of my next turn are wrong.

### 3.5 Planning against a static world

The search will find lines that are best when nobody reacts: leave the home system empty, stage a fleet next to a stronger one, take
Mecatol with one infantry and count the Imperial point two turns later. This is the known failure of open-loop planning and of
determinisation ("strategy fusion"): values of plans that assume the world's cooperation. Today's tree does the opposite in a small
way: other seats' questions are max^n nodes, 2.2 per simulation, so a move that loses to the immediate reply is seen (and, by the
side finding above, somewhat over-feared).

Rule bots rarely punish (own planet lost in 8.9 % of the interludes), so the bench will under-report this failure. That is an
argument for the plan on the bench and against trusting the bench alone: add head-to-head games against W5f and the goal bots (land
grab, home invasion) to any test of a frozen-world search.

Other things the frozen world cannot hold: reaction windows on enemy turns (the own `window`, `retreat`, `target` questions arise
only if the enemy really acts); action cards played against me; initiative and speaker changes; the timing of who passes first;
threat and kingmaking among four seats (who attacks whom depends on the others' relative strength, which never moves); hidden
information (action cards, secrets, promissory notes: the tokens cannot say which card was played, and determinisation at the root
(`agent.rs` `Determinize`) stays as it is).

### 3.6 Search budget and state space

* "Depth 3, width 3" is 27 own-turn sequences. An own turn is 3.9 tree questions plus 3 enemy nodes: 27 sequences as single paths
  need about 200 expansions, before any branching inside a turn. A 64/16 search has 24 simulations on average. The plan lives at
  256 simulations or needs whole own turns as single edges (alternative b).
* Three enemies with three outcomes are 27 token strings per own turn, 19,683 over three. Branching on them is out of reach; they
  must be sampled by the head's probability, and sampled tokens that change no board are noise added to the leaf's input.
* Precedents against "depth for width": the round-deep search (majors only, 1.2-1.5 majors deeper) tied at m = 8 and lost 15-17
  points when the root was narrowed; 1,024 simulations at the menu were below 256 everywhere; the max backup lost 4.4.
* Token inputs: a variable number of extra tokens needs a new input block in `tools/mcts/ti4mcts/model.py`, the Rust forward pass
  (`crates/ti4-mcts-net`), the `.t4w` export and the encoder (`crates/ti4-mcts-features`, a new feature version); the system-block
  cache keeps working (the board changes less), the output cache keys must include the tokens (`eval.rs` `record_key`).

### 3.7 Engine work and its risks

Done in `ti4-engine-core`, "new engine options" mean: new options in `choice/turn.rs` `Opt` (and its injective number,
`Opt::number`), `driver/dispatch.rs`, the menu (`driver/turn/action_menu.rs`, `driver/menu_sources.rs`), turn flow
(`driver/turn_flow.rs` `advance_turn`, `all_passed`, `action_phase_ended`: a seat that neither plays nor passes), a secondary
window with one follower and no primary (`rules/strategy_secondary.rs` `SecondaryStep::new`), fake status, agenda and draft. Risks:
the dual runs against the string engine (it has no such options), the renderer's option table, the layer and production-graph
checks, the answer-log format (answers are option indexes: a new menu option shifts them unless it is appended and listed in search
forks only), and a rules version if any of it can appear in play mode.

None of that is needed for a first version. `crates/ti4-engine-search/src/dummy.rs` (the solo line, `MCTS_SOLO.md`) already answers
for a seat inside forks: it plays its strategy cards, declines every optional part of the primary, declines secondaries, takes
"filler" tactical actions (a legal activation, nothing moved) and passes; `default_tree` already keeps a dummy's questions out of
the tree. A search-controlled variant ("the edge says card 1, card 2 or filler" instead of the timing tables) is a change in
`dummy.rs` and `search.rs`, visible in forks only: no core change, no rules version, no change of replays or answer logs. Its
impurities: a filler action spends an enemy tactic token and leaves an enemy command token on the board, and the round ends by the
dummies' pass rule.

## 4. Alternatives for the same horizon problem

| | what it is | needs | could gain | cost | risk |
|---|---|---|---|---|---|
| a | **Real-policy interlude** (the main session's oracle-horizon test): other seats' questions are not tree nodes; the rule-bot delegate plays them; the next node is the own next question | seat key, an own-seat-only `Rules.tree`, sampled foreign rolls, reuse off across interludes (`search.rs`, `seats.rs`); 1 day | the ceiling of what a faithful view of the next own turn is worth; the bench opponents are these bots, so the model is exact | one interlude is about 6 ms of rule bot and engine against 0.74 ms per simulation today; I expect 4-5x CPU per simulation at 64/16, about the cost of 256/64 | one sampled interlude per edge (noisy, lucky edges); exact only against rule bots |
| b | **Macro-turn tree**: an edge is a whole own turn, completed by the net's prior; the interlude sampled (real policy or frozen) | own minor questions answered in `play_on` (round mode's `answer_minor`, extended to activation and closing), root candidates = sampled completions | "depth 3, width 3" within 27-80 expansions | 3-5 days; 4 policy evaluations per edge | round mode tied; greedy policy lines lost 23 points; the turn's best completion is not the prior's |
| c | **The proposal**: frozen enemies, three-way tokens, student value | fake-turn options or puppet dummies, a token input block, a prediction head, fake-world training data, teacher labels, a training round | deep own-turn lines at 1.2-1.35x the simulations | 2-4 weeks, 100+ core-hours | sections 3.3-3.6 |
| c' | **Frozen-world search, plain value**: own-turn tree, puppet dummies, the present value net at the leaf, no tokens | `dummy.rs` puppet mode, seat key; 1-2 days | most of c's depth at none of its training cost | about 5 core-hours to bench | the net reads frozen states it never saw; static-world blunders |
| d | **Sampled real interludes, sparsely**: search in the frozen world, then replay the best 2-3 root plans against K real-policy interludes and pick by those values; or sample a summary (seat, class, touched my zone, took my planet) and give it to the value head | c' + a | c's depth with a's safety at the root | 2-4 interludes x 3 plans x 6 ms per full search, about one 64-simulation search extra | the check sees one turn ahead only; the summary variant has c's training problems |
| e | **Learned latent dynamics** (MuZero style): the net predicts the next own-turn state in latent space | representation, dynamics and reward nets, a new trainer, far more data | no engine in the tree | months | every training-side experiment of November was a null; 48 tokens of board with hidden information is a hard dynamics target; c is its hand-made special case |
| f | **Multi-turn value targets**: a head trained on the teacher's value at the next own turn or at the next status phase | head-only on the frozen trunk, 3 core-hours | a value that already holds the interlude | cheap | TD(0.95) and Monte Carlo targets were nulls; it changes the leaf, not the horizon |

## 5. Measurement plan before any engine work

Bench protocol as `MCTS_PLANTABLE.md`: W5f against 3 rule bots v10, S2 flags, own split on, paired seeds 1,000,000+, reference and
arm interleaved on one binary, 960 seeds to screen (SE about 1.8 points), no heavy gate. Costs are estimates for the crowded box.

| experiment | question | how | core-h | kill rule |
|---|---|---|---:|---|
| **Board-change census** (done here) | how much of the change between own turns is "other"? | `turn_gap` + `tools/mcts/study/turn_gap_report.py census` | 0.1 | n/a: sections 3.1, 3.2 |
| **Value-move probe** (done here, linear) | do tokens or real changes explain the value's move? | `turn_gap_report.py drift` on the diagnostic games | 0 | n/a: section 3.2 |
| **Real-policy interlude bench** | is a faithful view of the next own turn worth points? | seat key `interlude=rule` (new): `Rules.tree` = `default_tree` and actor = own seat; foreign rolls sampled from the node stream (as round mode's `is_chance_node`); `reuse` off across interludes. Seat spec `mcts:net=W5f,sims=64/16,m=8,gumbel=0,lead=product,hgate=1,reach=1,interlude=rule`. First 20 games with `TI4_TURN_DIAG=1` and `TI4_MCTS_SPEED=1`, then 960 paired seeds at equal simulations; time compared with 256/64 everywhere (+12.7 at 13.6 s) | 12 | diagnostic: under 40 % of the simulations reach the own next turn = not built right. Bench: under +4 points at equal simulations = a faithful horizon is not worth it, and no abstraction of it can be: stop the line. Over +4 but under the 256-simulation search at equal time = the horizon pays and must get cheaper: the case for c' and d |
| **Frozen-world plan-ranking probe** | does freezing the enemies change which plan is best? | a fork tool on `forkeval.rs` / `mcts_mcvalue.rs`: 400 recorded own menu roots of 100 games; the search's best two candidates; per candidate 4 real rule-bot interludes and 1 puppet-dummy interlude (cards as the real seats played them, else filler); W5f value at the next own menu; a second pass two own turns deep (the own turn in between by the prior's argmax) | 1.5 | on pairs whose real difference is at least 2 points: sign agreement under 75 % or correlation of the two differences under 0.5 = the frozen world misranks: no frozen-world search. Report the bias (frozen minus real) by "own zone touched" |
| **Frozen-world interlude bench** (only if the probe passes) | does c' beat the reference at equal time? | seat key `interlude=frozen`; 960 seeds at 64/16 and at the simulation count of equal time; 240 games head-to-head against W5f and against the land-grab and home-invasion goal bots | 6 | under the reference at equal time, or under 25 % in the head-to-head = stop |
| **Token feasibility** (supervised, no engine change) | can a net predict the teacher's value from the earlier board plus enemy tokens? | 500 games of `/root/deploytmp/u256gen` (shards with feature v5, answer logs): frozen W5f trunk at the own turn's last recorded decision, target = W5f value at the next own menu; heads with no tokens, the three-way tokens, refined tokens (seat, class, own zone touched), and the census's real-change summaries as the oracle; held 20 % of the games | 4 | three-way tokens add under 2 points of held explained variance over no tokens while the oracle summaries add 3 times as much or more = this token set is not worth a net change |
| **Oracle bound on knowing the enemy actions** (inside the two above) | how much does plan quality depend on them? | the plan-ranking probe gives it per plan pair (real interlude given against hidden); the token test gives it per position | 0 | reported, not a gate |
| **Real-interlude check of frozen plans** (d) | does a root check remove the static-world blunders? | after the frozen bench: best 3 root candidates re-valued by 2-4 real interludes | 6 | no gain over c' at equal time |

**Recommended first three:** the real-policy interlude bench (12 core-hours, 1 day of code), the frozen-world plan-ranking probe (1.5
core-hours, 1-2 days of code: the puppet mode is the reusable piece), the token feasibility test (4 core-hours, 1 day). They are
independent and can run side by side.

## 6. Verdict

* **Right next step?** No, not as specified. It is a good second step in a reduced form, after two cheap tests.
* **What goes first.** The real-policy interlude bench. It answers the question every variant depends on: do points come from
  seeing the own next turn? Nothing so far says yes. If a faithful interlude at equal simulations does not gain about 4 points, the
  frozen world, which is a lossy copy of it, will not either.
* **The real insight** is the own-turn tree with a cheap interlude and exact secondaries. "Enemies never change the board" is the
  cheapest possible interlude and may be good enough against rule bots; that is an empirical question the plan-ranking probe
  answers in an afternoon of compute. The tokens and the teacher-student training are the expensive and the least supported part:
  the tokens explain 2-4 % of the value's move in the probe, the labels carry survivorship, and the inputs must be manufactured.
* **Most of the value at the least engine risk.** (1) Puppet dummies in `ti4-engine-search`, no core change. (2) The present value
  net at the leaf. (3) A real-policy check of the best plans at the root. (4) Only if (1)-(3) hold up and the token test is
  positive: a refined token set and a student head, trained on fake-world replays.
* **My odds (judgment):** real-policy interlude at least +4 at equal simulations 45 %; frozen-world search with the present net at
  or above the reference at equal time 35 %; the full plan with tokens and student above 256 simulations everywhere at equal time
  within three weeks of work 15 %.

## 7. The light analysis: method

* `crates/ti4-mcts/src/bin/turn_gap.rs` (new, read-only; as `vp_pace` / `move_iso`): replays answer logs with no agent and compares
  the core state at the own action menu, at the first action menu of another seat after it and at the next own action menu: units by
  system, owner and type, planet control, victory points, the own pools; "own zone" = systems with own units or planets and their
  neighbours. 150 games in 80 CPU seconds; every replay's end fingerprint matched.
* `tools/mcts/study/turn_gap_report.py census | drift`. The drift part joins the census to the root values (`ROOTDIAG` lines) of the
  move-isolation study's diagnostic games (`/root/deploytmp/moveiso/rd`).
* Data and reports: `/root/deploytmp/turnabs/` (`u150.gaps.jsonl`, `u150.census.txt`, `c64.*`, `c256.*`; about 4 MB). The build
  directory was deleted.
* The 40 diagnostic games (W5f 64/16, rule bots v10) agree with the 150 generation games: own zone touched in 56 % of the
  interludes (58 %), a planet changing hands in 44 % (43 %), an own planet lost in 7.9 % (8.9 %), own units lost in 10.7 % (11.4 %),
  an own strategy token spent in 17 % (22 %).

## 8. Limits

* No game was played and nothing was benched: every expected gain and every cost of an unbuilt arm is an estimate.
* The census counts net changes per unit type (a ship built and a ship lost of one type cancel) and does not see exhausted planets,
  command tokens, technologies, cards or laws. It undercounts.
* The value probe is linear, on 40 + 12 games, with the net's noisy root value as the target; it bounds nothing from above. The
  token feasibility test is its proper form.
* "Own zone" is distance 1; a fleet two systems away that can reach me is not counted.
* The cost of a real-policy interlude (6 ms) is derived from the review's shares (rule bot 7.7 %, engine 2.2 % of a 2.9 s game over
  about 38 cycles), not measured in a search.
* All opponents in the data are rule bots. How much more a stronger opponent interferes is not measured, and it is the case that
  matters for the frozen world.

Page: https://claude.ai/artifact/L8dzuewr9fFYU5sDgi1JHT (private; source `docs/study_turn_abstraction_search.html`).

## Files

* `crates/ti4-mcts/src/bin/turn_gap.rs`, `crates/ti4-mcts/Cargo.toml` (bin entry)
* `tools/mcts/study/turn_gap_report.py`
* `docs/STUDY_TURN_ABSTRACTION_SEARCH.md`, `docs/study_turn_abstraction_search.html`
