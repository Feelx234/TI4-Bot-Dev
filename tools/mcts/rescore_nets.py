"""Score several nets on one common held-out set (lane selfplay-3: the mean vs attn pooling A/B on self-play targets).

    python tools/mcts/rescore_nets.py --nets NAME=W.t4w ... --selfplay SHARD_DIR ... --imitation /root/deploytmp/mcts-data/v7 --out rescore.json

Every net is scored with `selfplay_train.held_report` on the same self-play shards (policy CE / top-1 against the search target, value CE
against the TD target and the outcome) and the first two imitation held-out shards (top-1 against the rule bot by kind).
"""

from __future__ import annotations

import argparse
import json
import sys
from pathlib import Path

import numpy as np
import torch

sys.path.insert(0, str(Path(__file__).resolve().parent))

from ti4mcts.data import Shard  # noqa: E402
from ti4mcts.export import load_net  # noqa: E402
from ti4mcts.selfplay_train import held_report, load_sp  # noqa: E402
from ti4mcts.stream import find_shards, split_shards  # noqa: E402


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("--nets", nargs="+", required=True)
    ap.add_argument("--selfplay", nargs="+", required=True, help="self-play shard directories (each one shard)")
    ap.add_argument("--imitation", nargs="*", default=[])
    ap.add_argument("--held-imitation", nargs="*", default=None, help="explicit held-out imitation shards (instead of the every-20th split of --imitation)")
    ap.add_argument("--im-held-shards", type=int, default=2)
    ap.add_argument("--threads", type=int, default=2)
    ap.add_argument("--out", required=True)
    a = ap.parse_args()
    torch.set_num_threads(a.threads)
    sp = [load_sp(Path(p), 40.0) for p in a.selfplay]
    im = []
    if a.imitation or a.held_imitation:
        held = find_shards(a.held_imitation) if a.held_imitation else split_shards(find_shards(a.imitation))[1]
        for p in held[: a.im_held_shards]:
            s = Shard(p)
            im.append((s, np.arange(len(s))))
    out = {"selfplay_shards": a.selfplay, "selfplay_records": sum(len(s) for s in sp), "nets": {}}
    for spec in a.nets:
        name, path = spec.split("=", 1)
        net = load_net(path, sp[0].schema)
        out["nets"][name] = {"path": path, **held_report(net, sp, im)}
        print(name, json.dumps({k: v for k, v in out["nets"][name].items() if not isinstance(v, dict)}), flush=True)
    Path(a.out).write_text(json.dumps(out, indent=1))


if __name__ == "__main__":
    main()
