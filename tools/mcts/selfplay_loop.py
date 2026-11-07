"""The AlphaZero-style self-play loop with gating (lane L8, docs/L8_RESUME.md; plan docs/MCTS_BOT_PLAN.md 4.2-4.3). CPU only.

    /root/mcts-venv/bin/python tools/mcts/selfplay_loop.py --root /root/deploytmp/mcts-selfplay/loop1 --init run-v1/weights.t4w \
        --bin /root/deploytmp/l8-target/gate --imitation /root/deploytmp/mcts-data/v1 [--hours 6] [--workers 4]

Generation 0 is the initial (imitation) net: benchmarked against the rule bot first. Generation k = 1, 2, ...:

1. **self-play** (`mcts_selfplay`): `--games` games (time-boxed by `--selfplay-minutes`) with the best net at every searching seat
   (`--sp-sims`, Gumbel scale `--sp-gumbel`, 20 % of the tables with 1-2 rule bots), shards in `gen<k>/selfplay`;
2. **train** (`ti4mcts.selfplay_train`): net_{k} = the best net trained on the last `--window` generations' shards mixed with the
   imitation data (`--imit-frac`); `gen<k>/net/weights.t4w`;
3. **gate** (`mcts_eval --mode gate`): the candidate at two seats against the best at the other two, swapped, all 24 seatings over
   the seeds, SPRT 0.5 vs 0.55 with an early stop, at most `--gate-seeds` seeds (150: 300 games);
4. **benchmark** (`mcts_eval` bench, fixed seeds `--bench-first`.. for every generation, the all-rule-bot baselines cached): the
   candidate at each of the four places against three rule bots (win share with Wilson 95 %, paired Δ win share and Δ VP, per
   faction), evaluation settings `--eval-sims`, no Gumbel noise;
5. **decision** (`decide`): H1 promotes, H0 rejects; undecided, the candidate is promoted iff its bench beats the best net's bench on the
   same seeds and places (paired Δ win share > 0): `undecided-bench-better` / `undecided-bench-kept`.

Resumable: every finished step leaves its JSON (`summary.json`, `train.json`, `gate.json`, `bench.json`) and `state.json`; a restart skips
finished steps and redoes an unfinished one. Old generations' shards beyond the window are pruned (their `summary.json` stays). Every
step uses `--workers` processes or threads (default: half the cores). After every step `report.json` and `report.html` are rewritten.
A generation is not started when the wall-clock budget (`--hours`, counted from the first start, kept in `state.json`) would be exceeded
by the last generation's duration.
"""

from __future__ import annotations

import argparse
import html
import json
import os
import shutil
import subprocess
import sys
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import report_page  # noqa: E402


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
                  "--per-shard", "20", "--max-secs", str(a.selfplay_minutes * 60)], gdir / "selfplay.log")
        return json.loads(done.read_text())

    def train(self, k: int, gdir: Path) -> dict:
        out = gdir / "net"
        done = out / "train.json"
        if done.exists():
            return json.loads(done.read_text())
        a = self.a
        window = [self.root / f"gen{j}" / "selfplay" for j in range(max(1, k - a.window + 1), k + 1)]
        cmd = [sys.executable, "-m", "ti4mcts.selfplay_train", "--init", self.state["best"], "--selfplay", *map(str, window), "--out", str(out),
               "--samples", str(a.samples), "--ratio", str(a.ratio), "--imit-frac", str(a.imit_frac), "--lr", str(a.lr), "--threads", str(a.workers),
               "--seed", str(k)]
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
                  "--sprt-stop", "--out", str(out) + ".tmp"], gdir / "gate.log")
        Path(str(out) + ".tmp").replace(out)
        return json.loads(out.read_text())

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
        # The candidate's bench comes before the decision: an undecided gate is settled by it (see `decide`).
        g["bench"] = self.slim(self.bench(cand, gdir / "bench.json"))
        if g.get("promoted") is None:
            best_bench = self.root / f"gen{self.state['best_gen']}" / "bench.json"
            vs_best = paired_delta(agent_games(gdir / "bench.json"), agent_games(best_bench))
            decision = decide(verdict, vs_best)
            g["vs_best"] = {**vs_best, "best_gen": self.state["best_gen"]}
            g["gate"]["decision"] = decision
            g["promoted"] = decision in ("promoted", "undecided-bench-better")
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
        self.save()
        self.report()
        budget = a.hours * 3600
        for k in range(1, a.generations + 1):
            g = self.state["generations"].get(str(k), {})
            if g.get("bench"):
                continue
            used = now() - self.state["started"]
            last = [v.get("seconds", 0) for v in self.state["generations"].values() if v.get("bench")]
            need = last[-1] if last else (a.selfplay_minutes + 30) * 60
            if used + need > budget and not g:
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

    def report(self) -> None:
        rep = {"state": self.state, "curve": [{"gen": r["gen"], "win_share": r["win_share"], "paired": r.get("paired"), "mean_vp": r.get("mean_vp"), "vs_gen0": r.get("vs_gen0"),
                                               "promoted": r.get("promoted"), "gate": r.get("gate"), "by_faction": r.get("by_faction")} for r in self.curve()]}
        (self.root / "report.json").write_text(json.dumps(rep, indent=1))
        (self.root / "report.html").write_text(page(self.state, self.curve()))


def decide(verdict: str, vs_best: dict) -> str:
    """The promotion rule (docs/L8_2_RESUME.md). The gate's SPRT (candidate vs best head to head, 0.5 vs 0.55) decides when it can: H1
    promotes, H0 rejects. Undecided at the cap (most gates: a true 52 % needs thousands of games), the rule-bot bench decides: the
    candidate is promoted iff its win share against three rule bots beats the best net's on the very same seeds and places (paired
    difference of the two benches > 0, point estimate). Why this and not the gate's point estimate: the bench is the target (strength
    against the rule bot), its paired difference over 384 pairs is less noisy (about ±6 pts) than an undecided 300-game gate share (±5.7
    pts around a share that the SPRT already called indistinguishable), and both nets' benches are on disk (no extra games). Between nets
    within the noise either choice costs little; the H0 branch still blocks a clearly worse head-to-head net. Ties keep the best."""
    if verdict == "H1":
        return "promoted"
    if verdict == "H0":
        return "rejected"
    return "undecided-bench-better" if vs_best.get("pairs", 0) > 0 and vs_best["delta_win_share"] > 0 else "undecided-bench-kept"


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
        vb = g.get("vs_best")
        vsb_txt = f"{100 * vb['delta_win_share']:+.1f} ± {100 * vb['delta_win_share_ci95']:.1f} (gen {vb['best_gen']})" if vb else "&ndash;"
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
<th>Δ pts vs best (decides an undecided gate)</th><th>Mean VP</th><th>Games</th><th>Gate (cand. share)</th><th>Self-play games</th><th>Imitation top-1</th></tr>{''.join(trs)}</table></div></section>
<section><h2>By faction of the agent seat</h2><div class="wrap"><table><tr><th>Net</th>{''.join(f'<th>{html.escape(f)}</th>' for f in facs)}</tr>{''.join(fac_rows)}</table></div></section>
{latest}
</main>"""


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
