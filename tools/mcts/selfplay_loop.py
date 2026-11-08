"""The AlphaZero-style self-play loop with gating, a league and a Plackett-Luce ladder (lanes L8 and selfplay-3, docs/L8_RESUME.md,
docs/MCTS_SELFPLAY3_RESUME.md; plan docs/MCTS_BOT_PLAN.md 4.2-4.3). CPU only.

    /root/mcts-venv/bin/python tools/mcts/selfplay_loop.py --root /root/deploytmp/mcts-selfplay/loop3 --init run-v3/weights.t4w \
        --bin /root/deploytmp/sp3/bin --imitation /root/deploytmp/mcts-data/v7 --bot-version 7 [--hours 6] [--workers 4]

Generation 0 is the initial (imitation) net: benchmarked against the rule bot first (its games also start the ladder). Generation
k = 1, 2, ...:

1. **self-play** (`mcts_selfplay`): `--games` games (time-boxed by `--selfplay-minutes`) with the best net at the learner's seats
   (`--sp-sims`, Gumbel scale `--sp-gumbel`); `--mix` of the tables have 1-2 rule bots, `--league-frac` 1-2 seats of a **league** net
   (up to `--league-size` earlier generations, gen 0 always among them; not recorded); shards in `gen<k>/selfplay`;
2. **train** (`ti4mcts.selfplay_train`): net_{k} = the best net trained on the last `--window` generations' shards mixed with the
   imitation data **by kind**: `--imit-search` (0.05) of the samples from the kinds the search decides, annealed linearly to 0 over
   `--imit-anneal` generations, and a constant `--imit-keep` (0.05) from the keep kinds (move, closing); per-kind agreement with the
   rule bot on the imitation held-out shards before and after;
3. **gate** (`mcts_eval --mode gate`): the candidate at two seats against the best at the other two, swapped, all 24 seatings over
   the seeds, `--gate-seeds` seeds (150: 300 games, no early stop unless `--gate-sprt-stop`), SPRT 0.5 vs 0.55;
4. **ladder tables** (`mcts_tables`): `--ladder-tables` 4-player tables with the candidate, two players drawn from the league (earlier
   generations) or the rule bot, and one rule bot, all seatings cycled;
5. **benchmark** every `--bench-every` generations (and generation 0): the candidate at each of the four places against three rule
   bots (fixed seeds, cached all-rule baselines): the sanity check;
6. **ladder**: a Plackett-Luce fit (`ti4mcts.ladder`) over every game of the run with nets in it (gate, ladder tables, benches; not
   the all-rule baselines), ratings on the Elo scale with the rule bot at 0 and bootstrap 95 % intervals;
7. **decision** (`decide`): the gate's SPRT H1 promotes, H0 rejects; undecided, the candidate is promoted iff its ladder rating is
   above the best net's (`undecided-ladder-better` / `undecided-ladder-kept`).

Every binary gets `--bot-version` (the rule bot's tuning: 7 = the staging Xxcha fixes). Resumable: every finished step leaves its JSON
(`summary.json`, `train.json`, `gate.json`, `tables.jsonl`, `bench.json`) and `state.json`; a restart skips finished steps and redoes an
unfinished one. Old generations' shards beyond the window are pruned (their `summary.json` stays). Every step uses `--workers`
processes or threads (default: half the cores). After every step `report.json` and `report.html` are rewritten. A generation is not
started when the wall-clock budget (`--hours`, counted from the first start, kept in `state.json`) would be exceeded by the last
generation's duration.
"""

from __future__ import annotations

import argparse
import html
import json
import os
import random
import shutil
import subprocess
import sys
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import report_page  # noqa: E402
from ti4mcts import ladder as pl  # noqa: E402


def now() -> float:
    return time.time()


class Loop:
    def __init__(self, a: argparse.Namespace):
        self.a = a
        self.root = Path(a.root)
        self.root.mkdir(parents=True, exist_ok=True)
        self.state_path = self.root / "state.json"
        self.state = json.loads(self.state_path.read_text()) if self.state_path.exists() else {}
        self.state.setdefault("started", now())
        self.state.setdefault("best", str(Path(a.init).resolve()))
        self.state.setdefault("best_gen", 0)
        self.state.setdefault("generations", {})
        self.state.setdefault("config", {k: v for k, v in vars(a).items()})
        self.save()

    def save(self) -> None:
        tmp = self.state_path.with_suffix(".tmp")
        tmp.write_text(json.dumps(self.state, indent=1))
        tmp.replace(self.state_path)

    def log(self, msg: str) -> None:
        line = f"[{time.strftime('%H:%M:%S')}] {msg}"
        print(line, flush=True)
        with open(self.root / "loop.log", "a") as f:
            f.write(line + "\n")

    def run(self, cmd: list[str], log: Path, env: dict | None = None) -> None:
        if self.a.bot_version and Path(cmd[0]).name.startswith("mcts_"):
            cmd = [*cmd, "--bot-version", str(self.a.bot_version)]
        self.log("$ " + " ".join(cmd))
        with open(log, "w") as f:
            p = subprocess.run(cmd, stdout=f, stderr=subprocess.STDOUT, env={**os.environ, **(env or {})})
        if p.returncode != 0:
            raise RuntimeError(f"{cmd[0]} failed ({p.returncode}); see {log}")

    def mcts(self, net: str) -> str:
        return f"mcts:net={net},sims={self.a.eval_sims},gumbel=0"

    # --- steps -----------------------------------------------------------------------------------------------------------------

    def bench(self, net: str, out: Path) -> dict:
        if out.exists():
            return json.loads(out.read_text())
        a = self.a
        self.run([str(Path(a.bin) / "mcts_eval"), "--agent", self.mcts(net), "--seeds", str(a.bench_seeds), "--first", str(a.bench_first),
                  "--workers", str(a.workers), "--baseline-cache", str(self.root / "baseline.jsonl"), "--out", str(out) + ".tmp"],
                 out.with_suffix(".log"))
        Path(str(out) + ".tmp").replace(out)
        return json.loads(out.read_text())

    def selfplay(self, k: int, gdir: Path) -> dict:
        sp = gdir / "selfplay"
        done = sp / "summary.json"
        if done.exists():
            return json.loads(done.read_text())
        if sp.exists():
            shutil.rmtree(sp)
        a = self.a
        self.run([str(Path(a.bin) / "mcts_selfplay"), "--net", self.state["best"], "--gen", str(k), "--games", str(a.games),
                  "--first", str(a.sp_first + k * 100_000), "--workers", str(a.workers), "--out", str(sp), "--sims", a.sp_sims,
                  "--full", str(a.sp_full), "--gumbel", str(a.sp_gumbel), "--mix", str(a.mix), "--lambda", str(a.td_lambda),
                  "--per-shard", "20", "--max-secs", str(a.selfplay_minutes * 60), *self.league_args(k)], gdir / "selfplay.log")
        return json.loads(done.read_text())

    def net_of(self, j: int) -> str:
        return str(Path(self.a.init).resolve()) if j == 0 else str(self.root / f"gen{j}" / "net" / "weights.t4w")

    def league(self, k: int) -> list[int]:
        """The league of generation k: earlier generations other than the best (the learner), gen 0 always, the rest drawn by k."""
        pool = [j for j in range(k) if j != self.state["best_gen"] and Path(self.net_of(j)).exists()]
        if len(pool) <= self.a.league_size:
            return pool
        rest = [j for j in pool if j != 0]
        rng = random.Random(1000 + k)
        return sorted(([0] if 0 in pool else []) + rng.sample(rest, self.a.league_size - (1 if 0 in pool else 0)))

    def league_args(self, k: int) -> list[str]:
        g = self.state["generations"].setdefault(str(k), {})
        g.setdefault("league", self.league(k))
        if not g["league"] or self.a.league_frac <= 0:
            return []
        return ["--league", ",".join(self.net_of(j) for j in g["league"]), "--league-frac", str(self.a.league_frac)]

    def imit_search(self, k: int) -> float:
        return self.a.imit_search * max(0.0, 1.0 - (k - 1) / max(1, self.a.imit_anneal))

    def train(self, k: int, gdir: Path) -> dict:
        out = gdir / "net"
        done = out / "train.json"
        if done.exists():
            return json.loads(done.read_text())
        a = self.a
        window = [self.root / f"gen{j}" / "selfplay" for j in range(max(1, k - a.window + 1), k + 1)]
        cmd = [sys.executable, "-m", "ti4mcts.selfplay_train", "--init", self.state["best"], "--selfplay", *map(str, window), "--out", str(out),
               "--samples", str(a.samples), "--ratio", str(a.ratio), "--lr", str(a.lr), "--threads", str(a.workers), "--seed", str(k),
               "--im-held-records", "0", "--im-held-shards", str(a.im_held_shards)]
        if a.imit_by_kind:
            cmd += ["--imit-search-frac", f"{self.imit_search(k):.4f}", "--imit-keep-frac", str(a.imit_keep)]
        else:
            cmd += ["--imit-frac", str(a.imit_frac)]
        if a.imitation:
            cmd += ["--imitation", *a.imitation]
        self.run(cmd, gdir / "train.log", env={"PYTHONPATH": str(HERE), "OMP_NUM_THREADS": str(a.workers)})
        return json.loads(done.read_text())

    def gate(self, k: int, gdir: Path, cand: str) -> dict:
        out = gdir / "gate.json"
        if out.exists():
            return json.loads(out.read_text())
        a = self.a
        self.run([str(Path(a.bin) / "mcts_eval"), "--mode", "gate", "--agent", self.mcts(cand), "--vs", self.mcts(self.state["best"]),
                  "--seeds", str(a.gate_seeds), "--first", str(a.gate_first + k * 1000), "--workers", str(a.workers), "--sprt", "0.5,0.55",
                  *(["--sprt-stop"] if a.gate_sprt_stop else []), "--out", str(out) + ".tmp"], gdir / "gate.log")
        Path(str(out) + ".tmp").replace(out)
        return json.loads(out.read_text())

    def spec_of(self, player: str) -> str:
        return "rule" if player == "rule" else self.mcts(self.net_of(int(player[3:])))

    def tables(self, k: int, gdir: Path) -> list[dict]:
        """The ladder tables of generation k: the candidate, two of the league or the rule bot, one rule bot; seatings cycled."""
        out = gdir / "tables.jsonl"
        done = gdir / "tables.done"
        a = self.a
        if not done.exists() and a.ladder_tables > 0:
            others = [j for j in range(k)]
            rng = random.Random(7000 + k)
            lines = []
            for i in range(a.ladder_tables):
                players = [f"gen{k}", "rule"]
                for _ in range(2):
                    players.append("rule" if rng.random() < a.ladder_rule_share or not others else f"gen{rng.choice(others)}")
                perm = PERMS[i % 24]
                seated = [players[perm[s]] for s in range(4)]
                lines.append({"id": f"g{k}-t{i}", "seed": a.ladder_first + k * 1000 + i, "players": seated, "seats": [self.spec_of(p) for p in seated]})
            src = gdir / "tables.in.jsonl"
            src.write_text("".join(json.dumps(x) + "\n" for x in lines))
            self.run([str(Path(a.bin) / "mcts_tables"), "--tables", str(src), "--out", str(out), "--workers", str(a.workers)], gdir / "tables.log")
            done.write_text("ok")
        if not out.exists():
            return []
        return [json.loads(x) for x in out.read_text().splitlines() if x.strip()]

    def ladder_games(self) -> list[pl.Game]:
        """Every game of the run with a net in it: the benches' agent games, the gates, the ladder tables."""
        games = []
        gen0 = self.root / "gen0" / "bench.json"
        benches = [(0, gen0)] + [(int(k), self.root / f"gen{k}" / "bench.json") for k in self.state["generations"]]
        for k, path in benches:
            if not path.exists():
                continue
            for g in json.loads(path.read_text()).get("games_list", []):
                if g.get("error") or not g.get("places") or not g.get("z"):
                    continue
                players = ["rule"] * 4
                for p in g["places"]:
                    players[p] = f"gen{k}"
                games.append(pl.Game(players, g["z"], g["vp"]))
        for k, gen in self.state["generations"].items():
            gate = self.root / f"gen{k}" / "gate.json"
            best = gen.get("best_before_gen")
            if gate.exists() and best is not None:
                for g in json.loads(gate.read_text()).get("games_list", []):
                    if g.get("error") or not g.get("places") or not g.get("z"):
                        continue
                    players = [f"gen{best}"] * 4
                    for p in g["places"]:
                        players[p] = f"gen{k}"
                    games.append(pl.Game(players, g["z"], g["vp"]))
            tab = self.root / f"gen{k}" / "tables.jsonl"
            if tab.exists():
                for x in tab.read_text().splitlines():
                    if not x.strip():
                        continue
                    t = json.loads(x)
                    if t.get("error") or not t.get("z"):
                        continue
                    games.append(pl.Game(t["players"], t["z"], t["vp"]))
        return games

    def fit_ladder(self) -> dict:
        games = self.ladder_games()
        rep = pl.ladder(games, anchor="rule", boot=self.a.ladder_boot, seed=len(games)) if games else {"players": {}, "games": 0}
        self.state["ladder"] = rep
        return rep

    def prune(self, k: int) -> None:
        for j in range(1, k - self.a.window + 1):
            sp = self.root / f"gen{j}" / "selfplay"
            if not sp.exists():
                continue
            for d in sp.iterdir():
                if d.is_dir():
                    shutil.rmtree(d)

    # --- the loop --------------------------------------------------------------------------------------------------------------

    def generation(self, k: int) -> None:
        g = self.state["generations"].setdefault(str(k), {})
        gdir = self.root / f"gen{k}"
        gdir.mkdir(exist_ok=True)
        t0 = now()
        g["best_before"] = g.get("best_before", self.state["best"])
        g["best_before_gen"] = g.get("best_before_gen", self.state["best_gen"])
        g["selfplay"] = self.selfplay(k, gdir)
        self.save()
        self.report()
        g["train"] = self.train(k, gdir)
        cand = str(gdir / "net" / "weights.t4w")
        g["candidate"] = cand
        self.save()
        gate = self.gate(k, gdir, cand)
        share = gate["win_share"]["share"]
        verdict = gate["sprt"]["verdict"]
        g["gate"] = {"share": share, "wilson95": gate["win_share"]["wilson95"], "games": gate["agent_games"], "verdict": verdict,
                     "decided_after": gate["sprt"]["decided_after"], "llr": gate["sprt"]["llr"], "by_faction": gate.get("by_faction", {}),
                     "seconds": gate.get("seconds")}
        self.save()
        self.report()
        tabs = self.tables(k, gdir)
        g["tables"] = {"games": len(tabs), "errors": sum(1 for t in tabs if t.get("error"))}
        self.save()
        if k % max(1, self.a.bench_every) == 0:
            g["bench"] = self.slim(self.bench(cand, gdir / "bench.json"))
        g["done"] = True
        rep = self.fit_ladder()
        g["ladder"] = {n: rep["players"].get(n) for n in (f"gen{k}", f"gen{g['best_before_gen']}", "rule")}
        if g.get("promoted") is None:
            best_name = f"gen{self.state['best_gen']}"
            vs_best = {"candidate": rep["players"].get(f"gen{k}", {}).get("rating"), "best": rep["players"].get(best_name, {}).get("rating"), "best_gen": self.state["best_gen"]}
            decision = decide(verdict, vs_best)
            g["vs_best"] = vs_best
            g["gate"]["decision"] = decision
            g["promoted"] = decision in ("promoted", "undecided-ladder-better")
            if g["promoted"]:
                self.state["best"] = cand
                self.state["best_gen"] = k
        g["best_after"] = self.state["best"]
        g["seconds"] = g.get("seconds", 0) + now() - t0
        self.save()
        self.prune(k)
        self.report()

    @staticmethod
    def slim(r: dict) -> dict:
        return {k: r[k] for k in ("win_share", "mean_vp", "vp_margin_over_best_rival", "paired", "by_faction", "by_place", "sprt", "games", "errors",
                                  "round_capped", "seconds", "search", "agent") if k in r}

    def main(self) -> None:
        a = self.a
        g0 = self.root / "gen0"
        g0.mkdir(exist_ok=True)
        self.log(f"generation 0: benchmark of the initial net {a.init}")
        self.state["gen0_bench"] = self.slim(self.bench(str(Path(a.init).resolve()), g0 / "bench.json"))
        self.fit_ladder()
        self.save()
        self.report()
        budget = a.hours * 3600
        for k in range(1, a.generations + 1):
            g = self.state["generations"].get(str(k), {})
            if g.get("done") and g.get("promoted") is not None:
                continue
            used = now() - self.state["started"]
            last = [v.get("seconds", 0) for v in self.state["generations"].values() if v.get("done")]
            need = last[-1] if last else (a.selfplay_minutes + 40) * 60
            if used + need > budget and not g.get("selfplay"):
                self.log(f"stop: {used / 3600:.2f} h used, a generation needs about {need / 3600:.2f} h of the {a.hours} h budget")
                break
            self.log(f"generation {k}: best = gen {self.state['best_gen']} ({self.state['best']})")
            self.generation(k)
        self.state["finished"] = now()
        self.save()
        self.report()
        self.log("done")

    # --- report ----------------------------------------------------------------------------------------------------------------

    def curve(self) -> list[dict]:
        """The benchmarked generations (gen 0 and every `--bench-every`-th)."""
        rows = []
        if self.state.get("gen0_bench"):
            rows.append({"gen": 0, "label": "gen 0 (imitation net)", **self.state["gen0_bench"]})
        for k, g in sorted(self.state["generations"].items(), key=lambda kv: int(kv[0])):
            if g.get("bench"):
                rows.append({"gen": int(k), "label": f"gen {k}", **g["bench"], "promoted": g.get("promoted"), "gate": g.get("gate")})
        base = agent_games(self.root / "gen0" / "bench.json")
        for r in rows:
            r["vs_gen0"] = paired_delta(agent_games(self.root / f"gen{r['gen']}" / "bench.json"), base) if r["gen"] > 0 else None
        return rows

    def generations_table(self) -> list[dict]:
        """One row per generation: ladder rating, gate, decision, imitation agreement by kind, self-play and league numbers."""
        lad = self.state.get("ladder", {}).get("players", {})
        rows = [{"gen": 0, "ladder": lad.get("gen0"), "bench": self.state.get("gen0_bench", {}).get("win_share"), "promoted": True}]
        for k, g in sorted(self.state["generations"].items(), key=lambda kv: int(kv[0])):
            tr = g.get("train") or {}
            sp = g.get("selfplay") or {}
            rows.append({"gen": int(k), "ladder": lad.get(f"gen{k}"), "bench": (g.get("bench") or {}).get("win_share"), "bench_by_faction": (g.get("bench") or {}).get("by_faction"),
                         "gate": g.get("gate"), "promoted": g.get("promoted"), "best_before_gen": g.get("best_before_gen"), "vs_best": g.get("vs_best"),
                         "league": g.get("league"), "imit": tr.get("imit_by_kind"),
                         "agreement_before": (tr.get("before") or {}).get("imitation_top1_by_kind"), "agreement_after": (tr.get("after") or {}).get("imitation_top1_by_kind"),
                         "agreement_search_kinds": (tr.get("after") or {}).get("imitation_top1_search_kinds"), "agreement_keep_kinds": (tr.get("after") or {}).get("imitation_top1_keep_kinds"),
                         "selfplay": {x: sp.get(x) for x in ("games", "records", "mixed_tables", "mcts_share_in_mixed", "rule_share_in_mixed", "league_tables",
                                                             "learner_share_in_league", "league_share_in_league", "wins_by_faction", "errors")},
                         "tables": g.get("tables"), "seconds": g.get("seconds")})
        return rows

    def report(self) -> None:
        rep = {"state": self.state, "ladder": self.state.get("ladder"), "generations": self.generations_table(),
               "curve": [{"gen": r["gen"], "win_share": r["win_share"], "paired": r.get("paired"), "mean_vp": r.get("mean_vp"), "vs_gen0": r.get("vs_gen0"),
                          "promoted": r.get("promoted"), "gate": r.get("gate"), "by_faction": r.get("by_faction")} for r in self.curve()]}
        (self.root / "report.json").write_text(json.dumps(rep, indent=1))
        (self.root / "report.html").write_text(page(self.state, self.curve()))


def decide(verdict: str, vs_best: dict) -> str:
    """The promotion rule (lane selfplay-3). The gate's SPRT (candidate vs best head to head over 300 games, 0.5 vs 0.55) decides when it
    can: H1 promotes, H0 rejects. Undecided, the ladder decides: the candidate is promoted iff its Plackett-Luce rating (all the run's
    games: its gate against the best, its ladder tables against the league and the rule bot, the benches) is above the best net's (point
    estimate; ties keep the best). The rule-bot bench is only a sanity check every few generations. Between nets within the noise either
    choice costs little; the H0 branch still blocks a clearly worse head-to-head net."""
    if verdict == "H1":
        return "promoted"
    if verdict == "H0":
        return "rejected"
    c, b = vs_best.get("candidate"), vs_best.get("best")
    return "undecided-ladder-better" if c is not None and b is not None and c > b else "undecided-ladder-kept"


#: The 24 seatings (permutations of 4 places), as the harness cycles them.
PERMS = [p for p in __import__("itertools").permutations(range(4))]


def pct(x: float) -> str:
    return f"{100 * x:.1f} %"


def agent_games(path: Path) -> dict:
    """The agent's win share and VP per bench game, keyed by (seed, place)."""
    if not path.exists():
        return {}
    out = {}
    for g in json.loads(path.read_text()).get("games_list", []):
        if g.get("error") or not g.get("places"):
            continue
        p = g["places"][0]
        out[(g["seed"], p)] = (g["z"][p], g["vp"][p])
    return out


def paired_delta(a: dict, b: dict) -> dict:
    """Mean and 95 % normal half-width of the paired differences of two benches on the same seeds and places."""
    keys = sorted(set(a) & set(b))
    out = {"pairs": len(keys)}
    for i, name in ((0, "delta_win_share"), (1, "delta_vp")):
        d = [a[k][i] - b[k][i] for k in keys]
        n = len(d)
        m = sum(d) / n if n else 0.0
        var = sum((x - m) ** 2 for x in d) / (n - 1) if n > 1 else 0.0
        out[name] = m
        out[name + "_ci95"] = 1.96 * (var / n) ** 0.5 if n else 0.0
    return out


def chart(rows: list[dict]) -> str:
    """Win share vs the rule bot per generation with the Wilson 95 % interval; the 25 % line is the rule bot's own share."""
    if not rows:
        return "<p>No benchmark yet.</p>"
    w, h, l, r, t, b = 640, 260, 48, 16, 16, 36
    gens = [x["gen"] for x in rows]
    gmax = max(1, max(gens))
    hi = max(0.6, max(x["win_share"]["wilson95"][1] for x in rows) + 0.05)
    xs = lambda g: l + (w - l - r) * (g / gmax if gmax else 0.5)  # noqa: E731
    ys = lambda v: t + (h - t - b) * (1 - v / hi)  # noqa: E731
    grid = "".join(f'<line x1="{l}" x2="{w - r}" y1="{ys(v):.1f}" y2="{ys(v):.1f}" class="g"/><text x="{l - 6}" y="{ys(v) + 4:.1f}" class="ax" text-anchor="end">{int(v * 100)} %</text>'
                   for v in [0, 0.1, 0.2, 0.3, 0.4, 0.5, 0.6] if v <= hi)
    base = f'<line x1="{l}" x2="{w - r}" y1="{ys(0.25):.1f}" y2="{ys(0.25):.1f}" class="base"/><text x="{w - r}" y="{ys(0.25) - 5:.1f}" class="ax" text-anchor="end">rule bot 25 %</text>'
    pts = " ".join(f"{xs(x['gen']):.1f},{ys(x['win_share']['share']):.1f}" for x in rows)
    marks = ""
    for x in rows:
        s, (lo, up) = x["win_share"]["share"], x["win_share"]["wilson95"]
        cx = xs(x["gen"])
        marks += (f'<line x1="{cx:.1f}" x2="{cx:.1f}" y1="{ys(lo):.1f}" y2="{ys(up):.1f}" class="ci"/>'
                  f'<circle cx="{cx:.1f}" cy="{ys(s):.1f}" r="4.5" class="pt"><title>gen {x["gen"]}: {pct(s)} ({pct(lo)} to {pct(up)})</title></circle>'
                  f'<text x="{cx:.1f}" y="{h - b + 18}" class="ax" text-anchor="middle">{x["gen"]}</text>')
    return (f'<svg viewBox="0 0 {w} {h}" role="img" aria-label="Win share against three rule bots per generation" style="width:100%;height:auto">'
            f'{grid}{base}<polyline points="{pts}" class="ln"/>{marks}<text x="{(l + w - r) / 2}" y="{h - 4}" class="ax" text-anchor="middle">generation</text></svg>')


CHART_CSS = """
svg .g { stroke: var(--line); stroke-width: 1; } svg .base { stroke: var(--muted); stroke-dasharray: 4 4; stroke-width: 1.2; }
svg .ln { fill: none; stroke: var(--accent); stroke-width: 2; } svg .ci { stroke: var(--accent); stroke-width: 2; opacity: .45; }
svg .pt { fill: var(--accent); stroke: var(--panel); stroke-width: 2; } svg .ax { fill: var(--muted); font: 12px var(--body); }
.chart { background: var(--panel); border: 1px solid var(--line); border-radius: 6px; padding: .75rem; }
"""


def page(state: dict, rows: list[dict]) -> str:
    trs = []
    for x in rows:
        ws, p = x["win_share"], x.get("paired", {})
        gate = x.get("gate") or {}
        g = state["generations"].get(str(x["gen"]), {})
        sp = g.get("selfplay", {})
        tr = (g.get("train") or {}).get("after", {})
        v0 = x.get("vs_gen0")
        vs0_txt = f"{100 * v0['delta_win_share']:+.1f} ± {100 * v0['delta_win_share_ci95']:.1f}" if v0 else "&ndash;"
        lad = state.get("ladder", {}).get("players", {}).get(f"gen{x['gen']}")
        vsb_txt = f"{lad['rating']:+.0f} ({lad['ci95'][0]:+.0f} to {lad['ci95'][1]:+.0f})" if lad else "&ndash;"
        gate_txt = f"{pct(gate['share'])} over {int(gate['games'])} games, {html.escape(gate.get('decision', 'pending'))}" if gate else "&ndash;"
        trs.append(f"<tr><td>{html.escape(x['label'])}</td><td>{pct(ws['share'])} {report_page.bar(ws['share'], 0.25)}</td>"
                   f"<td>{pct(ws['wilson95'][0])} to {pct(ws['wilson95'][1])}</td><td>{100 * p.get('delta_win_share', 0):+.1f} ± {100 * p.get('delta_win_share_ci95', 0):.1f}</td>"
                   f"<td>{p.get('delta_vp', 0):+.2f} ± {p.get('delta_vp_ci95', 0):.2f}</td><td>{vs0_txt}</td><td>{vsb_txt}</td><td>{x.get('mean_vp', 0):.2f}</td><td>{int(ws['games'])}</td>"
                   f"<td>{gate_txt}</td><td>{sp.get('games', '&ndash;')}</td><td>{tr.get('imitation_top1', 0) and pct(tr['imitation_top1']) or '&ndash;'}</td></tr>")
    fac_rows = []
    for x in rows:
        cells = "".join(f"<td>{pct(v['agent']['share'])} <span style='color:var(--muted)'>(rule {pct(v['rule_baseline']['share'])})</span></td>"
                        for _, v in sorted(x.get("by_faction", {}).items()))
        fac_rows.append(f"<tr><td>{html.escape(x['label'])}</td>{cells}</tr>")
    facs = sorted(rows[0].get("by_faction", {}).keys()) if rows else []
    cfg = state.get("config", {})
    status = "finished" if state.get("finished") else "running"
    latest = report_page.eval_section(json.loads((Path(cfg.get("root", ".")) / (f"gen{rows[-1]['gen']}") / "bench.json").read_text())) if rows and (Path(cfg.get("root", ".")) / f"gen{rows[-1]['gen']}" / "bench.json").exists() else ""
    return f"""<title>MCTS Self-Play Curve</title>
<meta name="claude:viewport-fit-sides" content="cover">
<link rel="stylesheet" href="https://fonts.googleapis.com/css2?family=IBM+Plex+Mono&family=IBM+Plex+Sans:wght@400;600&family=IBM+Plex+Sans+Condensed:wght@600&display=swap">
<style>{report_page.CSS}{CHART_CSS}</style>
<main><header style="display:grid;gap:.4rem"><h1>MCTS bot: self-play learning curve</h1>
<p>Twilight Imperium 4p Learn-to-play (Sol, Letnev, Xxcha, Jol-Nar). Each generation's net searches (Gumbel MCTS, {html.escape(str(cfg.get('eval_sims')))}
simulations full/fast, no root noise, determinised roots) at one seat against three rule bots; every seed is played with the agent at each of the four
places and paired with the all-rule-bot game of the same seed. Self-play {html.escape(str(cfg.get('sp_sims')))} simulations, Gumbel scale
{cfg.get('sp_gumbel')}; gating against the best net, SPRT 0.5 vs 0.55 over at most {2 * int(cfg.get('gate_seeds') or 0)} games; an undecided gate is settled
by the paired bench difference against the best net (same seeds and places). Loop {status}; best net: generation {state.get('best_gen')}.</p></header>
<section><h2>Win share against three rule bots</h2><div class="chart">{chart(rows)}</div>
<p>Dots: win share of the agent seat (ties split; games stopped by the round cap go to the most points). Bars: Wilson 95 % intervals. The
dashed line is the share each of four equal players gets.</p></section>
<section><h2>Generations</h2><div class="wrap"><table><tr><th>Net</th><th>Win share</th><th>Wilson 95 %</th><th>Paired Δ pts</th><th>Paired Δ VP</th><th>Δ pts vs gen 0</th>
<th>Ladder rating (rule bot 0)</th><th>Mean VP</th><th>Games</th><th>Gate (cand. share)</th><th>Self-play games</th><th>Imitation top-1</th></tr>{''.join(trs)}</table></div></section>
<section><h2>By faction of the agent seat</h2><div class="wrap"><table><tr><th>Net</th>{''.join(f'<th>{html.escape(f)}</th>' for f in facs)}</tr>{''.join(fac_rows)}</table></div></section>
<section><h2>Ladder (Plackett-Luce, all generations)</h2><div class="wrap"><table><tr><th>Player</th><th>Rating</th><th>95 % (bootstrap)</th><th>Games</th><th>Seats</th><th>Win share</th></tr>{ladder_rows(state)}</table></div></section>
{latest}
</main>"""


def ladder_rows(state: dict) -> str:
    players = state.get("ladder", {}).get("players", {})
    key = lambda n: (-1, 0) if n == "rule" else (0, int(n[3:]) if n[3:].isdigit() else 0)  # noqa: E731
    out = []
    for n in sorted(players, key=key):
        v = players[n]
        ws = v.get("win_share")
        out.append(f"<tr><td>{html.escape(n)}</td><td>{v['rating']:+.0f}</td><td>{v['ci95'][0]:+.0f} to {v['ci95'][1]:+.0f}</td><td>{v['games']}</td><td>{v['seats']}</td>"
                   f"<td>{pct(ws) if ws is not None else '&ndash;'}</td></tr>")
    return "".join(out)


def main() -> None:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    cores = os.cpu_count() or 8
    ap.add_argument("--root", required=True)
    ap.add_argument("--init", required=True, help="the initial net (.t4w): generation 0")
    ap.add_argument("--bin", required=True, help="the directory of mcts_selfplay and mcts_eval")
    ap.add_argument("--imitation", nargs="*", default=[])
    ap.add_argument("--workers", type=int, default=max(1, cores // 2))
    ap.add_argument("--hours", type=float, default=6.0)
    ap.add_argument("--generations", type=int, default=20)
    ap.add_argument("--games", type=int, default=900)
    ap.add_argument("--selfplay-minutes", type=float, default=30.0)
    ap.add_argument("--sp-sims", default="32/8")
    ap.add_argument("--sp-full", type=float, default=0.25)
    ap.add_argument("--sp-gumbel", type=float, default=1.0)
    ap.add_argument("--sp-first", type=int, default=10_000_000)
    ap.add_argument("--mix", type=float, default=0.2)
    ap.add_argument("--td-lambda", type=float, default=0.95)
    ap.add_argument("--window", type=int, default=3)
    ap.add_argument("--samples", type=int, default=200_000)
    ap.add_argument("--ratio", type=float, default=2.0)
    ap.add_argument("--imit-frac", type=float, default=0.25)
    ap.add_argument("--lr", type=float, default=3e-4)
    ap.add_argument("--eval-sims", default="64/16")
    ap.add_argument("--bench-seeds", type=int, default=96)
    ap.add_argument("--bench-first", type=int, default=900_000)
    ap.add_argument("--gate-seeds", type=int, default=150)
    ap.add_argument("--gate-first", type=int, default=800_000)
    ap.add_argument("--bot-version", type=int, default=0, help="the rule bot's version for every binary (0: the shipped one)")
    ap.add_argument("--league-frac", type=float, default=0.35)
    ap.add_argument("--league-size", type=int, default=4)
    ap.add_argument("--imit-by-kind", type=int, default=1, help="1: imitation shares by kind (--imit-search annealed, --imit-keep); 0: --imit-frac")
    ap.add_argument("--imit-search", type=float, default=0.05)
    ap.add_argument("--imit-anneal", type=int, default=5, help="generations over which --imit-search falls linearly to 0 (gen 1 at full)")
    ap.add_argument("--imit-keep", type=float, default=0.05)
    ap.add_argument("--im-held-shards", type=int, default=2)
    ap.add_argument("--gate-sprt-stop", action="store_true")
    ap.add_argument("--ladder-tables", type=int, default=96)
    ap.add_argument("--ladder-first", type=int, default=700_000)
    ap.add_argument("--ladder-rule-share", type=float, default=0.25)
    ap.add_argument("--ladder-boot", type=int, default=200)
    ap.add_argument("--bench-every", type=int, default=2)
    ap.add_argument("--report-only", action="store_true", help="rewrite report.json / report.html from the state and stop")
    a = ap.parse_args()
    a.root = str(Path(a.root).resolve())
    loop = Loop(a)
    if a.report_only:
        loop.report()
    else:
        loop.main()


if __name__ == "__main__":
    main()
