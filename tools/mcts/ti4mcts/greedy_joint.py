"""Dual / triple head training on one trunk (docs/MCTS_GREEDY_VALUE.md, stages B and C).

Heads: `gain` (6-class points gained until the end of the current round, per seat), `win` (+ `vp`: the game end), optionally `gain2` (the points gained over the
NEXT round). Data: shards of `mcts_greedy_data` with the sidecar `extra.npy.gz` ([n, 9]: next-round gain (4), that round took place (1), final points / 10 (4),
actor-relative). `z` = the game's outcome (winner), `vp` column = round gain / 10. Optional aux shards (search-based value data, feature version 3) feed the
win/VP heads only (their gain heads are masked out).

    python -m ti4mcts.greedy_joint --shards DIR --held DIR --out RUN --init scratch-v3/model.pt --heads dual|triple [--aux DIR --aux-every 2] [--w-win 1 --w-gain2 1]
"""

from __future__ import annotations

import argparse
import json
import time
from pathlib import Path

import numpy as np
import torch
import torch.nn.functional as F

from .data import Shard, make_batch, read_array
from .export import write_fixtures, write_weights
from .greedy_train import CLASS_VALUE, gain_classes
from .model import GAIN_CLASSES, Config, Net, parameter_count
from .stream import find_shards


def game_weights(shard: Shard, per_game: float = 10.0) -> np.ndarray:
    """The outcome is one label per game, so a game's 700 positions would be memorised by the win head: each game counts with at most `per_game` records."""
    keys = shard.game_keys()
    _, inverse, counts = np.unique(keys, return_inverse=True, return_counts=True)
    return np.minimum(1.0, per_game / counts[inverse]).astype(np.float32)


def batch_of(shard: Shard, rows: np.ndarray, aux: bool = False) -> dict:
    rows = np.sort(np.asarray(rows, dtype=np.int64))
    b = make_batch(shard, rows)
    if not hasattr(shard, "w_win"):
        shard.w_win = game_weights(shard)
    b["w_win"] = torch.from_numpy(shard.w_win[rows])
    b["round"] = torch.from_numpy(np.asarray(shard.meta("round"))[rows].astype(np.int64))
    if aux:
        b["has_gain"] = False
        return b
    b["has_gain"] = True
    ex = np.asarray(shard.extra[rows], dtype=np.float32)
    b["g2"] = torch.from_numpy(np.clip(np.round(ex[:, 0:4]), 0, GAIN_CLASSES - 1).astype(np.int64))
    b["g2_mask"] = torch.from_numpy(ex[:, 4] > 0.5)
    b["final_vp"] = torch.from_numpy(ex[:, 5:9])
    return b


def load(path: Path, aux: bool = False) -> Shard:
    s = Shard(path)
    if not aux:
        s.extra = np.asarray(read_array(path / "extra"))
    return s


def losses(net: Net, b: dict, w: dict) -> tuple[torch.Tensor, dict]:
    out = net(b, policy=False)
    parts = {}
    total = torch.zeros(())
    if b["has_gain"] and "gain" in out:
        y = gain_classes(b)
        parts["gain"] = F.cross_entropy(out["gain"].reshape(-1, GAIN_CLASSES), y.reshape(-1))
        total = total + w["gain"] * parts["gain"]
    if w["win"] > 0:
        wv = b["w_win"]
        den = wv.sum().clamp(min=1e-6)
        parts["win"] = (-(b["z"] * torch.log_softmax(out["win"], -1)).sum(-1) * wv).sum() / den
        target_vp = b["final_vp"] if b["has_gain"] else b["vp"]
        parts["vp"] = (((out["vp"] - target_vp) ** 2).mean(-1) * wv).sum() / den
        total = total + w["win"] * (parts["win"] + 0.1 * parts["vp"])
    if b["has_gain"] and "gain2" in out and w["gain2"] > 0:
        m = b["g2_mask"][:, None].expand(-1, 4)
        ce = F.cross_entropy(out["gain2"].reshape(-1, GAIN_CLASSES), b["g2"].reshape(-1), reduction="none").reshape(-1, 4)
        parts["gain2"] = (ce * m).sum() / m.sum().clamp(min=1)
        total = total + w["gain2"] * parts["gain2"]
    return total, parts


def evaluate(net: Net, held: list[Shard], batch: int = 512) -> dict:
    net.eval()
    acc = {"gain": [], "gain2": [], "win": [], "vp": []}
    n = 0
    with torch.no_grad():
        for s in held:
            for lo in range(0, len(s), batch):
                rows = np.arange(lo, min(len(s), lo + batch))
                b = batch_of(s, rows)
                out = net(b, policy=False)
                n += len(rows)
                if "gain" in out:
                    acc["gain"].append(F.cross_entropy(out["gain"].reshape(-1, GAIN_CLASSES), gain_classes(b).reshape(-1), reduction="none").reshape(-1, 4).mean(-1))
                if "gain2" in out:
                    m = b["g2_mask"][:, None].expand(-1, 4)
                    ce = F.cross_entropy(out["gain2"].reshape(-1, GAIN_CLASSES), b["g2"].reshape(-1), reduction="none").reshape(-1, 4)
                    acc["gain2"].append(torch.stack([(ce * m).sum(-1), m.sum(-1).float()], -1))
                acc["win"].append(-(b["z"] * torch.log_softmax(out["win"], -1)).sum(-1))
                acc["vp"].append(((out["vp"] - b["final_vp"]) ** 2).mean(-1))
    res = {"records": n}
    if acc["gain"]:
        res["gain_log_loss"] = float(torch.cat(acc["gain"]).mean())
    if acc["gain2"]:
        t = torch.cat(acc["gain2"])
        res["gain2_log_loss"] = float(t[:, 0].sum() / t[:, 1].sum().clamp(min=1))
    res["win_ce"] = float(torch.cat(acc["win"]).mean())
    res["vp_mse"] = float(torch.cat(acc["vp"]).mean())
    return res


def main(argv=None):
    ap = argparse.ArgumentParser()
    ap.add_argument("--shards", nargs="+", required=True)
    ap.add_argument("--held", nargs="+", required=True)
    ap.add_argument("--out", required=True)
    ap.add_argument("--init", required=True)
    ap.add_argument("--heads", choices=["dual", "triple"], default="dual")
    ap.add_argument("--aux", nargs="*", default=[])
    ap.add_argument("--aux-every", type=int, default=0, help="every n-th step is a batch of aux (search) data for the win head")
    ap.add_argument("--w-gain", type=float, default=1.0)
    ap.add_argument("--w-win", type=float, default=1.0)
    ap.add_argument("--w-gain2", type=float, default=1.0)
    ap.add_argument("--epochs", type=int, default=3)
    ap.add_argument("--batch", type=int, default=256)
    ap.add_argument("--lr", type=float, default=5e-4)
    ap.add_argument("--threads", type=int, default=4)
    ap.add_argument("--pool", type=int, default=4)
    ap.add_argument("--max-minutes", type=float, default=None)
    ap.add_argument("--seed", type=int, default=0)
    a = ap.parse_args(argv)
    torch.set_num_threads(a.threads)
    torch.manual_seed(a.seed)
    rng = np.random.default_rng(a.seed)
    out = Path(a.out)
    out.mkdir(parents=True, exist_ok=True)
    train_paths = find_shards(a.shards)
    held = [load(p) for p in find_shards(a.held)]
    schema = held[0].schema
    st = torch.load(a.init, map_location="cpu", weights_only=False)
    cfg = Config.from_dict({**st["config"], "gain": True, "gain2": a.heads == "triple"})
    net = Net(schema, cfg)
    miss = net.load_state_dict(st["state"], strict=False)
    print("init", a.init, "missing", miss.missing_keys, flush=True)
    aux_paths = find_shards(a.aux) if a.aux else []
    w = {"gain": a.w_gain, "win": a.w_win, "gain2": a.w_gain2}
    opt = torch.optim.AdamW(net.parameters(), lr=a.lr, weight_decay=1e-4)
    steps_total = max(1, a.epochs * len(train_paths) * (13000 // a.batch) * (1 + (1 / a.aux_every if a.aux_every else 0)))
    sched = torch.optim.lr_scheduler.OneCycleLR(opt, max_lr=a.lr, total_steps=int(steps_total) + 200, pct_start=0.03)
    print(json.dumps({"parameters": parameter_count(net), "train_shards": len(train_paths), "aux_shards": len(aux_paths), "weights": w, "heads": a.heads}), flush=True)
    t0, step, stop = time.time(), 0, False
    aux_i = 0
    aux_cache: list[Shard] = []
    for ep in range(a.epochs):
        order = [train_paths[i] for i in rng.permutation(len(train_paths))]
        run, nb = 0.0, 0
        for lo in range(0, len(order), a.pool):
            net.train()
            shards = [load(p) for p in order[lo : lo + a.pool]]
            plan = [(si, rows) for si, s in enumerate(shards) for rows in np.array_split(rng.permutation(len(s)), max(1, len(s) // a.batch))]
            for i in rng.permutation(len(plan)):
                si, rows = plan[i]
                batches = [batch_of(shards[si], rows)]
                if aux_paths and a.aux_every and step % a.aux_every == 0:
                    if not aux_cache or step % (a.aux_every * 40) == 0:
                        aux_cache = [load(aux_paths[(aux_i + j) % len(aux_paths)], aux=True) for j in range(2)]
                        aux_i += 2
                    s2 = aux_cache[int(rng.integers(len(aux_cache)))]
                    batches.append(batch_of(s2, rng.choice(len(s2), size=min(a.batch, len(s2)), replace=False), aux=True))
                for b in batches:
                    l, parts = losses(net, b, w)
                    opt.zero_grad()
                    l.backward()
                    torch.nn.utils.clip_grad_norm_(net.parameters(), 1.0)
                    opt.step()
                    run += float(l.detach()); nb += 1
                if step < steps_total:
                    sched.step()
                step += 1
                if a.max_minutes and time.time() - t0 > a.max_minutes * 60:
                    stop = True
                    break
            del shards
            print(f"epoch {ep+1} pool {lo//a.pool+1}/{(len(order)+a.pool-1)//a.pool}: loss {run/max(1,nb):.4f} {time.time()-t0:.0f}s", flush=True)
            if stop:
                break
        ev = evaluate(net, held)
        line = {"epoch": ep + 1, "train_loss": run / max(1, nb), "held": ev, "seconds": round(time.time() - t0, 1)}
        print(json.dumps(line), flush=True)
        (out / "log.jsonl").open("a").write(json.dumps(line) + "\n")
        torch.save({"state": net.state_dict(), "config": net.cfg.to_dict(), "dims": schema.dims()}, out / "model.pt")
        write_weights(net, out / "weights.t4w")
        (out / f"e{ep+1}").mkdir(exist_ok=True)
        write_weights(net, out / f"e{ep+1}" / "weights.t4w")
        if stop:
            break
    write_fixtures(net, held[0], out / "fixtures", n=200, seed=0)


if __name__ == "__main__":
    main()
