# Short games only: does a net trained on games that ended by round 6 play faster?

Branch `core-mcts-shortgames-1` (off `core-mcts-diversity-1`), not pushed. Question (user 2026-11-17): train a net only on the games that
ended in round 6 or earlier. Background (docs/STUDY_DRAG.md, STUDY_VP_PACE.md on `study-drag-1`): only ~38-44 % of the bench games end by
round 6, the net seat wins 84 % of those vs ~71 % of the longer ones, long games come from the net's slow rounds 2-5 (less offence, Imperial
leaks) and from slow rule bots; human games end in round 5-6.

**Expectation, stated before the test:** no tempo gain (the short games are short mostly because of the table, the opponents and the dice,
not because the net seat chose faster moves, and the policy targets are the same search's targets either way); a weaker late game (the
round 7-9 positions are not trained at all); a value head that becomes overconfident (a selection on "the game ends soon" teaches that
leads convert quickly).

Scripts: `tools/mcts/shortgames/` (`stats.py`, `prep.py`, `train_sg.py`, `held_split.py`, `bench_sg.py`); loader filter
`TI4_KEEP_SEEDS` in `ti4mcts/selfplay_train.py` (`keep_rows`: whole games kept by seed; unset = unchanged). Data / nets / bench:
`/root/deploytmp/shortgames-target/`.

RESULTS_PLACEHOLDER
