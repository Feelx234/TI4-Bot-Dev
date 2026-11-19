#!/usr/bin/env python3
"""Smoke check of the selection hook (TI4_SD_SELECT must be set): rows, layout, classes and load time of one shard per dir."""
import sys, time
from pathlib import Path
import numpy as np
sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from ti4mcts.data import Shard, make_batch
from ti4mcts.stream import find_shards

for d in sys.argv[1:]:
    p = find_shards([d])[min(5, len(find_shards([d])) - 1)]
    t = time.time(); s = Shard(p)
    print(d, p.name, len(s), "kinds", s.schema.kinds, "fg", s.schema.fg, "fa", s.schema.fa, "classes", np.bincount(getattr(s, "sd_classes", np.zeros(0, int)), minlength=7).tolist(),
          f"{time.time() - t:.2f} s", "zo", s.a.get("zo") is not None)
    if len(s):
        b = make_batch(s, np.arange(min(8, len(s))))
        print("   ", {k: tuple(v.shape) for k, v in b.items() if k in ("glob", "opt", "pi")}, "has_pi", int(b["has_pi"].sum()))
