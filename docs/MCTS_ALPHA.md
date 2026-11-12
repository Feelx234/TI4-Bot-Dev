# MCTS bots on the alpha (lane core-mcts-alpha-1)

Two selectable bots, **MCTS fast** (`mcts-fast`) and **MCTS strong** (`mcts-strong`), on the native Rust server (alpha and any
local server). Not in the wasm / offline browser mode (the lobby there never lists them; the wasm size budget is untouched, the
graph check below keeps it that way). Decided by the user on 2026-11-11: minimal merge, then deploy.

## Base line and what was merged

* Alpha ran `9af209f4` (integration 30, RULES_VERSION 36): no engine mismatch.
* Merged `core-mcts-selfplay-3` (head `2c77bd1b4`, 30 commits) as one merge commit. It is not separable: `net-gb` is a feature-version-2
  net and needs the Xxcha and strategy-card-secondary tree kinds (`15f1ed8da`, `6b29e90d4`), seat specs and the net evaluator
  (`7e1b4746d`, `ec6ca1d03`), the attention-pool-capable net crate (`c2dc20c09`, mean-pool nets unchanged) and the faster forward
  pass (`ca2338c8e`). It also carries the staging rule bot version 7 knobs (`e800e00fd`): **all off by default, `BOT_VERSION` and
  `MAX_BOT_VERSION` stay 6**, the unit test asserts the knobs are off in v1 to v6; no shipped rule bot behaviour changes.
* Not taken: `core-mcts-distill-1` (7 commits: self-play `--rule3`/`--record` tooling, docs, scripts; nothing the product needs, the
  net itself is a 476,636-byte file), production stage 0, features v3, payment, combat-resolve.

## What was built

* `crates/ti4-mcts-bot` (new): `MctsSeat` = a **shadow position** of the server's game. The server asks its deciders one question
  at a time and never exposes the typed core, so the shadow starts from a clone of the table's own `GameStart` and is fed every
  answer of every seat in order (a *tape*, taken outside the replay layer so replayed answers count) through `Position::answer_id`,
  the way the self-play driver replays a game. At the seat's own question the shadow stands at the same question; `MctsAgent`
  (the bench agent, `gumbel=0`, `m=8`, tree reuse on, hidden cards determinised) searches it. Seats are matched by player id through
  the core's owners table. The shadow's option ids must equal the server's question, else the seat is dead.
  `ti4-engine-search::start_from(GameStart)` and `NetEvaluator::from_bytes` were added for it.
* The search handles the 13 tree kinds; production, payments, hits, retreats, votes, trade, tokens go to the rule bot with its view
  inside the agent, exactly as the benches' seat spec (`mcts:net=...,sims=...,m=8,gumbel=0`). Rule bot version: the worker thread's
  (shipped 6); the benches used the staging 7, which differs only in Xxcha knobs that are off here.
* Net: `net-gb`, embedded in the binary (`crates/ti4-mcts-bot/assets/net-gb.t4w`, sha256 `38fdf551...ace0c`, 476,636 bytes; the server
  binary grew from 26.1 MB to 28.9 MB with the search code). No deploy script change.
* Server: `SeatController::BotMctsFast/BotMctsStrong`, lobby kinds `mcts-fast` / `mcts-strong` (named "MCTS fast N" / "MCTS strong N"),
  `MctsDecider` (rule bot = the `smart` decider answers every question the search cannot, with the same think-delay and history
  handshake), `/health` gained an `mcts` counters object (answered, searched, total_ms, max_ms, fallbacks).
* Public mode: the kinds are in-process, so they stay allowed under `TI4_PUBLIC=1` (only the external ML bots are refused); tested.
* UI: a "Kind of the next bot" select in the lobby bot picker (only shown when the server lists an MCTS kind), a hint, and badges.
  Screenshots: `web/e2e/screenshots/HQ-mcts-bot-picker` (`npm run screenshots -- HQ`).

## Effort levels and timing

| level | sims full/fast per search | measured (release server, loopback, real game, load 9-15) |
|---|---|---|
| fast | 64 / 16 | 21 ms per searched question, longest 97 ms; 10 ms per answered question |
| strong | 256 / 64 | 75 ms per searched question, longest 330 ms; 31 ms per answered question |

Seed 3 / seed 5 games through HTTP + websocket, one MCTS seat, two rule bots, a random host; `tools/mcts/alpha_play.mjs`. These are
release numbers at load ~10 to 15 (other lanes running); the debug test build is about 40 times slower (3.2 s per searched question
for strong), which is why the integration tests are named `slow_`. Each search is also capped at 8 s wall clock
(`ti4_mcts_bot::MAX_SEARCH`, the answer is then the best so far). Strong is far under a second, so the 256 level stays; no
level was lowered. The alpha box has the same CPU as this one; nothing here depends on cores (one thread per MCTS seat).

## Outside what the net was trained on

Trained: 4 players, Sol / Letnev / Xxcha / Jol-Nar, Learn-to-play map (`4pLearnToPlayPoK`), Prophecy of Kings strategy cards (`pok`),
no Thunder's Edge, RULES_VERSION 36 (the only version the server plays).
* **Lobby refusal, never a silent downgrade.** Adding an MCTS bot to a table with another player count, map, strategy card set or
  Thunder's Edge on is a 400 with the reason and "use the Rule bot"; at Start the drawn factions must be exactly the four (the host
  chooses each faction in the lobby), else the Start is refused with the reason. Default lobbies (card set `te`, random map) are
  therefore refused until the host picks map and cards.
* **In-game fallback to the rule bot.** Any shadow desync, net load failure, search error, panic, or an answer that is not an option of
  the server's question answers with the `smart` bot (never an error; a lost shadow keeps the seat on the rule bot for the game; one
  warning is logged per seat; `/health.mcts.fallbacks` counts).
* A game loaded from disk after a server restart has no kept start: its MCTS seats **play the rule bot** from then on (stated limit;
  undo / redo inside a running server keep the shadow). A deploy restart therefore turns running MCTS games into rule-bot games.
* Rollback caveat: a game started with an MCTS seat stores `mcts-fast` in its saved seats; the previous release cannot read such a
  game. Finish or delete those games before a rollback (alpha: only games made after this deploy, i.e. none at first).

## Tests (targeted only; no heavy gate)

* `ti4-server` `mcts_bots` (debug, slow): a full 4-player game per level against rule bots through the session path with seat ids that
  sort against the seat order (no error, finished, search ran, zero fallbacks); a desynced shadow falls back and the game finishes; a
  seat with no start plays the rule bot; the table-problem wording.
* `mcts_lobby`: kinds listed in public mode, refusals (3p, 6p, wrong map, wrong cards), acceptance and the faction check at Start.
* `random_bot_lobby` (kind list updated), web `Lobby.test.tsx`, screenshots HQ.
* Staging: release server on loopback 18300, one real game per level over HTTP + websocket with `tools/mcts/alpha_play.mjs`.
* `tools/engine_core/check_production_graph.sh`: the search crates are allowed in the server's tree only; the wasm normal/build tree
  still must not have them (0 violations); `ti4-perf-alloc` and `mimalloc` made optional (`tools` feature) so the server does not link them.

## Open decisions

* Whether to raise strong above 256 sims (it costs 75 ms; 1024/256 was a further +0.4 points of win share in the scaling data).
* Making a restarted server keep MCTS seats (needs the table's start stored or rebuilt from the lobby record).
* Offering MCTS in default lobbies (the host must pick map, cards and four factions now).

## Deploy status (2026-11-11)

`deploy/public/deploy.sh --ref core-mcts-alpha-1` built cleanly (web + wasm, production graph check, output probes pass) and then
**stopped at its recovery pre-flight; nothing was installed or restarted**. Pre-flight: 10 recovered, 17 refused cleanly (old saves),
1 failed: `game_1eb08ff518f952d97e885aeba2361a09` (`script wanted "tactic_tokens"`). The currently live release fails the same game at
its own last start (journal 2026-11-07 12:03: "recovered 10; 1 failed; 17 refused"), so it is not caused by this change; its files are
kept. Finishing the deploy needs `--allow-failed game_1eb08ff518f952d97e885aeba2361a09` (the script's own mechanism), which the
sandbox did not allow without the user's explicit word:
`deploy/public/deploy.sh --ref core-mcts-alpha-1 --allow-failed game_1eb08ff518f952d97e885aeba2361a09`.
Rollback after a deploy: `deploy/public/deploy.sh rollback` (previous = `20261106T055127Z-be97102e`).
