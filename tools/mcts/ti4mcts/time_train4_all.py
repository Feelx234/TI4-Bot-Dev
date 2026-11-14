"""The seat-general 4-player time + milestone heads (docs/MCTS_SOLO.md): the same heads read EVERY seat's token and are trained with the labels of every seat at each
recorded decision (the relabeller knows each seat's win or censoring and VP track), so the rivals' time and milestone readings are calibrated too.

    python -m ti4mcts.time_train4_all --shards DIR.. --results RES.jsonl.. --init ck5/weights.t4w --out RUN [--epochs 12] [--max-games N] [--cache C.pt]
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
from .export import read_weights, write_fixtures, write_weights
from .model import Config, Net
from .relabel import load_game, relabel
from .stream import find_shards
from .time_train import head_forward, nll
from .time_train4 import calibrate, mile_nll, total_loss


def load_net_all(path, schema) -> Net:
    header, weights = read_weights(path)
    cfg = Config.from_dict(header["config"])
    cfg.time, cfg.mile, cfg.time_all = True, True, True
    net = Net(schema, cfg)
    state = {k: torch.from_numpy(np.array(v)) for k, v in weights.items()}
    missing, unexpected = net.load_state_dict(state, strict=False)
    assert not unexpected and all(m.startswith(("t1.", "t2.", "m1.", "m2.", "u1.", "u2.", "rivals_flag")) for m in missing), (missing, unexpected)
    return net.eval()


def build(args, net):
    results = {}
    for rp in args.results:
        for line in open(rp):
            try:
                g = json.loads(line)
            except ValueError:  # a line cut by a writer that is still running
                continue
            if not g.get("error") and g.get("finished") and g.get("records", 1) > 0:
                results[int(g["seed"])] = g
    paths = [p for p in find_shards(args.shards) if Path(p).name[0] == "s" and int(Path(p).name[1:9]) in results]
    if args.max_games:
        paths = paths[: args.max_games]
    xs, tls, lvs, games, ws = [], [], [], [], []
    with torch.no_grad():
        for pth in paths:
            seed = int(Path(pth).name[1:9])
            res = results[seed]
            g = load_game(Path(pth), res)
            sh = Shard(pth)
            n = len(sh)
            tl_s = np.zeros((n, 4, 20), dtype=np.float32)
            lv_s = np.zeros((n, 4, 9), dtype=np.int16)
            for k in range(4):
                g2 = dict(g)
                g2["actor"] = g["rel"][:, k]
                lab, ms = relabel(g2, res)
                tl_s[:, k, :8] = lab[:, :8]
                tl_s[:, k, 8:18] = ms
                tl_s[:, k, 18:20] = lab[:, 18:20]
                lv_s[:, k] = lab[:, 8:17].astype(np.int16)
            for lo in range(0, n, 512):
                rows = np.arange(lo, min(n, lo + 512))
                b = make_batch(sh, rows)
                tokens, valid, h = net.trunk(b)
                st = sh.schema
                seat_tok = tokens[:, st.max_sys : st.max_sys + st.seats]
                x = torch.cat([h[:, None].expand(-1, st.seats, -1), seat_tok], dim=-1)  # [b, 4, 3d]
                xs.append(x.half())
            tls.append(tl_s)
            lvs.append(lv_s)
            games.append(np.full(n, seed, dtype=np.int64))
            act = np.asarray(sh.meta("actor"))
            w = np.ones(n, dtype=np.float32)
            for a in np.unique(act):
                m = act == a
                w[m] = min(1.0, 10.0 / m.sum())
            ws.append(w)
    return {"x": torch.cat(xs), "tl": torch.from_numpy(np.concatenate(tls)), "lv": torch.from_numpy(np.concatenate(lvs)), "game": np.concatenate(games), "w": torch.from_numpy(np.concatenate(ws))}


def main(argv=None) -> None:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--shards", nargs="+", required=True)
    ap.add_argument("--results", nargs="+", required=True)
    ap.add_argument("--init", required=True)
    ap.add_argument("--out", required=True)
    ap.add_argument("--epochs", type=int, default=12)
    ap.add_argument("--lr", type=float, default=2e-3)
    ap.add_argument("--lam", type=float, default=2.0)
    ap.add_argument("--max-games", type=int, default=0)
    ap.add_argument("--threads", type=int, default=3)
    ap.add_argument("--cache", default=None)
    ap.add_argument("--fixtures", action="store_true")
    args = ap.parse_args(argv)
    torch.set_num_threads(args.threads)
    first = Shard(find_shards(args.shards)[0])
    net = load_net_all(args.init, first.schema)
    cache = Path(args.cache) if args.cache else None
    if cache and cache.exists():
        d = torch.load(cache, weights_only=False)
    else:
        t0 = time.time()
        d = build(args, net)
        print(f"features {tuple(d['x'].shape)} in {time.time() - t0:.0f} s", flush=True)
        if cache:
            torch.save(d, cache)
    held_g = d["game"] % 10 == 9
    held = torch.from_numpy(np.nonzero(held_g)[0])
    train = torch.from_numpy(np.nonzero(~held_g)[0])
    print(f"records {len(held_g)}: train {len(train)} held {len(held)}", flush=True)
    for p in net.parameters():
        p.requires_grad_(False)
    params = list(net.t1.parameters()) + list(net.t2.parameters()) + list(net.m1.parameters()) + list(net.m2.parameters())
    for p in params:
        p.requires_grad_(True)
    opt = torch.optim.Adam(params, lr=args.lr, weight_decay=1e-5)
    g = torch.Generator().manual_seed(0)

    def flat(r):
        return d["x"][r].float().reshape(-1, d["x"].shape[-1]), d["tl"][r].reshape(-1, 20), d["lv"][r].long().reshape(-1, 9), d["w"][r].repeat_interleave(4)

    best, best_state = 1e9, None
    for ep in range(args.epochs):
        perm = train[torch.randperm(len(train), generator=g)]
        for lo in range(0, len(perm), 256):
            x, tl, lv, w = flat(perm[lo:lo + 256])
            loss, parts = total_loss(net, x, tl, lv, w, args.lam)
            opt.zero_grad()
            loss.backward()
            opt.step()
        with torch.no_grad():
            x, tl, lv, w = flat(held)
            z = head_forward(net, x)
            zm = net.m2(F.relu(net.m1(x)))
            hl = float(nll(z, tl, "aware").mean()) + float((mile_nll(zm, lv, tl[:, 3]).sum(1) / (lv != -1).sum(1).clamp(min=1)).mean())
        if hl < best:
            best, best_state = hl, {k: v.clone() for k, v in net.state_dict().items() if k.startswith(("t1.", "t2.", "m1.", "m2."))}
        print(f"epoch {ep}: loss {float(loss):.3f}, held {hl:.4f}", flush=True)
    net.load_state_dict(best_state, strict=False)
    rep = {}
    for k in range(4):
        rows = held
        dd = {"x": d["x"][rows][:, k].float(), "tl": d["tl"][rows][:, k], "lv": d["lv"][rows][:, k].long()}
        rep[f"seat{k}"] = calibrate(net, dd, torch.arange(len(rows)))
        print(f"relative seat {k}: main nll {rep[f'seat{k}']['main_nll']:.3f} mile nll {rep[f'seat{k}']['mile_nll']:.3f}", flush=True)
    out = Path(args.out)
    out.mkdir(parents=True, exist_ok=True)
    (out / "report.json").write_text(json.dumps({"held": rep, "args": vars(args)}, indent=1))
    write_weights(net.eval(), out / "weights.t4w")
    if args.fixtures:
        write_fixtures(net, first, out / "fixtures", n=60)


if __name__ == "__main__":
    main()
