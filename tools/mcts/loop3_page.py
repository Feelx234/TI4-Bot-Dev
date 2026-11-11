"""The learning-curve page of loop 3 (lane selfplay-3): ladder ratings, rule-bot benchmarks, per-faction and per-kind agreement, run-v3
quality and the policy ablation, as one self-contained HTML file (published as a private Artifact).

    python3 tools/mcts/loop3_page.py --loop /root/deploytmp/mcts-selfplay/loop3 --extra extra.json --out page.html

`extra.json`: {"run_v3": {...held-out summary...}, "greedy": PATH of the mcts_eval report of the greedy net, "ablation": {name: PATH of a
bench report, ...}, "references": [{"label": ..., "share": ...}, ...]}.
"""

from __future__ import annotations

import argparse
import html
import json
import math
from pathlib import Path

FACTIONS = ["sol", "letnev", "jolnar", "xxcha"]
SEARCH_KINDS = ["draft", "menu", "activate", "score", "imperial", "secondary", "research", "construct", "peace", "agent_planet", "agent_infantry"]
KEEP_KINDS = ["move", "closing"]

CSS = """
/* Layout: one reading column of result panels; charts are inline SVG drawn to one scale each. */
:root {
  --bg: #f5f6f8; --panel: #ffffff; --fg: #18202c; --muted: #586274; --line: #dde1e8; --grid: #eceef2;
  --s1: #2a78d6; --s2: #eb6834; --s3: #1baf7a; --s4: #eda100; --ref: #8a93a3; --good: #23864f; --bad: #b8432f;
  --display: "Barlow Semi Condensed", "Arial Narrow", sans-serif; --body: "Source Sans 3", system-ui, sans-serif; --mono: "JetBrains Mono", ui-monospace, monospace;
}
@media (prefers-color-scheme: dark) { :root:not([data-theme="light"]) {
  --bg: #11151b; --panel: #192029; --fg: #e4e8ef; --muted: #9ba5b5; --line: #2b3441; --grid: #222a35;
  --s1: #3987e5; --s2: #d95926; --s3: #199e70; --s4: #c98500; --ref: #7d8696; --good: #5cc48a; --bad: #e88672; color-scheme: dark } }
:root[data-theme="dark"] {
  --bg: #11151b; --panel: #192029; --fg: #e4e8ef; --muted: #9ba5b5; --line: #2b3441; --grid: #222a35;
  --s1: #3987e5; --s2: #d95926; --s3: #199e70; --s4: #c98500; --ref: #7d8696; --good: #5cc48a; --bad: #e88672; color-scheme: dark }
body { background: var(--bg); color: var(--fg); font-family: var(--body); font-size: 16px; line-height: 1.5; }
main { max-width: 62rem; margin: 0 auto; padding-block: 2rem 3rem; padding-left: max(16px, env(safe-area-inset-left, 0px)); padding-right: max(16px, env(safe-area-inset-right, 0px)); display: grid; gap: 2rem; }
header { display: grid; gap: .5rem; }
.eyebrow { font-family: var(--mono); font-size: .75rem; letter-spacing: .08em; text-transform: uppercase; color: var(--muted); }
h1, h2, h3 { font-family: var(--display); font-weight: 600; text-wrap: balance; margin: 0; }
h1 { font-size: 2.1rem; line-height: 1.15; } h2 { font-size: 1.35rem; } h3 { font-size: 1.05rem; }
p { margin: 0; max-width: 68ch; }
.muted { color: var(--muted); }
section { display: grid; gap: .8rem; min-width: 0; }
.panel { background: var(--panel); border: 1px solid var(--line); border-radius: 6px; padding: .9rem 1rem; min-width: 0; }
.wrap { overflow-x: auto; background: var(--panel); border: 1px solid var(--line); border-radius: 6px; }
table { border-collapse: collapse; width: 100%; font-variant-numeric: tabular-nums; font-size: .9rem; }
th, td { padding: .42rem .65rem; text-align: right; border-bottom: 1px solid var(--line); white-space: nowrap; }
th:first-child, td:first-child { text-align: left; }
th { font-family: var(--display); font-weight: 600; color: var(--muted); font-size: .8rem; letter-spacing: .03em; }
tr:last-child td { border-bottom: 0; }
.facts { display: grid; grid-template-columns: repeat(auto-fit, minmax(13rem, 1fr)); gap: .8rem; }
.fact { display: grid; gap: .15rem; }
.fact b { font-family: var(--display); font-size: 1.6rem; font-weight: 600; font-variant-numeric: tabular-nums; }
.fact span { color: var(--muted); font-size: .88rem; }
.legend { display: flex; flex-wrap: wrap; gap: .4rem 1.1rem; font-size: .85rem; color: var(--muted); }
.legend i { display: inline-block; width: .9rem; height: .2rem; border-radius: 2px; vertical-align: middle; margin-right: .35rem; }
svg text { fill: var(--muted); font: 12px var(--body); }
svg .grid { stroke: var(--grid); stroke-width: 1; }
svg .axis { stroke: var(--line); stroke-width: 1; }
svg .ref { stroke: var(--ref); stroke-dasharray: 4 4; stroke-width: 1.2; fill: none; }
.pill { font-family: var(--mono); font-size: .75rem; padding: .05rem .45rem; border-radius: 999px; border: 1px solid var(--line); }
.up { color: var(--good); } .down { color: var(--bad); }
code { font-family: var(--mono); font-size: .85em; }
ul { margin: 0; padding-left: 1.2rem; display: grid; gap: .3rem; max-width: 70ch; }
"""


def esc(x) -> str:
    return html.escape(str(x))


def pct(x, d: int = 1) -> str:
    return "&ndash;" if x is None else f"{100 * x:.{d}f} %"


def chart(series: list[dict], xs: list[int], ylo: float, yhi: float, yfmt, refs: list[tuple[float, str]] = (), xlabel: str = "generation",
          label: str = "", ticks: list[float] | None = None, end_labels: bool = True) -> str:
    """Lines with 95 % interval whiskers. `series`: {name, color, points: {x: (y, lo, hi) or (y,)}}."""
    w, h, l, r, t, b = 680, 280, 58, 110, 14, 40
    xmin, xmax = min(xs), max(xs)
    X = lambda x: l + (w - l - r) * ((x - xmin) / (xmax - xmin) if xmax > xmin else 0.5)  # noqa: E731
    Y = lambda y: t + (h - t - b) * (1 - (y - ylo) / (yhi - ylo))  # noqa: E731
    ticks = ticks or [ylo + (yhi - ylo) * i / 4 for i in range(5)]
    out = [f'<svg viewBox="0 0 {w} {h}" role="img" aria-label="{esc(label)}" style="width:100%;height:auto;display:block">']
    for v in ticks:
        out.append(f'<line x1="{l}" x2="{w - r}" y1="{Y(v):.1f}" y2="{Y(v):.1f}" class="grid"/><text x="{l - 8}" y="{Y(v) + 4:.1f}" text-anchor="end">{yfmt(v)}</text>')
    for x in xs:
        out.append(f'<text x="{X(x):.1f}" y="{h - b + 18}" text-anchor="middle">{x}</text>')
    out.append(f'<text x="{(l + w - r) / 2:.0f}" y="{h - 4}" text-anchor="middle">{esc(xlabel)}</text>')
    for v, name in refs:
        if ylo <= v <= yhi:
            out.append(f'<line x1="{l}" x2="{w - r}" y1="{Y(v):.1f}" y2="{Y(v):.1f}" class="ref"/><text x="{w - r + 6}" y="{Y(v) + 4:.1f}">{esc(name)}</text>')
    for s in series:
        pts = sorted(s["points"].items())
        if not pts:
            continue
        c = s["color"]
        if len(pts) > 1:
            out.append(f'<polyline fill="none" stroke="{c}" stroke-width="2" points="{" ".join(f"{X(x):.1f},{Y(p[0]):.1f}" for x, p in pts)}"/>')
        for x, p in pts:
            if len(p) == 3:
                out.append(f'<line x1="{X(x):.1f}" x2="{X(x):.1f}" y1="{Y(max(ylo, p[1])):.1f}" y2="{Y(min(yhi, p[2])):.1f}" stroke="{c}" stroke-width="2" opacity=".45"/>')
            tip = f"{s['name']}, gen {x}: {yfmt(p[0])}" + (f" ({yfmt(p[1])} to {yfmt(p[2])})" if len(p) == 3 else "")
            out.append(f'<circle cx="{X(x):.1f}" cy="{Y(p[0]):.1f}" r="4.5" fill="{c}" stroke="var(--panel)" stroke-width="2"><title>{esc(tip)}</title></circle>')
        lx, lp = pts[-1]
        if end_labels:
            out.append(f'<text x="{X(lx) + 9:.1f}" y="{Y(lp[0]) + 4:.1f}" style="fill:var(--fg)">{esc(s["name"])}</text>')
    out.append("</svg>")
    return "".join(out)


def legend(items: list[tuple[str, str]]) -> str:
    return '<div class="legend">' + "".join(f'<span><i style="background:{c}"></i>{esc(n)}</span>' for n, c in items) + "</div>"


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("--loop", required=True)
    ap.add_argument("--extra", required=True)
    ap.add_argument("--out", required=True)
    a = ap.parse_args()
    root = Path(a.loop)
    rep = json.loads((root / "report.json").read_text())
    extra = json.loads(Path(a.extra).read_text())
    state = rep["state"]
    gens = rep["generations"]
    lad = (rep.get("ladder") or {}).get("players", {})
    xs = [g["gen"] for g in gens]
    best = state.get("best_gen", 0)

    # Ladder chart.
    lad_pts = {g["gen"]: (g["ladder"]["rating"], *g["ladder"]["ci95"]) for g in gens if g.get("ladder")}
    vals = [v for p in lad_pts.values() for v in p] + [0.0]
    lo, hi = math.floor(min(vals) / 50) * 50 - 25, math.ceil(max(vals) / 50) * 50 + 25
    lad_chart = chart([{"name": "MCTS net", "color": "var(--s1)", "points": lad_pts}], xs, lo, hi, lambda v: f"{v:+.0f}", [(0.0, "rule bot v7")],
                      label="Ladder rating per generation", ticks=[v for v in range(int(lo), int(hi) + 1, 50) if (v - lo) % 50 == 0])

    # Bench chart (benched generations only).
    bench = {r["gen"]: r for r in rep["curve"]}
    b_pts = {k: (r["win_share"]["share"], *r["win_share"]["wilson95"]) for k, r in bench.items()}
    refs = [(x["share"], x["label"]) for x in extra.get("references", [])] + [(0.25, "equal share")]
    bvals = [v for p in b_pts.values() for v in p] + [r[0] for r in refs]
    blo, bhi = max(0.0, math.floor(min(bvals) * 10) / 10 - 0.05), min(1.0, math.ceil(max(bvals) * 10) / 10 + 0.05)
    bench_chart = chart([{"name": "vs 3 rule bots", "color": "var(--s2)", "points": b_pts}], xs, blo, bhi, lambda v: f"{100 * v:.0f} %", refs,
                        label="Win share against three version-7 rule bots")

    # Per-faction bench chart.
    fac_series = []
    for f, c in zip(FACTIONS, ["var(--s1)", "var(--s2)", "var(--s3)", "var(--s4)"]):
        pts = {k: (r["by_faction"][f]["agent"]["share"],) for k, r in bench.items() if f in (r.get("by_faction") or {})}
        fac_series.append({"name": f, "color": c, "points": pts})
    fac_chart = chart(fac_series, xs, 0.0, 1.0, lambda v: f"{100 * v:.0f} %", label="Win share by faction of the MCTS seat")

    # Per-kind agreement chart: search kinds vs keep kinds (after each generation's training).
    agr_s, agr_k = {}, {}
    for g in gens:
        if g["gen"] == 0:
            continue
        if g.get("agreement_search_kinds") is not None:
            agr_s[g["gen"]] = (g["agreement_search_kinds"],)
            agr_k[g["gen"]] = (g["agreement_keep_kinds"],)
    first = next((g for g in gens if g.get("agreement_before")), None)
    if first:
        def grp(d, kinds):
            n = sum(d[k]["n"] for k in kinds if k in d)
            return sum(d[k]["top1"] * d[k]["n"] for k in kinds if k in d) / n if n else None
        agr_s[0] = (grp(first["agreement_before"], SEARCH_KINDS),)
        agr_k[0] = (grp(first["agreement_before"], KEEP_KINDS),)
    av = [p[0] for p in list(agr_s.values()) + list(agr_k.values()) if p[0] is not None]
    alo = math.floor((min(av) if av else 0.5) * 10) / 10 - 0.05
    agr_chart = chart([{"name": "search kinds", "color": "var(--s1)", "points": agr_s}, {"name": "keep kinds", "color": "var(--s3)", "points": agr_k}],
                      xs, max(0.0, alo), 1.0, lambda v: f"{100 * v:.0f} %", label="Top-1 agreement with the rule bot on held-out imitation records")

    # Tables.
    gen_rows = []
    for g in gens:
        L = g.get("ladder")
        gate = g.get("gate") or {}
        imit = g.get("imit") or {}
        b = g.get("bench")
        sp = g.get("selfplay") or {}
        rating = f"{L['rating']:+.0f}" if L else "&ndash;"
        ci = f"{L['ci95'][0]:+.0f} to {L['ci95'][1]:+.0f}" if L else "&ndash;"
        gate_txt = f"{pct(gate.get('share'))} / {int(gate.get('games', 0))}" if gate else "&ndash;"
        tag = " <span class=pill>best</span>" if g["gen"] == best else ""
        gen_rows.append(
            f"<tr><td>gen {g['gen']}{tag}</td><td>{rating}</td><td>{ci}</td><td>{pct(b['share']) if b else '&ndash;'}</td><td>{gate_txt}</td>"
            f"<td>{esc(gate.get('verdict', ''))}</td><td>{esc(gate.get('decision', ''))}</td>"
            f"<td>{pct(imit.get('search_frac')) if imit else '&ndash;'}</td>"
            f"<td>{pct(g.get('agreement_search_kinds'))}</td><td>{pct(g.get('agreement_keep_kinds'))}</td>"
            f"<td>{sp.get('games') or '&ndash;'}</td><td>{pct(sp.get('learner_share_in_league'))}</td></tr>")
    kinds = SEARCH_KINDS + KEEP_KINDS
    kind_rows = []
    for g in gens:
        d = g.get("agreement_after") if g["gen"] > 0 else (first or {}).get("agreement_before")
        if not d:
            continue
        cells = "".join(f"<td>{pct(d[k]['top1']) if k in d else '&ndash;'}</td>" for k in kinds)
        kind_rows.append(f"<tr><td>gen {g['gen']}</td>{cells}</tr>")
    n_row = ""
    if first:
        n_row = "<tr><td class=muted>records</td>" + "".join(f"<td class=muted>{first['agreement_before'].get(k, {}).get('n', '')}</td>" for k in kinds) + "</tr>"
    lad_rows = []
    for name in sorted(lad, key=lambda n: (-1 if n == "rule" else int(n[3:]))):
        v = lad[name]
        lad_rows.append(f"<tr><td>{'rule bot v7' if name == 'rule' else esc(name)}</td><td>{v['rating']:+.0f}</td><td>{v['ci95'][0]:+.0f} to {v['ci95'][1]:+.0f}</td>"
                        f"<td>{v['games']}</td><td>{v['seats']}</td><td>{pct(v.get('win_share'))}</td></tr>")
    fac_rows = []
    for k, r in sorted(bench.items()):
        fac_rows.append(f"<tr><td>gen {k}</td>" + "".join(
            f"<td>{pct(r['by_faction'][f]['agent']['share'])} <span class=muted>({pct(r['by_faction'][f]['rule_baseline']['share'])})</span></td>" if f in r.get("by_faction", {}) else "<td>&ndash;</td>"
            for f in FACTIONS) + "</tr>")
    run3 = extra.get("run_v3_html", "")
    abl = extra.get("ablation_html", "")
    notes = "".join(f"<li>{x}</li>" for x in extra.get("notes", []))
    facts = "".join(f'<div class="fact"><b>{x["value"]}</b><span>{x["label"]}</span></div>' for x in extra.get("facts", []))
    page = f"""<title>MCTS Loop 3 Curve</title>
<meta name="claude:viewport-fit-sides" content="cover">
<link rel="stylesheet" href="https://fonts.googleapis.com/css2?family=Barlow+Semi+Condensed:wght@600&family=JetBrains+Mono&family=Source+Sans+3:wght@400;600&display=swap">
<style>{CSS}</style>
<main>
<header><div class="eyebrow">Twilight Imperium 4p Learn-to-play · Sol, Letnev, Xxcha, Jol-Nar · rule bot version 7</div>
<h1>MCTS self-play, loop 3</h1>
<p class="muted">{extra.get("intro", "")}</p></header>
<section class="facts panel">{facts}</section>
<section><h2>Ladder rating</h2>
<p>Plackett-Luce ratings from the finishing order of every game with a net in it (gates, league tables, benchmarks), on the Elo scale with the rule bot at 0. Whiskers: bootstrap 95 % over games. At a 4-player table +200 means about a 51 % win chance against three rule bots (equal strength: 25 %).</p>
<div class="panel">{lad_chart}</div>
<div class="wrap"><table><tr><th>Player</th><th>Rating</th><th>95 %</th><th>Games</th><th>Seats</th><th>Seat win share</th></tr>{''.join(lad_rows)}</table></div></section>
<section><h2>Against three rule bots</h2>
<p>The sanity benchmark (every second generation and gen 0): the net searching at one seat, 64/16 simulations, all 24 seatings, 384 games. Whiskers: Wilson 95 %. Dashed lines are earlier runs against version-6 rule bots, for orientation only.</p>
<div class="panel">{bench_chart}</div>
<h3>By faction of the MCTS seat</h3>
<div class="panel">{fac_chart}{legend([(f, c) for f, c in zip(FACTIONS, ["var(--s1)", "var(--s2)", "var(--s3)", "var(--s4)"])])}</div>
<div class="wrap"><table><tr><th>Net</th>{''.join(f'<th>{f} (rule bot on that seat)</th>' for f in FACTIONS)}</tr>{''.join(fac_rows)}</table></div></section>
<section><h2>Agreement with the rule bot by kind</h2>
<p>Top-1 agreement on held-out imitation records (version-7 labels). The search-decided kinds lose their imitation share over the generations, so a drop there is intended; the keep kinds (unit moves, closing) keep 5 % and should hold.</p>
<div class="panel">{agr_chart}{legend([("search kinds", "var(--s1)"), ("keep kinds", "var(--s3)")])}</div>
<div class="wrap"><table><tr><th>Net</th>{''.join(f'<th>{k}</th>' for k in kinds)}</tr>{''.join(kind_rows)}{n_row}</table></div></section>
<section><h2>Generations</h2>
<div class="wrap"><table><tr><th>Net</th><th>Ladder</th><th>95 %</th><th>Bench</th><th>Gate share / games</th><th>SPRT</th><th>Decision</th><th>Imitation share (search)</th><th>Agree (search)</th><th>Agree (keep)</th><th>Self-play games</th><th>Learner vs league</th></tr>{''.join(gen_rows)}</table></div></section>
{run3}
{abl}
<section><h2>Reading</h2><ul>{notes}</ul></section>
</main>"""
    Path(a.out).write_text(page)


if __name__ == "__main__":
    main()
