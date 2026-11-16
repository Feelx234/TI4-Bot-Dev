#!/usr/bin/env python3
"""docs/MCTS_U256GEN.md: matched tables for the u256 generation test.

    make_u256.py N [--pick-seed 0]

Control pool: the v5b games played with teacher W5f (table field teacher=w5f, 13-kind layout, feature version 5, 64/16 + adaptive half,
rule bot version 8), not held out (seed % 20 != 19), finished. N of them are picked at random (fixed RNG): they ARE arm C's games.
Arm U tables are 1:1 copies of the picked tables (same seats, xp, place, cells, sched tag) with a new seed (8,600,000+, no seed % 20 == 19)
and every net seat (any net of the mix, W5f and the minor teacher cells) that searched at sims=64/16 (with or without the adaptive kb=
keys) raised to sims=256/64 without kb= (the sweep's u256 arm); seats at 256/64 or 16/4 and rule seats are unchanged.
Writes /root/deploytmp/u256gen/{tables.jsonl, control_ids.txt, control_seeds.txt, control_adaptive_seeds.txt}.
"""
import json, os, random, re, sys
V5B = "/root/deploytmp/diversity/v5b"; OUT = "/root/deploytmp/u256gen"
W5F = "/root/deploytmp/reach/nets/reach-w5f/weights.t4w"
SEED0 = 8_600_000


def raise_seat(s):
    """Any net seat at 64/16 (any net, any wrapper: goal(...):, greedy hybrid) -> sims=256/64, kb= keys dropped."""
    m = re.search(r"mcts:net=[^,]+,[^:]*$", s)
    if not m or ",sims=64/16," not in m.group(0) + ",":
        return s, False
    body = m.group(0)
    parts = [p for p in body.split(",") if not p.startswith("kb=")]
    parts = ["sims=256/64" if p == "sims=64/16" else p for p in parts]
    return s[:m.start()] + ",".join(parts), True


def main():
    n = int(sys.argv[1]); pick = int(sys.argv[sys.argv.index("--pick-seed") + 1]) if "--pick-seed" in sys.argv else 0
    os.makedirs(OUT, exist_ok=True)
    tab = {}
    for l in open(f"{V5B}/tables.jsonl"):
        t = json.loads(l); tab[t["id"]] = t
    pool = []
    for l in open(f"{V5B}/results.jsonl"):
        r = json.loads(l); t = tab.get(r["id"])
        if not t or t.get("teacher") != "w5f" or r["seed"] % 20 == 19 or r.get("error") or not r.get("finished", True):
            continue
        if not os.path.isdir(f"{V5B}/shards") or r.get("records", 1) == 0:
            continue
        pool.append(t)
    pool.sort(key=lambda t: t["seed"])
    rng = random.Random(pick); picked = rng.sample(pool, n)
    rows, seed, raised = [], SEED0, 0
    for i, t in enumerate(picked):
        while seed % 20 == 19: seed += 1
        seats, ch = [], 0
        for s in t["seats"]:
            s2, c = raise_seat(s); seats.append(s2); ch += c
        raised += ch
        rows.append(dict(t, id=f"u256-{seed}", seed=seed, seats=seats, teacher="w5f-u256", template=t["id"], raised=ch))
        seed += 1
    open(f"{OUT}/tables.jsonl", "w").writelines(json.dumps(r) + "\n" for r in rows)
    open(f"{OUT}/control_ids.txt", "w").write("".join(t["id"] + "\n" for t in picked))
    open(f"{OUT}/control_seeds.txt", "w").write(" ".join(str(t["seed"]) for t in picked))
    open(f"{OUT}/control_adaptive_seeds.txt", "w").write(" ".join(str(t["seed"]) for t in picked if t.get("sched") == "adaptive"))
    print(f"pool {len(pool)}, picked {n}, W5f seats raised {raised}, tables without a raised seat {sum(1 for r in rows if not r['raised'])}")


if __name__ == "__main__":
    main()
