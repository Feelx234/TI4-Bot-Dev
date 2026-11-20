#!/usr/bin/env python3
"""Replace the unplayed tail of a generator table file.
usage: replace_tail.py TABLES RESULTS NEW_TABLES OLD_NEW_TABLES --out OUT
  keeps every table of TABLES whose id is in RESULTS (played; a result line with an error also counts, as the binary's resume does),
  keeps the unplayed tables of TABLES in the original order EXCEPT those whose id is in OLD_NEW_TABLES (the block being replaced),
  appends NEW_TABLES. Refuses if a new id is already played or already in the kept part. Writes OUT (nothing else); prints the counts."""
import argparse, json, re, sys
ap = argparse.ArgumentParser()
ap.add_argument("tables"); ap.add_argument("results"); ap.add_argument("new"); ap.add_argument("old_new"); ap.add_argument("--out", required=True)
a = ap.parse_args()
done = set()
for l in open(a.results):
    m = re.search(r'"id":"([^"]+)"', l)
    if m: done.add(m.group(1))
drop = {json.loads(l)["id"] for l in open(a.old_new)}
new = [l if l.endswith("\n") else l + "\n" for l in open(a.new)]
new_ids = [json.loads(l)["id"] for l in new]
assert len(set(new_ids)) == len(new_ids), "duplicate ids in the new tables"
bad = [i for i in new_ids if i in done]
assert not bad, f"{len(bad)} new ids are already played, e.g. {bad[:3]}"
kept, played, unplayed_kept, dropped = [], 0, 0, 0
for l in open(a.tables):
    i = json.loads(l)["id"]
    if i in done: played += 1; kept.append(l)
    elif i in drop: dropped += 1
    else: unplayed_kept += 1; kept.append(l)
ids_kept = {json.loads(l)["id"] for l in kept}
assert not (set(new_ids) & ids_kept), "a new id is also in the kept tables"
with open(a.out, "w") as f:
    f.writelines(kept); f.writelines(new)
print(f"played kept {played}, unplayed kept {unplayed_kept}, unplayed dropped {dropped}, new {len(new)}; total {len(kept) + len(new)}", file=sys.stderr)
