# MCTS bot on the alpha: blocker report (lane core-mcts-alpha-1)

Status: NOT built, NOT deployed. Stopped at the pre-check, as instructed.

## What alpha runs
* `/opt/ti4-public/current` = release `20261107T115537Z-9af209f4`; `/health` reports commit `9af209f4`, `public: true`.
  That is the integration-30 line (RULES_VERSION 36), the same commit this branch starts from. So there is no
  engine-version mismatch (no 27 vs 36 problem).
* Deploy procedure: `deploy/public/deploy.sh --ref <ref>` (builds in a temp worktree, recovery check on a copy of the live
  data, atomic symlink swap, auto-restore on failure); rollback `deploy/public/deploy.sh rollback`
  (`previous` -> `20261106T055127Z-be97102e`).

## What is missing (why it stopped)
1. The MCTS product stack is not on the alpha line. On this line `ti4-mcts` only has the L6 core (agent, search, tree).
   Not here: seat specs (`ti4-mcts/src/seats.rs`, `mcts_tables`, `mcts_selfplay`), `NetEvaluator` (`eval.rs` with `net:`),
   the `.t4w` loader use, the rule-bot delegation for non-tree kinds. They live on unmerged branches, 30 to 40 commits ahead:
   `core-mcts-selfplay-3` (+30), `core-mcts-distill-1` (+37), `core-mcts-production-stage0` (+40, 217 files). A deploy needs
   those reconsolidated into one line first (memory rule), which also pulls in other lanes' unfinished work (production
   stage 0; features v3 is still running). That merge and shipping it to a public server is a user decision.
2. The server does not link any of it. `ti4-server` depends on `ti4-engine`(legacy facade), `ti4-rule-bot`, `ti4-host`;
   not `ti4-mcts`, `ti4-engine-search`, `ti4-mcts-net`. Bot kinds are `IN_PROCESS_BOT_KINDS = [random, smart]`
   (`session/registry.rs:522`). New work: a bot kind pair, a per-seat agent that converts the live legacy `Game` to a core
   `Position` (`ti4-engine-core-bridge/native_play.rs::from_legacy` exists, unverified for mid-game production use),
   determinised roots, net cache, time bound, fallback.
3. Public mode refuses ML bots (`TI4_PUBLIC=1`, `http/games.rs` add-bot) and the lobby endpoint only accepts `random|smart`.
   MCTS kinds would need an explicit allowance there (it is an in-process bot, not the external ML bot agent).
4. Net: `net-gb` is 476,636 bytes (`/root/deploytmp/mcts-data/distill/net-gb/weights.t4w`); size is no problem for the
   server binary or an asset dir. Not copied yet. Not for wasm (out of scope).
5. Box state: load ~23, train jobs running; per-move timing on this box would be unreliable and was not measured.

## Decisions needed from the user
* OK to reconsolidate selfplay-3 + distill-1 (+ production-stage0 or not) into a new line and deploy that line to alpha?
  (Smallest option: merge only what seats.rs/NetEvaluator need, i.e. selfplay-3 and the distill net tooling, excluding stage 0.)
* Fallback policy outside 4p/Sol-Letnev-Xxcha-JolNar/Learn-to-play/RV36: proposed = lobby refuses MCTS kinds for those
  setups with a clear message (no silent downgrade), and in-game any search error/timeout answers with the smart bot.
* Effort levels: proposed fast 64 sims, strong 256 sims (per task default); needs a timing run on an idle core.
