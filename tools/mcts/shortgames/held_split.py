#!/usr/bin/env python3
"""docs/MCTS_SHORTGAMES.md, stage E: held-out report split by round and by game length.

    held_split.py NAME=WEIGHTS... [--threads 4] [--max-shards N]  -> /root/deploytmp/shortgames-target/held_split.json (+ printed tables)

Held games = every v5-family held-out game (seed % 20 == 19: prep.HELD). Each record is put in a round bucket by its own round (1-3, 4-5, 6, 7+)
and a game bucket by the game's end round (short <= 6 < long). Per bucket: policy CE vs the search target and top-1 (records with a policy target),
value CE vs the game outcome (zo; z where a shard has no zo), Brier (4 seats, sum of squares vs the outcome), BSS = 1 - Brier / Brier of the
bucket's climatology (the bucket's mean outcome vector), overconfidence = mean max win probability - frequency the argmax seat won."""
import json, os, sys
from collections import defaultdict
from pathlib import Path
os.environ.setdefault("TI4_FEATURE_VERSION", "5"); os.environ.setdefault("TI4_TARGET_KINDS", "22")
sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import numpy as np
import torch
from shortgames.prep import O, HELD
from shortgames.stats import games
from ti4mcts.data import target_schema
from ti4mcts.export import load_net
from ti4mcts.model import masked_logits
from ti4mcts.selfplay_train import batch_of, load_sp
from ti4mcts.stream import find_shards

RB = lambda r: "1-3" if r <= 3 else "4-5" if r <= 5 else "6" if r == 6 else "7+"


@torch.no_grad()
def evaluate(net, shards, end):
    net.eval(); acc = defaultdict(lambda: defaultdict(float)); zsum = defaultdict(lambda: np.zeros(4))
    for path in shards:
        s = load_sp(path, 40.0)
        rnd = s.meta("round").astype(np.int64); seed = s.meta("seed").astype(np.int64)
        for lo in range(0, len(s), 512):
            rows = np.arange(lo, min(len(s), lo + 512)); b = batch_of(s, rows, 1.0); out = net(b)
            logp = torch.log_softmax(masked_logits(out, b), -1); has = b["has_pi"].numpy()
            ce = (-(b["pi"] * logp.masked_fill(~(b["opt_valid"] & b["opt_mask"]), 0.0)).sum(-1)).numpy()
            hit = (logp.argmax(-1) == b["pi"].argmax(-1)).numpy()
            p = torch.softmax(out["win"], -1).numpy(); zo = b.get("zo", b["z"]).numpy()
            vce = -(zo * np.log(np.clip(p, 1e-9, 1))).sum(-1); brier = ((p - zo) ** 2).sum(-1)
            am = p.argmax(-1); conf = p.max(-1); won = zo[np.arange(len(am)), am]
            for i, r in enumerate(rows):
                e = end.get(int(seed[r]))
                for key in ((RB(int(rnd[r])), "all"), (RB(int(rnd[r])), "short" if e is not None and e <= 6 else "long"), ("all", "all"),
                            ("all", "short" if e is not None and e <= 6 else "long")):
                    a = acc[key]; a["n"] += 1; a["vce"] += vce[i]; a["brier"] += brier[i]; a["conf"] += conf[i]; a["won"] += won[i]
                    if has[i]: a["np"] += 1; a["pce"] += ce[i]; a["top1"] += hit[i]
                    zsum[key] += zo[i]; a["zz"] += float((zo[i] ** 2).sum())
    res = {}
    for key, a in acc.items():
        bref = a["zz"] / a["n"] - float(((zsum[key] / a["n"]) ** 2).sum())   # Brier of the bucket's mean outcome vector
        res["|".join(key)] = {k: float(v) for k, v in {"n": int(a["n"]), "policy_ce": a["pce"] / max(1, a["np"]), "top1": a["top1"] / max(1, a["np"]), "value_ce": a["vce"] / a["n"],
                              "brier": a["brier"] / a["n"], "bss": 1 - (a["brier"] / a["n"]) / bref, "overconf": (a["conf"] - a["won"]) / a["n"]}.items()}
    return res


def main():
    th = int(sys.argv[sys.argv.index("--threads") + 1]) if "--threads" in sys.argv else 4; torch.set_num_threads(th)
    ms = int(sys.argv[sys.argv.index("--max-shards") + 1]) if "--max-shards" in sys.argv else None
    nets = [a.split("=", 1) for a in sys.argv[1:] if "=" in a]
    end = {s: v[1] for s, v in games().items()}
    paths = find_shards(HELD)[:ms] if ms else find_shards(HELD)
    shards = paths
    schema = target_schema(load_sp(paths[0], 40.0).schema)
    out_f = f"{O}/held_split.json"; allres = json.load(open(out_f)) if os.path.exists(out_f) else {}
    for name, w in nets:
        allres[name] = evaluate(load_net(w, schema), shards, end); json.dump(allres, open(out_f, "w"), indent=1)
        print(name, "done", flush=True)
    for metric in ("policy_ce", "top1", "value_ce", "brier", "bss", "overconf"):
        print(f"\n{metric}")
        keys = sorted(next(iter(allres.values())).keys())
        print("bucket".ljust(14) + "".join(n.rjust(9) for n in allres) + "      n")
        for k in keys:
            print(k.ljust(14) + "".join(f"{allres[n][k][metric]:9.4f}" for n in allres) + f"  {next(iter(allres.values()))[k]['n']}")


if __name__ == "__main__":
    main()
