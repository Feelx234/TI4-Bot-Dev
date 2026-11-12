"""Fine-tune the value head of scratch-v3 on afterstate records of production windows / Leadership points (docs/MCTS_BUDGET_BUILD.md).

Loss per window: value BCE of the seat's win probability against the option's mean playout win share, MSE of the VP head against the mean VP / 10,
pairwise logistic ranking over the options of one window (label: the higher mean VP; pairs below 0.1 VP dropped, weight min(1, |dVP| / 0.5)),
per-game weight min(1, 10 / options of the game); plus the ordinary self-play value loss on anchor batches so that the win head stays put.
Only the value heads train by default (trunk and policy frozen); `--unfreeze` adds module name prefixes.

python finetune.py --init W.t4w --dump DIR --train-dirs STAGE0_TRAIN BUDGET_DIRS --kinds prod,lead --out OUT --held-selfplay SHARD...
"""
import argparse
import glob
import json
import math
import os
import re
import sys
import time
from pathlib import Path

import numpy as np
import torch

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from ti4mcts.data import Shard, make_batch  # noqa: E402
from ti4mcts.export import load_net, write_weights  # noqa: E402
from ti4mcts.selfplay_train import held_report, load_sp, batch_of  # noqa: E402
from ti4mcts.model import losses  # noqa: E402

sys.path.insert(0, str(Path(__file__).resolve().parent))
import gate  # noqa: E402
import labels  # noqa: E402


def shard_dir(dump, split, jsonl_path, lines):
    seed = lines[0]["seed"]
    ats = []
    for l in lines:
        if l["at"] not in ats:
            ats.append(l["at"])
    return Path(dump) / "shards" / split / f"c{seed}-" / ".." if False else Path(dump) / "shards" / split / (f"c{seed}-" + "_".join(map(str, ats)))


def collect(dump, split, kinds, label_by_win):
    """Items: dict with shard path, row, seat rel index, z, vp, window id, game."""
    items, shards = [], {}
    for f in sorted(glob.glob(f"{dump}/{split}-*.jsonl")):
        lines = [json.loads(l) for l in open(f)]
        lines = [l for l in lines if l.get("kind") in kinds]
        if not lines:
            continue
        sd = shard_dir(dump, split, f, lines)
        if not sd.exists():
            continue
        sh = shards.setdefault(str(sd), Shard(sd))
        meta = sh.a["meta"]
        ix = [sh.schema.meta_index(f"rel{k}") for k in range(4)]
        for l in lines:
            w = label_by_win.get((l["kind"], l["seed"], l["at"]))
            if w is None:
                continue
            key = tuple(sorted(l["seq"])) if l["kind"] == "prod" else int(l["bought"])
            o = w["options"].get(key)
            if o is None:
                continue
            rels = [int(meta[l["idx"], i]) for i in ix]
            if 0 not in rels:
                continue
            items.append({"shard": str(sd), "row": l["idx"], "k": rels.index(0), "z": float(o["z"]), "vp": float(o["vp"]), "win": (l["kind"], l["seed"], l["at"]), "key": key, "game": l["seed"], "f": l.get("f")})
    return items, shards


def batch_for(items, shards):
    """One batch per shard group (rows sorted inside make_batch): returns the tensors in the order of `items` sorted by (shard, row)."""
    items = sorted(items, key=lambda i: (i["shard"], i["row"]))
    parts, order = [], []
    for sd in dict.fromkeys(i["shard"] for i in items):
        sel = [i for i in items if i["shard"] == sd]
        b = make_batch(shards[sd], np.array([i["row"] for i in sel]))
        parts.append(b)
        order += sel
    keys = parts[0].keys()
    out = {}
    for k in keys:
        ts = [p[k] for p in parts]
        if ts[0].dim() >= 2 and k in ("opt", "opt_kind", "opt_ptr", "opt_mask", "opt_valid", "pi"):
            kmax = max(t.shape[1] for t in ts)
            padded = []
            for t in ts:
                pad = torch.zeros((t.shape[0], kmax - t.shape[1]) + tuple(t.shape[2:]), dtype=t.dtype)
                if k == "opt_ptr":
                    pad = pad - 1
                padded.append(torch.cat([t, pad], dim=1))
            ts = padded
        out[k] = torch.cat(ts, dim=0)
    return out, order


def win_terms(net, items, shards, w_game):
    b, order = batch_for(items, shards)
    out = net(b)
    k = torch.tensor([i["k"] for i in order])
    ar = torch.arange(len(order))
    logp = torch.log_softmax(out["win"], -1)[ar, k]
    p = logp.exp().clamp(1e-5, 1 - 1e-5)
    z = torch.tensor([i["z"] for i in order])
    vp = torch.tensor([i["vp"] for i in order])
    s = logp - torch.log1p(-p)
    return order, p, s, z, vp, out["vp"][ar, k]


def window_loss(net, wins, shards, w_game, rank_w=0.5, vp_w=0.1, margin=0.1):
    items = [i for w in wins for i in w]
    order, p, s, z, vp, vph = win_terms(net, items, shards, w_game)
    wg = torch.tensor([w_game[i["game"]] for i in order])
    bce = -(z * torch.log(p) + (1 - z) * torch.log(1 - p))
    value = (bce * wg).sum() / wg.sum()
    mse = (((vph - vp / 10) ** 2) * wg).sum() / wg.sum()
    pos = {id(it): n for n, it in enumerate(order)}
    rank, wsum = 0.0, 0.0
    for w in wins:
        idx = [pos[id(i)] for i in w]
        for a in range(len(idx)):
            for b2 in range(a + 1, len(idx)):
                d = float(vp[idx[a]] - vp[idx[b2]])
                if abs(d) < margin:
                    continue
                wt = min(1.0, abs(d) / 0.5) * w_game[w[0]["game"]]
                sign = 1.0 if d > 0 else -1.0
                rank = rank + wt * torch.nn.functional.softplus(-sign * (s[idx[a]] - s[idx[b2]]))
                wsum += wt
    rank = rank / max(wsum, 1e-6) if wsum > 0 else s.sum() * 0.0
    return value + rank_w * rank + vp_w * mse, float(value), float(rank), float(mse)


@torch.no_grad()
def score_table(net, items_by_win, shards):
    net.eval()
    scores = {}
    for wid, its in items_by_win.items():
        order, p, s, z, vp, vph = win_terms(net, its, shards, None)
        for it, pp, vv in zip(order, p.tolist(), vph.tolist()):
            scores.setdefault(wid, {})[it["key"]] = {"p": pp, "vp": vv * 10, "f": it["f"]}
    return scores


def split_wins(items):
    d = {}
    for i in items:
        d.setdefault(i["win"], []).append(i)
    return d


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--init", required=True)
    ap.add_argument("--dump", required=True)
    ap.add_argument("--kinds", default="prod,lead")
    ap.add_argument("--stage0-train", default="/root/deploytmp/mcts-data/production/oracle/train")
    ap.add_argument("--extra-prod", nargs="*", default=[], help="budgetoracle output dirs (arm prod) used as training windows")
    ap.add_argument("--extra-lead", nargs="*", default=[])
    ap.add_argument("--extra-dump", nargs="*", default=[], help="more chooseoracle dump dirs with split 'train'")
    ap.add_argument("--anchor", nargs="*", default=[], help="self-play shard dirs for the anchor loss")
    ap.add_argument("--held-selfplay", nargs="*", default=[])
    ap.add_argument("--out", required=True)
    ap.add_argument("--lr", type=float, default=1e-4)
    ap.add_argument("--epochs", type=int, default=6)
    ap.add_argument("--wins-per-step", type=int, default=12)
    ap.add_argument("--rank-w", type=float, default=0.5)
    ap.add_argument("--anchor-w", type=float, default=1.0)
    ap.add_argument("--unfreeze", default="v1,v_win,v_vp")
    ap.add_argument("--val-share", type=float, default=0.12)
    ap.add_argument("--seed", type=int, default=0)
    a = ap.parse_args()
    torch.manual_seed(a.seed)
    rng = np.random.default_rng(a.seed)
    kinds = a.kinds.split(",")
    lab = {}
    for k, w in labels.load_stage0([a.stage0_train]).items():
        lab[("prod",) + k] = w
    for d in a.extra_prod:
        for k, w in labels.load_budget(d, "prod").items():
            lab[("prod",) + k] = w
    for d in a.extra_lead:
        for k, w in labels.load_budget(d, "lead").items():
            lab[("lead",) + k] = w
    items, shards = [], {}
    for dump in [a.dump] + a.extra_dump:
        it, sh = collect(dump, "train", kinds, lab)
        items += it
        shards.update(sh)
    wins = split_wins(items)
    wins = {w: v for w, v in wins.items() if len(v) >= 2}
    games = sorted({w[1] for w in wins})
    val_games = set(rng.choice(games, size=max(1, int(len(games) * a.val_share)), replace=False).tolist())
    cnt = {}
    for w, v in wins.items():
        cnt[w[1]] = cnt.get(w[1], 0) + len(v)
    w_game = {g: min(1.0, 10.0 / c) for g, c in cnt.items()}
    train_w = [v for w, v in wins.items() if w[1] not in val_games]
    val_w = {w: v for w, v in wins.items() if w[1] in val_games}
    print(f"windows {len(wins)} (train {len(train_w)}, val {len(val_w)}), options {len(items)}", flush=True)
    net = load_net(a.init, next(iter(shards.values())).schema)
    prefixes = [p for p in a.unfreeze.split(",") if p]
    for n, p in net.named_parameters():
        p.requires_grad = any(n.startswith(x) for x in prefixes)
    params = [p for p in net.parameters() if p.requires_grad]
    print("trainable", sum(p.numel() for p in params), flush=True)
    opt = torch.optim.AdamW(params, lr=a.lr, weight_decay=1e-4)
    anchors = [load_sp(Path(p), 40.0) for p in a.anchor]
    held = [load_sp(Path(p), 40.0) for p in a.held_selfplay]
    before = held_report(net, held, []) if held else None
    print("held before", json.dumps({k: v for k, v in (before or {}).items() if not isinstance(v, dict)}), flush=True)
    best = None
    def val_report():
        sc = score_table(net, val_w, shards)
        vw = [w for w in lab.values() if (w["kind"], w["seed"], w["at"]) in val_w]
        rows = gate.evaluate(vw, sc, lambda s, r: s["p"] - r["p"] if False else s["p"])
        return gate.summarize(rows)
    print("val before", val_report(), flush=True)
    steps = 0
    for ep in range(a.epochs):
        net.train()
        order = rng.permutation(len(train_w))
        tot = [0.0, 0.0, 0.0, 0.0, 0]
        for lo in range(0, len(order), a.wins_per_step):
            sel = [train_w[i] for i in order[lo:lo + a.wins_per_step]]
            l, v, r, m = window_loss(net, sel, shards, w_game, rank_w=a.rank_w)
            if anchors and a.anchor_w > 0:
                s = anchors[int(rng.integers(len(anchors)))]
                rows = rng.choice(len(s), size=min(128, len(s)), replace=False)
                b = batch_of(s, rows, 1.0)
                al = losses(net(b), b)
                l = l + a.anchor_w * (al.value + 0.1 * al.vp)
            opt.zero_grad()
            l.backward()
            torch.nn.utils.clip_grad_norm_(params, 1.0)
            opt.step()
            steps += 1
            tot = [tot[0] + float(l), tot[1] + v, tot[2] + r, tot[3] + m, tot[4] + 1]
        n = max(1, tot[4])
        rep = val_report()
        print(f"epoch {ep + 1}: loss {tot[0] / n:.4f} value {tot[1] / n:.4f} rank {tot[2] / n:.4f} vp {tot[3] / n:.4f} | val {rep}", flush=True)
        net.eval()
    after = held_report(net, held, []) if held else None
    out = Path(a.out)
    out.mkdir(parents=True, exist_ok=True)
    write_weights(net, out / "weights.t4w")
    torch.save({"state": net.state_dict(), "config": net.cfg.to_dict()}, out / "model.pt")
    (out / "train.json").write_text(json.dumps({"args": vars(a), "before": before, "after": after, "windows": len(wins), "options": len(items), "steps": steps}, indent=1, default=str))
    if before and after:
        print("held win CE (td/outcome) before", before.get("value_ce_vs_td"), before.get("value_ce_vs_outcome"), "after", after.get("value_ce_vs_td"), after.get("value_ce_vs_outcome"))


if __name__ == "__main__":
    main()
