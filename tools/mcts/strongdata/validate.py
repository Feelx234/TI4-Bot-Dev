#!/usr/bin/env python3
"""Load every v5-family training shard through a selection spec (TI4_SD_SELECT) and check the 13-kind layout; prints class totals."""
import sys
from pathlib import Path
import numpy as np
sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from ti4mcts.data import Shard
from ti4mcts.stream import find_shards

tot = np.zeros(7, np.int64); bad = 0; n = 0
for d in sys.argv[1:]:
    for p in find_shards([d]):
        try:
            s = Shard(p); n += 1
            if s.schema.kinds != 13 or s.schema.fg != 32 or s.schema.fa != 81: bad += 1; print("layout", p, s.schema.kinds, s.schema.fg, s.schema.fa)
            if hasattr(s, "sd_classes"): tot += np.bincount(s.sd_classes, minlength=7)
        except Exception as e:
            bad += 1; print("ERR", p, repr(e), flush=True)
    print(d, "shards", n, "bad", bad, "classes", tot.tolist(), flush=True)
