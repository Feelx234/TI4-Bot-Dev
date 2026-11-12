#!/usr/bin/env node
// Plays one real game against a running server through its HTTP + websocket path (docs/MCTS_ALPHA.md): a host who picks a
// random option each time, one MCTS bot of KIND and two rule bots, on the table the MCTS bots were trained on (4 players, Learn to
// Play map, pok strategy cards, Sol host, Letnev / Xxcha / Jol-Nar bots). Prints one JSON line: result, decisions, seconds and the
// server's /health counters of the MCTS seats before and after.
//
//   node tools/mcts/alpha_play.mjs --base http://127.0.0.1:18300 --kind mcts-strong [--seed 3] [--password PW] [--max 6000] [--host-bot smart]
//
// --host-bot smart: the host's seat is a rule bot too (an all-bot table needs no person; it is then the host who is a person only in
// name: the driver answers nothing and waits). Default: the host answers at random.
import { setTimeout as sleep } from "node:timers/promises";

const args = Object.fromEntries(process.argv.slice(2).reduce((a, x, i, all) => (x.startsWith("--") ? [...a, [x.slice(2), all[i + 1] ?? true]] : a), []));
const base = args.base ?? "http://127.0.0.1:18300";
const kind = args.kind ?? "mcts-fast";
const seed = Number(args.seed ?? 3);
const maxDecisions = Number(args.max ?? 6000);
let cookie = "";

async function api(path, body, method = body ? "POST" : "GET", headers = {}) {
  const r = await fetch(base + path, { method, headers: { "content-type": "application/json", ...(cookie ? { cookie } : {}), ...headers }, body: body ? JSON.stringify(body) : undefined });
  const text = await r.text();
  const set = r.headers.get("set-cookie");
  if (set) cookie = set.split(";")[0];
  let json = null;
  try { json = JSON.parse(text); } catch { /* plain text */ }
  if (!r.ok) throw new Error(`${method} ${path}: ${r.status} ${text}`);
  return json;
}

const health = () => api("/health");
if (args.password) await api("/api/access", { password: args.password });
const before = (await health()).mcts;

const created = await api("/api/games", { player_count: 4, seed, nickname: "Host", map_template: "4pLearnToPlayPoK", strategy_card_set: "pok", bot_delay_ms: 0 });
const game = created.game_id;
const session = created.player_session;
const lobbyHeaders = { "x-ti4-player-session": session };
const post = (route, body) => api(`/api/games/${game}/lobby/${route}`, body, "POST", lobbyHeaders);
let lobby = await api(`/api/games/${game}/lobby`);
await post("seat-faction", { player_id: lobby.host_player_id, faction: "sol" });
await post("bots", { kind, faction: "letnev" });
await post("bots", { kind: "smart", faction: "xxcha" });
await post("bots", { kind: "smart", faction: "jolnar" });
await post("start", {});
lobby = await api(`/api/games/${game}/lobby`);

const t0 = Date.now();
let decisions = 0;
let over = null;
let rejected = 0;
const url = base.replace(/^http/, "ws") + `/ws/games/${game}`;
const ws = new WebSocket(url, { headers: cookie ? { cookie } : {} });
let version = 0;
const rng = (() => { let s = seed * 2654435761 >>> 0 || 1; return () => (s = (s * 1664525 + 1013904223) >>> 0) / 2 ** 32; })();
let answered = null;
ws.addEventListener("open", () => ws.send(JSON.stringify({ type: "subscribe", protocol_version: 4, game_id: game, player_session: session })));
const done = new Promise((resolve) => {
  ws.addEventListener("close", () => resolve());
  ws.addEventListener("message", (ev) => {
    const m = JSON.parse(ev.data);
    if (m.game_version !== undefined) version = Math.max(version, m.game_version);
    if (m.type === "game_over") { over = m; ws.close(); return; }
    if (m.type === "action_rejected" || m.type === "error") { rejected++; if (rejected > 20) { over = { error: JSON.stringify(m) }; ws.close(); } return; }
    const pending = m.type === "pending_choice" ? { nonce: m.nonce, choice: m.choice } : m.pending_choice;
    if (!pending || pending.nonce === answered) return;
    if (decisions >= maxDecisions) { over = { stopped: "max decisions" }; ws.close(); return; }
    const options = pending.choice.options;
    const pick = options[Math.floor(rng() * options.length)];
    answered = pending.nonce;
    decisions++;
    ws.send(JSON.stringify({ type: "submit_choice", protocol_version: 4, game_id: game, nonce: pending.nonce, expected_version: version, option_id: pick.id }));
  });
});
const timeout = sleep(Number(args.timeout ?? 1_500_000)).then(() => { over = over ?? { stopped: "timeout" }; ws.close(); });
await Promise.race([done, timeout]);
const after = (await health()).mcts;
const d = (k) => after[k] - before[k];
const rec = {
  kind, seed, game, finished: !!over && !over.stopped && !over.error, over: over && (over.winner ?? over.stopped ?? over.error ?? "over"), host_decisions: decisions, rejected, secs: (Date.now() - t0) / 1000,
  mcts: { answered: d("answered"), searched: d("searched"), total_ms: d("total_ms"), max_ms_ever: after.max_ms, fallbacks: d("fallbacks"), ms_per_answered: d("answered") ? d("total_ms") / d("answered") : 0, ms_per_searched: d("searched") ? d("total_ms") / d("searched") : 0 },
};
console.log(JSON.stringify(rec));
process.exit(rec.finished ? 0 : 1);
