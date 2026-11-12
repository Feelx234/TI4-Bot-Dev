"""The greedy value net (docs/MCTS_GREEDY_VALUE.md): per seat, the victory points gained until the end of the round as 6 classes
(0, 1, 2, 3, 4, 5+). Data: shards of `mcts_greedy_data` (the `vp` column holds gain / 10 in the actor-relative order, `z` the game outcome).

    python -m ti4mcts.greedy_train --shards DIR [DIR..] --held DIR --out RUN [--init scratch-v3/model.pt] [--epochs 2] [--min-round 1]
                                   [--target class|scalar] [--threads 4]
"""

from __future__ import annotations

import argparse
import json
import time
from pathlib import Path

import numpy as np
import torch
import torch.nn.functional as F

from .data import Shard, make_batch
from .export import write_fixtures, write_weights
from .model import GAIN_CLASSES, Config, Net, parameter_count
from .stream import find_shards

#: The value of each class in the expected gain; the top class (5 or more) counts 5.5 (checked against the data mean in the doc).
CLASS_VALUE = torch.tensor([0.0, 1.0, 2.0, 3.0, 4.0, 5.5])


def gain_classes(b: dict) -> torch.Tensor:
    """[n, seats] int class of the gain label (negative gains, from effects that take points, count as 0)."""
    return torch.round(b["vp"] * 10.0).clamp(0, GAIN_CLASSES - 1).long()


def batch_of(shard: Shard, rows: np.ndarray, round_min: int) -> dict:
    b = make_batch(shard, rows)
    rnd = torch.from_numpy(np.asarray(shard.meta("round"))[np.sort(rows)].astype(np.int64))
    b["round"] = rnd
    return b


def loss_of(net: Net, b: dict, target: str) -> tuple[torch.Tensor, torch.Tensor]:
    out = net(b, policy=False)
    y = gain_classes(b)
    logits = out["gain"]
    if target == "scalar":
        pred = (torch.softmax(logits, -1) * CLASS_VALUE).sum(-1)
        # scalar regression ablation: the same head, its expectation trained with MSE against the gain
        return ((pred - torch.round(b["vp"] * 10.0).clamp(min=0)) ** 2).mean(), logits
    return F.cross_entropy(logits.reshape(-1, GAIN_CLASSES), y.reshape(-1)), logits


def evaluate(net: Net, held: list[Shard], batch: int = 512) -> dict:
    net.eval()
    ll = br = acc = 0.0
    n = 0
    cls_n = np.zeros(GAIN_CLASSES)
    pred_sum = act_sum = 0.0
    by_round: dict[int, list[float]] = {}
    marg = np.zeros(GAIN_CLASSES)
    rows_logits, rows_y, rows_round = [], [], []
    with torch.no_grad():
        for s in held:
            for lo in range(0, len(s), batch):
                rows = np.arange(lo, min(len(s), lo + batch))
                b = batch_of(s, rows, 1)
                out = net(b, policy=False)["gain"]
                rows_logits.append(out.numpy())
                rows_y.append(gain_classes(b).numpy())
                rows_round.append(b["round"].numpy())
    lg = torch.from_numpy(np.concatenate(rows_logits))
    y = torch.from_numpy(np.concatenate(rows_y))
    rnd = np.concatenate(rows_round)
    p = torch.softmax(lg, -1)
    nll = -torch.log(p.gather(-1, y[..., None])[..., 0].clamp(min=1e-9))
    onehot = F.one_hot(y, GAIN_CLASSES).float()
    brier = ((p - onehot) ** 2).sum(-1)
    marg = onehot.reshape(-1, GAIN_CLASSES).mean(0)
    base_nll = -torch.log(marg.clamp(min=1e-9))[y]
    exp = (p * CLASS_VALUE).sum(-1)
    act = CLASS_VALUE[y]
    res = {"records": int(y.shape[0]), "log_loss": float(nll.mean()), "log_loss_prior": float(base_nll.mean()), "brier": float(brier.mean()),
           "accuracy": float((p.argmax(-1) == y).float().mean()), "mean_expected": float(exp.mean()), "mean_actual": float(act.mean()),
           "mae_expected": float((exp - act).abs().mean()),
           "class_share": [round(float(v), 4) for v in marg], "corr_expected_actual": float(np.corrcoef(exp.numpy().ravel(), act.numpy().ravel())[0, 1])}
    by = {}
    for lo, hi, name in ((1, 1, "r1"), (2, 2, "r2"), (3, 99, "r3+")):
        m = torch.from_numpy((rnd >= lo) & (rnd <= hi))
        if m.any():
            by[name] = {"n": int(m.sum()), "log_loss": float(nll[m].mean()), "log_loss_prior": float(base_nll[m].mean()), "corr": float(np.corrcoef(exp[m].numpy().ravel(), act[m].numpy().ravel())[0, 1]),
                        "mean_expected": float(exp[m].mean()), "mean_actual": float(act[m].mean())}
    res["by_round"] = by
    # calibration of the expected gain: deciles of the prediction against the mean outcome
    e = exp.numpy().ravel(); a = act.numpy().ravel()
    qs = np.quantile(e, np.linspace(0, 1, 11))
    cal = []
    for i in range(10):
        m = (e >= qs[i]) & (e <= qs[i + 1]) if i == 9 else (e >= qs[i]) & (e < qs[i + 1])
        if m.any():
            cal.append([round(float(e[m].mean()), 3), round(float(a[m].mean()), 3), int(m.sum())])
    res["calibration_deciles_pred_actual_n"] = cal
    return res


def main(argv=None):
    ap = argparse.ArgumentParser()
    ap.add_argument("--shards", nargs="+", required=True)
    ap.add_argument("--held", nargs="+", required=True)
    ap.add_argument("--out", required=True)
    ap.add_argument("--init", default=None, help="a model.pt whose trunk starts the net (gain head new)")
    ap.add_argument("--d", type=int, default=48)
    ap.add_argument("--epochs", type=int, default=2)
    ap.add_argument("--batch", type=int, default=256)
    ap.add_argument("--lr", type=float, default=5e-4)
    ap.add_argument("--threads", type=int, default=4)
    ap.add_argument("--pool", type=int, default=4)
    ap.add_argument("--target", choices=["class", "scalar"], default="class")
    ap.add_argument("--max-shards", type=int, default=None)
    ap.add_argument("--max-minutes", type=float, default=None)
    ap.add_argument("--seed", type=int, default=0)
    ap.add_argument("--head-only", action="store_true", help="train only the gain head (g1, g2); the trunk stays as initialised")
    a = ap.parse_args(argv)
    torch.set_num_threads(a.threads)
    torch.manual_seed(a.seed)
    rng = np.random.default_rng(a.seed)
    out = Path(a.out)
    out.mkdir(parents=True, exist_ok=True)
    train_paths = find_shards(a.shards)
    if a.max_shards:
        train_paths = train_paths[: a.max_shards]
    held = [Shard(p) for p in find_shards(a.held)]
    schema = held[0].schema
    if a.init:
        st = torch.load(a.init, map_location="cpu", weights_only=False)
        cfg = Config.from_dict({**st["config"], "gain": True})
        net = Net(schema, cfg)
        missing = net.load_state_dict(st["state"], strict=False)
        print("init from", a.init, "missing:", missing.missing_keys)
    else:
        net = Net(schema, Config(d=a.d, heads=3, ff=2 * a.d, pool="mean", gain=True))
    params = [p for n, p in net.named_parameters() if n.startswith(("g1.", "g2."))] if a.head_only else list(net.parameters())
    opt = torch.optim.AdamW(params, lr=a.lr, weight_decay=1e-4)
    per = 13000
    steps_total = max(1, a.epochs * len(train_paths) * (per // a.batch))
    sched = torch.optim.lr_scheduler.OneCycleLR(opt, max_lr=a.lr, total_steps=steps_total + 100, pct_start=0.03)
    print(json.dumps({"parameters": parameter_count(net), "train_shards": len(train_paths), "held_records": sum(len(s) for s in held), "target": a.target}), flush=True)
    t0, step, stop = time.time(), 0, False
    hist = []
    for ep in range(a.epochs):
        order = [train_paths[i] for i in rng.permutation(len(train_paths))]
        run, nb, recs = 0.0, 0, 0
        for lo in range(0, len(order), a.pool):
            net.train()
            shards = [Shard(p) for p in order[lo : lo + a.pool]]
            plan = [(si, rows) for si, s in enumerate(shards) for rows in np.array_split(rng.permutation(len(s)), max(1, len(s) // a.batch))]
            for i in rng.permutation(len(plan)):
                si, rows = plan[i]
                b = batch_of(shards[si], rows, 1)
                l, _ = loss_of(net, b, a.target)
                opt.zero_grad()
                l.backward()
                torch.nn.utils.clip_grad_norm_(net.parameters(), 1.0)
                opt.step()
                if step < steps_total:
                    sched.step()
                step += 1
                run += float(l.detach()); nb += 1; recs += len(rows)
                if a.max_minutes and time.time() - t0 > a.max_minutes * 60:
                    stop = True
                    break
            del shards
            print(f"epoch {ep+1} pool {lo//a.pool+1}/{(len(order)+a.pool-1)//a.pool}: {recs} records loss {run/max(1,nb):.4f} {recs/(time.time()-t0+1e-9):.0f} rec/s {time.time()-t0:.0f}s", flush=True)
            if stop:
                break
        ev = evaluate(net, held)
        line = {"epoch": ep + 1, "train_loss": run / max(1, nb), "held": ev, "seconds": round(time.time() - t0, 1)}
        hist.append(line)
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
