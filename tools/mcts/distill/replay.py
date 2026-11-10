#!/usr/bin/env python3
"""replay.py: for every scaling row played by the START net at 256/64 or more whose games were not all recorded, write
/root/deploytmp/distill/replay/<row>.jsonl (the unrecorded tables, same id / seed / place / seats, so the games are identical) and add a manifest entry
'<row>-replay' to scaling/manifest.json (shards go to scaling/<row>-replay). Prints the rows."""
import glob, json, os
D = "/root/deploytmp/mcts-scaling"
R = "/root/deploytmp/mcts-data/distill"
START = "/root/deploytmp/mcts-selfplay/loop3-mean/gen2/net/weights.t4w"
os.makedirs("/root/deploytmp/distill/replay", exist_ok=True)
mp = f"{R}/scaling/manifest.json"
man = json.load(open(mp))
out = {}
for tf in sorted(glob.glob(f"{D}/tables/*.jsonl")):
    row = os.path.basename(tf)[:-6]
    tables = [json.loads(l) for l in open(tf) if l.strip()]
    if not tables:
        continue
    t0 = tables[0]
    spec = t0["seats"][t0["place"]]
    if not spec.startswith("mcts:") or f"net={START}" not in spec or len({s for s in t0["seats"] if s.startswith("mcts:")}) != 1 or sum(s.startswith("mcts:") for s in t0["seats"]) != 1:
        continue
    if not any(f"sims={s}" in spec for s in ("256/64", "1024/256", "4096/1024")):
        continue
    res = f"{D}/results/{row}.jsonl"
    done = {}
    if os.path.exists(res):
        for l in open(res):
            r = json.loads(l)
            if "z" in r and not r.get("error"):
                done[r["id"]] = r
    recorded = {i for i, r in done.items() if "records" in r}
    todo = [t for t in tables if t["id"] not in recorded and t["id"] in done]
    if not todo:
        continue
    with open(f"/root/deploytmp/distill/replay/{row}.jsonl", "w") as f:
        for t in todo:
            f.write(json.dumps(t) + "\n")
    man[f"{row}-replay"] = {"spec": spec, "net": START, "seeds": [min(t["seed"] for t in todo), max(t["seed"] for t in todo)], "n": len(todo),
                            "table_file": f"/root/deploytmp/distill/replay/{row}.jsonl", "results": f"/root/deploytmp/distill/replay/{row}.results.jsonl",
                            "shards": f"{R}/scaling/{row}-replay", "rule_bot_version": 7, "note": "replay (same ids, seeds, places) of games played before recording existed"}
    out[row] = len(todo)
json.dump(man, open(mp, "w"), indent=1)
print(json.dumps(out))
