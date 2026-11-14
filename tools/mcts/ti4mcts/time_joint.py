"""Trunk fine-tuning with the time loss (docs/MCTS_SOLO.md, step 1 of the follow-up): the whole net is trained on the solo games with
  policy CE (the search's improved policy) + w_time * (censoring-aware slot-hazard NLL + 0.5 offset + 0.5 milestone loss)
  + w_anchor * KL(frozen reference win head || win head) + w_anchor * MSE(vp head vs reference)
The solo games' win labels are all 1 (the seat always wins), so the win and VP heads are held to the frozen REFERENCE net (te-s3) by distillation,
not trained on the solo outcome.

    python -m ti4mcts.time_joint --shards DIR [DIR..] --init P1/weights.t4w --ref te-s3/weights.t4w --out RUN [--epochs 3] [--lr 1e-4]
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
from .export import load_net, write_fixtures, write_weights
from .model import losses
from .stream import find_shards
from .time_train import S, derived, hazard_terms, nll


def tl_losses(z: torch.Tensor, tl: torch.Tensor, w: torch.Tensor):
    l_nll = nll(z, tl, "aware")
    slot, event = tl[:, 0].long(), tl[:, 1] > 0.5
    win_in = event & (slot < S)
    off = z[:, S:2 * S].gather(1, slot.clamp(min=0, max=S - 1)[:, None])[:, 0]
    l_off = torch.where(win_in, F.huber_loss(off, tl[:, 2], reduction="none"), torch.zeros_like(off))
    ms = tl[:, 8:18]
    ok = ~torch.isnan(ms)
    l_ms = torch.where(ok, F.huber_loss(z[:, 2 * S:], torch.nan_to_num(ms), reduction="none"), torch.zeros_like(ms)).sum(1) / ok.sum(1).clamp(min=1)
    return (w * (l_nll + 0.5 * l_off + 0.5 * l_ms)).sum() / w.sum().clamp(min=1e-9), l_nll


def game_weights(sh: Shard) -> np.ndarray:
    keys = sh.game_keys()
    _, inv, cnt = np.unique(keys, return_inverse=True, return_counts=True)
    return np.minimum(1.0, 10.0 / cnt[inv]).astype(np.float32)


def is_held(sh_seed0: int, mod: int = 10, upto: int = 3000) -> bool:
    if sh_seed0 >= 50_000_000:
        return ((sh_seed0 - 50_000_016) // 24) % mod == mod - 1
    gi = (sh_seed0 - 20_000_016) // 24
    return gi < upto and gi % mod == mod - 1


def load(paths):
    out = []
    for p in paths:
        sh = Shard(p)
        sh.a["tl"] = np.asarray(read_array(Path(p) / "tl"), dtype=np.float32)
        sh.gw = game_weights(sh)
        out.append(sh)
    return out


def split(shards):
    tr, he = [], []
    for sh in shards:
        seeds = sh.game_keys() // 1_000_003
        mask = np.array([is_held(int(s)) for s in seeds])
        (he if mask.all() else tr).append(sh)  # per-game shards: one game each
    return tr, he


def batch(sh: Shard, rows: np.ndarray):
    rows = np.sort(rows)
    b = make_batch(sh, rows)
    b["w_policy"] = torch.ones(len(rows))
    return b, torch.from_numpy(sh.a["tl"][rows]), torch.from_numpy(sh.gw[rows])


def main(argv=None) -> None:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--shards", nargs="+", required=True)
    ap.add_argument("--held-shards", nargs="+", required=True)
    ap.add_argument("--init", required=True)
    ap.add_argument("--ref", required=True)
    ap.add_argument("--out", required=True)
    ap.add_argument("--epochs", type=int, default=3)
    ap.add_argument("--lr", type=float, default=1e-4)
    ap.add_argument("--w-time", type=float, default=1.0)
    ap.add_argument("--w-anchor", type=float, default=2.0)
    ap.add_argument("--w-policy", type=float, default=1.0)
    ap.add_argument("--batch", type=int, default=256)
    ap.add_argument("--threads", type=int, default=3)
    ap.add_argument("--fixtures", action="store_true")
    args = ap.parse_args(argv)
    torch.set_num_threads(args.threads)
    train, held = load(find_shards(args.shards)), load(find_shards(args.held_shards))
    shards = train
    print(f"games: train {len(train)} held {len(held)}")
    net = load_net(args.init, shards[0].schema)
    ref = load_net(args.ref, shards[0].schema)
    for p in ref.parameters():
        p.requires_grad_(False)
    opt = torch.optim.AdamW(net.parameters(), lr=args.lr, weight_decay=1e-4)
    rng = np.random.default_rng(0)
    total = args.epochs * sum(len(s) for s in train) // args.batch
    sched = torch.optim.lr_scheduler.LambdaLR(opt, lambda k: min(1.0, (k + 1) / 50) * (0.1 + 0.9 * 0.5 * (1 + np.cos(np.pi * min(1.0, k / max(1, total))))))

    def evaluate():
        net.eval()
        tot = {"nll": 0.0, "pol": 0.0, "win_kl": 0.0, "n": 0}
        et_err = []
        with torch.no_grad():
            for sh in held:
                rows = np.arange(len(sh))
                b, tl, w = batch(sh, rows)
                out, o0 = net(b), ref(b)
                l = losses(out, b, w_value=0.0, w_vp=0.0)
                z = out["time"]
                lz = nll(z, tl, "aware")
                p, beyond, et = derived(z, tl[:, 3])
                ev = tl[:, 1] > 0.5
                et_err.append((et - tl[:, 2])[ev].abs())
                kl = (F.softmax(o0["win"], -1) * (F.log_softmax(o0["win"], -1) - F.log_softmax(out["win"], -1))).sum(-1)
                n = len(rows)
                tot["nll"] += float(lz.sum()); tot["pol"] += float(l.policy) * n; tot["win_kl"] += float(kl.sum()); tot["n"] += n
        n = max(1, tot["n"])
        return {"held_time_nll": tot["nll"] / n, "held_policy_ce": tot["pol"] / n, "held_win_kl_to_ref": tot["win_kl"] / n, "mae_remaining": float(torch.cat(et_err).mean()), "records": tot["n"]}

    before = evaluate()
    print("before", json.dumps(before))
    step, t0 = 0, time.time()
    for ep in range(args.epochs):
        net.train()
        order = rng.permutation(len(train))
        plan = []
        for i in order[: len(order)]:
            sh = train[i]
            rows = rng.permutation(len(sh))
            plan += [(sh, rows[j:j + args.batch]) for j in range(0, len(rows), args.batch)]
        # small per-game shards: merge batches across games by shuffling the plan
        for k in rng.permutation(len(plan)):
            sh, rows = plan[k]
            b, tl, w = batch(sh, rows)
            out = net(b)
            with torch.no_grad():
                o0 = ref(b)
            lp = losses(out, b, w_value=0.0, w_vp=0.0).policy
            lt, _ = tl_losses(out["time"], tl, w)
            la = (F.softmax(o0["win"], -1) * (F.log_softmax(o0["win"], -1) - F.log_softmax(out["win"], -1))).sum(-1).mean() + F.mse_loss(out["vp"], o0["vp"])
            loss = args.w_policy * lp + args.w_time * lt + args.w_anchor * la
            opt.zero_grad()
            loss.backward()
            torch.nn.utils.clip_grad_norm_(net.parameters(), 1.0)
            opt.step()
            sched.step()
            step += 1
            if step % 200 == 0:
                print(f"ep {ep} step {step}: policy {float(lp):.3f} time {float(lt):.3f} anchor {float(la):.4f}, {time.time() - t0:.0f} s", flush=True)
        print(f"epoch {ep}: held", json.dumps(evaluate()), flush=True)
    after = evaluate()
    out_dir = Path(args.out)
    out_dir.mkdir(parents=True, exist_ok=True)
    write_weights(net.eval(), out_dir / "weights.t4w")
    torch.save(net.state_dict(), out_dir / "model.pt")
    (out_dir / "report.json").write_text(json.dumps({"before": before, "after": after, "args": vars(args)}, indent=1))
    print("after", json.dumps(after))
    if args.fixtures:
        write_fixtures(net, shards[0], out_dir / "fixtures", n=60)


if __name__ == "__main__":
    main()
