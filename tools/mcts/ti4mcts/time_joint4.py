"""Unfrozen-trunk arm for the 4-player time heads (docs/MCTS_SOLO.md): the whole net is trained on relabelled shards (`relabel_reshard`) with
policy CE (the search's improved policy) + w_anchor x (KL(frozen reference win head || win head) + MSE(VP head)) + the main hazard / offset / milestone-regression
loss + the 9 milestone hazards + the no-crossing penalty.

    python -m ti4mcts.time_joint4 --train DIR --held DIR --init C5/weights.t4w --ref ck5/weights.t4w --out RUN [--epochs 2] [--lr 1e-4]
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
from .model import losses
from .selfplay_train import held_report, load_sp
from .stream import find_shards
from .time_joint import tl_losses
from .time_train import derived, nll
from .time_train4 import crossing, load_net, mile_nll
from .export import write_fixtures, write_weights


def attach(sh: Shard, path: Path) -> Shard:
    sh.a["tl"] = np.asarray(read_array(path / "tl"), dtype=np.float32)
    sh.lv = np.asarray(read_array(path / "lv"), dtype=np.int64)
    key = sh.meta("seed").astype(np.int64) * 8 + sh.meta("actor").astype(np.int64)
    _, inv, cnt = np.unique(key, return_inverse=True, return_counts=True)
    sh.gw = np.minimum(1.0, 10.0 / cnt[inv]).astype(np.float32)
    return sh


def batch(sh: Shard, rows: np.ndarray):
    rows = np.sort(rows)
    b = make_batch(sh, rows)
    b["w_policy"] = torch.ones(len(rows))
    return b, torch.from_numpy(sh.a["tl"][rows]), torch.from_numpy(sh.lv[rows]), torch.from_numpy(sh.gw[rows])


def time_loss(out, tl, lv, w, lam):
    l_main, _ = tl_losses(out["time"], tl, w)
    zm = out["mile"]
    l_m = (w * mile_nll(zm, lv, tl[:, 3]).sum(1) / (lv != -1).sum(1).clamp(min=1)).sum() / w.sum()
    pen = (w * crossing(zm, out["time"][:, :17], lv, tl[:, 3])).sum() / w.sum()
    return l_main + l_m + lam * pen


def main(argv=None) -> None:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--train", nargs="+", required=True)
    ap.add_argument("--held", nargs="+", required=True)
    ap.add_argument("--init", required=True)
    ap.add_argument("--ref", required=True)
    ap.add_argument("--out", required=True)
    ap.add_argument("--epochs", type=int, default=2)
    ap.add_argument("--lr", type=float, default=1e-4)
    ap.add_argument("--w-time", type=float, default=1.0)
    ap.add_argument("--w-anchor", type=float, default=2.0)
    ap.add_argument("--lam", type=float, default=2.0)
    ap.add_argument("--batch", type=int, default=256)
    ap.add_argument("--threads", type=int, default=3)
    ap.add_argument("--max-held", type=int, default=40)
    ap.add_argument("--fixtures", action="store_true")
    a = ap.parse_args(argv)
    torch.set_num_threads(a.threads)
    train_paths, held_paths = find_shards(a.train), find_shards(a.held)[: a.max_held]
    held = [attach(Shard(p), Path(p)) for p in held_paths]
    net = load_net(a.init, held[0].schema)
    ref = load_net(a.ref, held[0].schema)
    for p in ref.parameters():
        p.requires_grad_(False)
    opt = torch.optim.AdamW(net.parameters(), lr=a.lr, weight_decay=1e-4)
    rng = np.random.default_rng(0)
    steps = a.epochs * sum(int(len(read_array(Path(p) / "ask_kind"))) for p in train_paths) // a.batch
    sched = torch.optim.lr_scheduler.LambdaLR(opt, lambda k: min(1.0, (k + 1) / 50) * (0.1 + 0.9 * 0.5 * (1 + np.cos(np.pi * min(1.0, k / max(1, steps))))))
    guard_sp = [load_sp(Path(p), 40.0) for p in held_paths[:12]]

    def evaluate(tag):
        net.eval()
        tot = {"nll": 0.0, "mile": 0.0, "kl": 0.0, "n": 0}
        with torch.no_grad():
            for sh in held:
                b, tl, lv, w = batch(sh, np.arange(len(sh)))
                out, o0 = net(b), ref(b)
                tot["nll"] += float(nll(out["time"], tl, "aware").sum())
                tot["mile"] += float((mile_nll(out["mile"], lv, tl[:, 3]).sum(1) / (lv != -1).sum(1).clamp(min=1)).sum())
                tot["kl"] += float((F.softmax(o0["win"], -1) * (F.log_softmax(o0["win"], -1) - F.log_softmax(out["win"], -1))).sum(-1).sum())
                tot["n"] += len(sh)
        n = max(1, tot["n"])
        rep = held_report(net, guard_sp, [])
        res = {"tag": tag, "held_main_nll": tot["nll"] / n, "held_mile_nll": tot["mile"] / n, "win_kl_to_ref": tot["kl"] / n, "records": tot["n"],
               "policy_ce_vs_search": rep["policy_ce_vs_search"], "top1": rep["top1_vs_search"], "value_ce_vs_outcome": rep["value_ce_vs_outcome"], "value_ce_vs_td": rep["value_ce_vs_td"]}
        print(json.dumps(res), flush=True)
        return res

    before = evaluate("before")
    t0, step = time.time(), 0
    for ep in range(a.epochs):
        net.train()
        order = rng.permutation(len(train_paths))
        for lo in range(0, len(order), 8):
            shs = [attach(Shard(train_paths[i]), Path(train_paths[i])) for i in order[lo:lo + 8]]
            plan = []
            for sh in shs:
                rows = rng.permutation(len(sh))
                plan += [(sh, rows[j:j + a.batch]) for j in range(0, len(rows), a.batch)]
            for k in rng.permutation(len(plan)):
                sh, rows = plan[k]
                b, tl, lv, w = batch(sh, rows)
                out = net(b)
                with torch.no_grad():
                    o0 = ref(b)
                lp = losses(out, b, w_value=0.0, w_vp=0.0).policy
                lt = time_loss(out, tl, lv, w, a.lam)
                la = (F.softmax(o0["win"], -1) * (F.log_softmax(o0["win"], -1) - F.log_softmax(out["win"], -1))).sum(-1).mean() + F.mse_loss(out["vp"], o0["vp"])
                loss = lp + a.w_time * lt + a.w_anchor * la
                opt.zero_grad()
                loss.backward()
                torch.nn.utils.clip_grad_norm_(net.parameters(), 1.0)
                opt.step()
                sched.step()
                step += 1
                if step % 400 == 0:
                    print(f"ep {ep} step {step}/{steps}: policy {float(lp):.3f} time {float(lt):.3f} anchor {float(la):.4f}, {time.time() - t0:.0f} s", flush=True)
        evaluate(f"epoch {ep}")
    after = evaluate("after")
    out_dir = Path(a.out)
    out_dir.mkdir(parents=True, exist_ok=True)
    write_weights(net.eval(), out_dir / "weights.t4w")
    (out_dir / "report.json").write_text(json.dumps({"before": before, "after": after, "args": vars(a)}, indent=1))
    if a.fixtures:
        write_fixtures(net, held[0], out_dir / "fixtures", n=60)


if __name__ == "__main__":
    main()
