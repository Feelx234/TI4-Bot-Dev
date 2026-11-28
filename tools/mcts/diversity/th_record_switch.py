#!/usr/bin/env python3
"""Switch the UNPLAYED turn-horizon tables of a table list to a RECORDED turn-horizon seat (docs/MCTS_TURNHORIZON_RECORD.md; user 2026-11-19:
"Record fully. But mark so it can be excluded later.").

usage: th_record_switch.py TABLES.jsonl OUT.jsonl [--done RESULTS.jsonl] [--ids-out FILE]

* A table is switched when it has a turn-horizon seat (`th_seat` not null), its seat string has no `fakeopp_record=1` yet and its id is
  not in RESULTS.jsonl (played games stay exactly as they are; without --done every turn-horizon table is switched).
* The switch changes only the record flag, exactly what make_v5e.py --th-record 1 writes for the same table: the seat string gets
  `,fakeopp_record=1`, `th_record` and `recorded[th_seat]` become true, and the new marker `th_recorded: true` is added. Ids, seeds and
  every other field and seat stay as they are (checked line by line before writing).
* Every other line is written byte-identical (same order). Prints a JSON summary.
"""
import argparse, json, sys

REC = ",fakeopp_record=1"


def switch(t: dict) -> dict:
    """The table with a recorded turn-horizon seat (only the record flag differs)."""
    p = t["th_seat"]
    s = t["seats"][p]
    assert "fakeopp=1" in s and "fakeopp_record" not in s, s
    u = dict(t)
    u["seats"] = list(t["seats"]); u["seats"][p] = s + REC
    u["th_record"] = True
    u["recorded"] = list(t["recorded"]); u["recorded"][p] = True
    u["th_recorded"] = True
    return u


def main(argv=None):
    ap = argparse.ArgumentParser()
    ap.add_argument("tables"); ap.add_argument("out"); ap.add_argument("--done"); ap.add_argument("--ids-out")
    a = ap.parse_args(argv)
    done = set()
    if a.done:
        for l in open(a.done):
            try:
                done.add(json.loads(l)["id"])
            except Exception:
                pass
    out, ids, n, th_all, th_played, already = [], [], 0, 0, 0, 0
    for l in open(a.tables):
        n += 1
        if '"th_seat": null' in l or '"th_seat"' not in l:
            out.append(l); continue
        t = json.loads(l)
        if t.get("th_seat") is None:
            out.append(l); continue
        th_all += 1
        if t["id"] in done:
            th_played += 1; out.append(l); continue
        if "fakeopp_record" in t["seats"][t["th_seat"]]:
            already += 1; out.append(l); continue
        u = switch(t)
        diff = {k for k in set(t) | set(u) if t.get(k) != u.get(k)}
        assert diff <= {"seats", "th_record", "recorded", "th_recorded"}, diff
        assert [i for i, (x, y) in enumerate(zip(t["seats"], u["seats"])) if x != y] == [t["th_seat"]]
        out.append(json.dumps(u) + "\n"); ids.append(t["id"])
    assert len(out) == n
    with open(a.out, "w") as f:
        f.writelines(out)
    if a.ids_out:
        with open(a.ids_out, "w") as f:
            f.writelines(i + "\n" for i in ids)
    print(json.dumps({"lines": n, "th_tables": th_all, "th_played_kept": th_played, "already_recorded": already, "switched": len(ids)}))


if __name__ == "__main__":
    sys.exit(main())
