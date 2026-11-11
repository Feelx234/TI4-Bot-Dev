"""The mean vs attention pooling self-play A/B page (lane selfplay-3): both loop arms side by side, the common re-score, the cross gate, the
policy ablation and run-v3, as one self-contained HTML file (published as a private Artifact).

    python3 tools/mcts/ab_page.py --ab ab.json --out page.html

`ab.json` is assembled by the lane (paths and numbers): see `docs/MCTS_SELFPLAY3_RESUME.md`.
"""

from __future__ import annotations

import argparse
import json
import math
from pathlib import Path

from loop3_page import CSS, FACTIONS, KEEP_KINDS, SEARCH_KINDS, chart, esc, legend, pct

ARMS = [("mean", "Mean pooling", "var(--s1)", -0.05), ("attn", "Attention pooling", "var(--s2)", 0.05)]


def fnum(x, d: int = 3) -> str:
    return "&ndash;" if x is None else f"{x:.{d}f}"


def signed(x, h=None, d: int = 1, scale: float = 100.0) -> str:
    if x is None:
        return "&ndash;"
    s = f"{scale * x:+.{d}f}"
    return s + (f" ± {scale * h:.{d}f}" if h is not None else "")


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("--ab", required=True)
    ap.add_argument("--out", required=True)
    a = ap.parse_args()
    ab = json.loads(Path(a.ab).read_text())
    reps = {k: json.loads((Path(ab["loops"][k]) / "report.json").read_text()) for k, *_ in ARMS}
    gens = sorted({g["gen"] for r in reps.values() for g in r["generations"]})

    # Ladder per arm (each anchored at the same rule bot).
    series, vals = [], [0.0]
    for k, name, c, dx in ARMS:
        lad = reps[k]["ladder"]["players"]
        pts = {g + dx: (lad[f"gen{g}"]["rating"], *lad[f"gen{g}"]["ci95"]) for g in gens if f"gen{g}" in lad}
        vals += [v for p in pts.values() for v in p]
        series.append({"name": name, "color": c, "points": pts})
    lo, hi = math.floor(min(vals) / 50) * 50, math.ceil(max(vals) / 50) * 50 + 25
    lad_chart = chart(series, gens, lo, hi, lambda v: f"{v:+.0f}", [(0.0, "rule bot v7")], label="Ladder rating per generation, both arms",
                      ticks=list(range(int(lo), int(hi) + 1, 50)), end_labels=False)

    # Bench per arm.
    series, bv = [], [0.25]
    for k, name, c, dx in ARMS:
        pts = {x["gen"] + dx: (x["win_share"]["share"], *x["win_share"]["wilson95"]) for x in reps[k]["curve"]}
        bv += [v for p in pts.values() for v in p]
        series.append({"name": name, "color": c, "points": pts})
    refs = [(x["share"], x["label"]) for x in ab.get("references", [])]
    bv += [r[0] for r in refs]
    blo, bhi = math.floor(min(bv) * 10) / 10, math.ceil(max(bv) * 10) / 10
    bench_chart = chart(series, gens, blo, bhi, lambda v: f"{100 * v:.0f} %", refs, label="Win share against three version-7 rule bots",
                        ticks=[round(blo + 0.1 * i, 2) for i in range(int(round((bhi - blo) / 0.1)) + 1)], end_labels=False)

    # Common re-score: value CE vs TD and policy CE vs search, per arm and generation.
    rs = ab["rescore"]["nets"]
    def rs_series(key):
        out, vv = [], []
        for k, name, c, dx in ARMS:
            pts = {g + dx: (rs[f"{k}-gen{g}"][key],) for g in gens if f"{k}-gen{g}" in rs}
            vv += [p[0] for p in pts.values()]
            out.append({"name": name, "color": c, "points": pts})
        return out, vv
    s_v, vv = rs_series("value_ce_vs_td")
    vlo, vhi = math.floor(min(vv) * 50) / 50 - 0.01, math.ceil(max(vv) * 50) / 50 + 0.01
    val_chart = chart(s_v, gens, vlo, vhi, lambda v: f"{v:.2f}", label="Value CE against the TD target, common held-out self-play set", end_labels=False)
    s_p, pv = rs_series("policy_ce_vs_search")
    plo, phi = math.floor(min(pv) * 10) / 10 - 0.05, math.ceil(max(pv) * 10) / 10 + 0.05
    pol_chart = chart(s_p, gens, plo, phi, lambda v: f"{v:.2f}", label="Policy CE against the search target, common held-out self-play set", end_labels=False)

    rs_rows = []
    for k, name, *_ in ARMS:
        for g in gens:
            x = rs.get(f"{k}-gen{g}")
            if not x:
                continue
            rs_rows.append(f"<tr><td>{esc(name)}, gen {g}</td><td>{fnum(x['value_ce_vs_td'])}</td><td>{fnum(x['value_ce_vs_outcome'])}</td><td>{fnum(x['policy_ce_vs_search'])}</td>"
                           f"<td>{pct(x['top1_vs_search'])}</td><td>{pct(x['imitation_top1_search_kinds'])}</td><td>{pct(x['imitation_top1_keep_kinds'])}</td></tr>")

    # Generations per arm.
    gen_rows = []
    for k, name, *_ in ARMS:
        r = reps[k]
        lad = r["ladder"]["players"]
        bench = {x["gen"]: x for x in r["curve"]}
        for g in r["generations"]:
            L = lad.get(f"gen{g['gen']}")
            gate = g.get("gate") or {}
            b = bench.get(g["gen"])
            sp = g.get("selfplay") or {}
            gen_rows.append(
                f"<tr><td>{esc(name)}, gen {g['gen']}</td><td>{L['rating']:+.0f} ({L['ci95'][0]:+.0f} to {L['ci95'][1]:+.0f})</td>"
                f"<td>{pct(b['win_share']['share']) if b else '&ndash;'}</td>"
                f"<td>{(pct(gate['share']) + ' over ' + str(int(gate['games']))) if gate else '&ndash;'}</td><td>{esc(gate.get('decision', '')) if gate else ''}</td>"
                f"<td>{sp.get('games') or '&ndash;'}</td><td>{sp.get('records') or '&ndash;'}</td></tr>")

    fac_rows = []
    for k, name, *_ in ARMS:
        for x in reps[k]["curve"]:
            fac_rows.append(f"<tr><td>{esc(name)}, gen {x['gen']}</td>" + "".join(
                f"<td>{pct(x['by_faction'][f]['agent']['share'])}</td>" for f in FACTIONS) + "</tr>")
    base = reps["mean"]["curve"][0]["by_faction"]
    fac_rows.append("<tr><td class=muted>rule bot on that seat</td>" + "".join(f"<td class=muted>{pct(base[f]['rule_baseline']['share'])}</td>" for f in FACTIONS) + "</tr>")

    kinds = SEARCH_KINDS + KEEP_KINDS
    kind_rows = []
    for k, name, *_ in ARMS:
        for g in gens:
            x = rs.get(f"{k}-gen{g}")
            if x:
                d = x["imitation_top1_by_kind"]
                kind_rows.append(f"<tr><td>{esc(name)}, gen {g}</td>" + "".join(f"<td>{pct(d[q]['top1']) if q in d else '&ndash;'}</td>" for q in kinds) + "</tr>")

    v3 = ab["run_v3"]
    v3_rows = "".join(f"<tr><td>{esc(lbl)}</td><td>{v3['mean'][key]}</td><td>{v3['attn'][key]}</td></tr>" for lbl, key in v3["rows"])
    cg = ab["cross_gate"]
    abl = ab["ablation"]
    facts = "".join(f'<div class="fact"><b>{x["value"]}</b><span>{x["label"]}</span></div>' for x in ab["facts"])
    notes = "".join(f"<li>{x}</li>" for x in ab["notes"])
    page = f"""<title>Mean vs Attention Pooling</title>
<meta name="claude:viewport-fit-sides" content="cover">
<link rel="stylesheet" href="https://fonts.googleapis.com/css2?family=Barlow+Semi+Condensed:wght@600&family=JetBrains+Mono&family=Source+Sans+3:wght@400;600&display=swap">
<style>{CSS}</style>
<main>
<header><div class="eyebrow">TI4 MCTS bot · loop 3 · 4p Learn-to-play · rule bot version 7</div>
<h1>Mean vs attention pooling under self-play</h1>
<p class="muted">{ab["intro"]}</p></header>
<section class="facts panel">{facts}</section>
<section><h2>Ladder rating</h2>
<p>Plackett-Luce ratings from the finishing order of every game with a net in it, on the Elo scale with the rule bot at 0; each arm has its own ladder (its gates, league tables and benchmarks), anchored at the same rule bot. Whiskers: bootstrap 95 % over games.</p>
<div class="panel">{lad_chart}{legend([(n, c) for _, n, c, _ in ARMS])}</div></section>
<section><h2>Against three rule bots</h2>
<p>The net searching at one seat (64/16 simulations, no root noise), all 24 seatings, 384 games on the same seeds for every net; benchmarked at gen 0 and gen 2. Whiskers: Wilson 95 %. Dashed: earlier runs against version-6 rule bots, for orientation.</p>
<div class="panel">{bench_chart}{legend([(n, c) for _, n, c, _ in ARMS])}</div>
<div class="wrap"><table><tr><th>Net</th>{''.join(f'<th>{f}</th>' for f in FACTIONS)}</tr>{''.join(fac_rows)}</table></div></section>
<section><h2>Cross gate</h2>
<p>{cg["text"]}</p></section>
<section><h2>Held-out losses on one common set</h2>
<p>{esc(ab["rescore_text"])}</p>
<div class="panel"><h3>Value CE vs the TD target (lower is better)</h3>{val_chart}{legend([(n, c) for _, n, c, _ in ARMS])}</div>
<div class="panel"><h3>Policy CE vs the search target (lower is better)</h3>{pol_chart}{legend([(n, c) for _, n, c, _ in ARMS])}</div>
<div class="wrap"><table><tr><th>Net</th><th>Value CE vs TD</th><th>Value CE vs outcome</th><th>Policy CE vs search</th><th>Top-1 vs search</th><th>Rule-bot agreement, search kinds</th><th>Rule-bot agreement, keep kinds</th></tr>{''.join(rs_rows)}</table></div></section>
<section><h2>Agreement with the rule bot by kind</h2>
<p>Top-1 on held-out imitation records (version-7 labels). The search-decided kinds lose their imitation share (5 % falling towards 0), so a drop there is intended; the keep kinds (unit moves, closing) keep 5 %, and their drop is a warning: the default search also decides unit moves (at half budget), so the self-play targets outweigh the imitation share.</p>
<div class="wrap"><table><tr><th>Net</th>{''.join(f'<th>{q}</th>' for q in kinds)}</tr>{''.join(kind_rows)}</table></div></section>
<section><h2>Generations</h2>
<div class="wrap"><table><tr><th>Net</th><th>Ladder (95 %)</th><th>Bench</th><th>Gate vs best</th><th>Decision</th><th>Self-play games</th><th>Records</th></tr>{''.join(gen_rows)}</table></div></section>
<section><h2>Imitation pretraining (run-v3)</h2>
<p>{esc(v3["text"])}</p>
<div class="wrap"><table><tr><th></th><th>Mean</th><th>Attention</th></tr>{v3_rows}</table></div></section>
<section><h2>Does the net's policy add anything?</h2>
<p>{abl["text"]}</p>
<div class="wrap"><table><tr><th>Search prior (value: the run-v3 mean net)</th><th>Win share</th><th>Wilson 95 %</th><th>Paired Δ vs rule bot</th><th>Xxcha</th><th>Sol</th></tr>{abl["rows"]}</table></div></section>
<section><h2>Reading</h2><ul>{notes}</ul></section>
</main>"""
    Path(a.out).write_text(page)


if __name__ == "__main__":
    main()
