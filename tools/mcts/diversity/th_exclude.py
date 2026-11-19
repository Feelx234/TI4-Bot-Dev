#!/usr/bin/env python3
"""The exclusion list of the recorded turn-horizon seats (docs/MCTS_TURNHORIZON_RECORD.md).

usage: th_exclude.py [RESULTS.jsonl ...] [--out FILE] [--all-th]
  defaults: RESULTS = /root/deploytmp/diversity/v5d/results.jsonl, --out = /root/deploytmp/diversity/v5d/th_recorded_games.txt

Scans the result lines for games whose turn-horizon seat WROTE records: `th_seat` not null and that seat in `recorded_seats` (the
binary's own list; `th_recorded: true` from the table is cross-checked: a line that claims it without the seat in `recorded_seats` is
counted as a mismatch and still listed). Games with an error wrote no shard and are skipped. `--all-th` lists every turn-horizon game
(recorded or not; harmless for the unrecorded ones).

Writes `SEED SEAT ID` per line (sorted by seed, written atomically), the format `TI4_SD_EXCLUDE` reads (tools/mcts/ti4mcts/thexclude.py):
a training run with `TI4_SD_EXCLUDE=FILE` drops exactly those seats' records; the other seats of the same games stay. Re-run it before a
training run to cover the games played since (idempotent). Prints a JSON summary.
"""
import argparse, json, os, sys

V = "/root/deploytmp/diversity/v5d"


def scan(paths, all_th=False):
    out, stats = {}, {"lines": 0, "th_games": 0, "th_recorded": 0, "th_unrecorded": 0, "errors_skipped": 0, "flag_mismatch": 0}
    for p in paths:
        for l in open(p):
            if '"th_seat"' not in l or '"th_seat":null' in l.replace(" ", ""):
                stats["lines"] += 1; continue
            stats["lines"] += 1
            try:
                r = json.loads(l)
            except Exception:
                continue
            ts = r.get("th_seat")
            if ts is None:
                continue
            stats["th_games"] += 1
            if r.get("error"):
                stats["errors_skipped"] += 1; continue
            rec = ts in (r.get("recorded_seats") or [])
            if bool(r.get("th_recorded")) != rec:
                stats["flag_mismatch"] += 1
            if rec or r.get("th_recorded"):
                stats["th_recorded"] += 1
            else:
                stats["th_unrecorded"] += 1
                if not all_th:
                    continue
            out[(int(r["seed"]), int(ts))] = r["id"]
    return out, stats


def main(argv=None):
    ap = argparse.ArgumentParser()
    ap.add_argument("results", nargs="*", default=[f"{V}/results.jsonl"])
    ap.add_argument("--out", default=f"{V}/th_recorded_games.txt")
    ap.add_argument("--all-th", action="store_true")
    a = ap.parse_args(argv)
    out, stats = scan(a.results, a.all_th)
    tmp = a.out + ".tmp"
    with open(tmp, "w") as f:
        f.write("# seed seat id: recorded turn-horizon seats (tools/mcts/diversity/th_exclude.py); TI4_SD_EXCLUDE=<this file> drops their records\n")
        f.writelines(f"{s} {t} {i}\n" for (s, t), i in sorted(out.items()))
    os.replace(tmp, a.out)
    stats["listed"] = len(out); stats["out"] = a.out
    print(json.dumps(stats))


if __name__ == "__main__":
    sys.exit(main())
