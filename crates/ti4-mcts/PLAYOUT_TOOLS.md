# Playout-review tools (`playlog`, `forkeval`, `prodoracle`)

All three replay a recorded table game exactly: the same seed and seat specs give the same game, and an answer tape replays it answer
for answer (`driver::replay`). Chance is the game's own streams; `Position::reseed_chance(salt)` starts fresh streams under a derived
seed, so every later draw is another game.

* `playlog --seed N --seats "a;b;c;d" --out DIR [--snap-seat S]`: plays one table and writes `decisions.jsonl` (every decision: prompt,
  option labels, chosen, context) and `snapshots.jsonl` (the materialised state at every decision of seat S), `result.json`.
* `forkeval --seed N --seats ... --at D [--force I] [--k 16]`: replays to decision D (1-based, the `playlog` numbering), then plays K
  continuations for each arm with chance re-seeded by salt 1..K (the same salts in both arms): arm A the original answer, arm B the forced
  option I. One JSON line per continuation (VP, rank, winner). Compare arms as paired differences.
* `prodoracle scan|headroom`: the production-window version of the same idea (docs/MCTS_PRODUCTION_STAGE0.md): `scan` lists the windows
  of a seat, `headroom` plays up to 10 purchase bundles per window for K salts, scores the afterstates with value nets and writes shards.

Support in the library: `seats::play_table_wrapped` (a game with every seat agent wrapped, e.g. to record the tape),
`seats::build_agents` / `seats::play_from` (fresh agents for a forked position; the salt is mixed into the search seeds),
`Streams::reseed`, `Position::reseed_chance`.

Caveat: a continuation from a fork uses FRESH agents (no search tree), so the first decisions after the fork see a search without
reuse; this is the same for every arm.
