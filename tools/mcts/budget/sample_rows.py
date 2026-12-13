#!/usr/bin/env python3
"""sample_rows.py SHARDS_DIR OUT_ROWS.txt [N_GAMES=30] [SEED=1]: the fixed position set of part (a) (docs/MCTS_BUDGET_TARGETS.md).

Takes the first N_GAMES games of the recorded 1x generation (shard dirs of `mcts_tables --record`), and from them a stratified random sample of
recorded rows (those with a policy target): per tree kind a quota, the rest as they come. Writes `seed decision` lines (mcts_reanalyse --rows)
and a kind summary on stderr. Deterministic for a given SEED."""
import gzip, os, random, sys
import numpy as np

sys.path.insert(0, "/root/deploytmp/reanalyse/py")
from ti4mcts.stream import TREE_KINDS, find_shards

src, out = sys.argv[1], sys.argv[2]
n_games = int(sys.argv[3]) if len(sys.argv) > 3 else 30
rnd = random.Random(int(sys.argv[4]) if len(sys.argv) > 4 else 1)
QUOTA = {"menu": 100, "activate": 60, "draft": 40, "secondary": 60, "closing": 60, "move": 60}
OTHER = 100  # research, construct, score, imperial, peace, agent_*: together
M = int(os.environ.get("ROWMULT", "1"))
by = {}
shards = sorted(find_shards([src]), key=str)[:n_games]
for p in shards:
    rd = lambda n: np.load(gzip.open(os.path.join(p, n + ".npy.gz")))
    meta = rd("meta"); off = rd("opt_off")
    for r in range(len(meta)):
        k = int(meta[r][6])
        if not (0 <= k < len(TREE_KINDS)) or int(off[r + 1]) - int(off[r]) < 2:
            continue
        name = TREE_KINDS[k]
        by.setdefault(name if name in QUOTA else "other", []).append((int(meta[r][1]), int(meta[r][9])))
rows = []
for name, lst in by.items():
    rnd.shuffle(lst)
    rows += lst[: M * QUOTA.get(name, OTHER)]
rows.sort()
open(out, "w").writelines(f"{s} {d}\n" for s, d in rows)
print({k: min(len(v), M * QUOTA.get(k, OTHER)) for k, v in by.items()}, "total", len(rows), "games", len(shards), file=sys.stderr)
