"""Time heads for 4-player shards (docs/MCTS_SOLO.md): the main slot hazards + offsets, the VP-milestone hazards (levels 1..9 on the same 17-slot grid, level 10 =
the main hazard, no-crossing penalty), trained on a FROZEN trunk from labels that `relabel.py` derives from the records and the result lines (no replay), or from
the true solo labels (`--source solo`, the validation).

    python -m ti4mcts.time_train4 --source relab --shards DIR [DIR..] --results RES.jsonl [..] --init te-s3/weights.t4w --out RUN [--max-games N]
    python -m ti4mcts.time_train4 --source solo  --shards gen2/shards --init te-s3/weights.t4w --out RUN
"""

from __future__ import annotations

import argparse
import json
import os
import time
from pathlib import Path

import numpy as np
import torch
import torch.nn.functional as F

from .data import Shard, make_batch, read_array
from .export import read_weights, write_fixtures, write_weights
from .model import MILE_LEVELS, Config, Net
from .relabel import SLOTS as S, clock, load_game, relabel, slot_of
from .stream import find_shards
from .time_train import derived, head_forward, hazard_terms, losses, nll, valid_mask

BEYOND = 9.0


def load_net(path, schema) -> Net:
    header, weights = read_weights(path)
    cfg = Config.from_dict(header["config"])
    cfg.time, cfg.mile = True, True
    net = Net(schema, cfg)
    state = {k: torch.from_numpy(np.array(v)) for k, v in weights.items()}
    missing, unexpected = net.load_state_dict(state, strict=False)
    assert not unexpected and all(m.startswith(("t1.", "t2.", "m1.", "m2.", "u1.", "u2.")) for m in missing), (missing, unexpected)
    return net.eval()


def lv_from_solo(tl: np.ndarray) -> np.ndarray:
    """Milestone codes of true solo labels: the remaining times to each level (columns 8..16) -> the slot of the level (>= 0), masked (-1), censored."""
    n = len(tl)
    lv = np.full((n, MILE_LEVELS), -1, dtype=np.int64)
    t_now, rnd, ph, vp = tl[:, 5], tl[:, 6].astype(np.int64), tl[:, 3].astype(np.int64), tl[:, 4].astype(np.int64)
    for k in range(1, MILE_LEVELS + 1):
        ms = tl[:, 8 + k - 1]
        t_abs = t_now + np.nan_to_num(ms)
        rk = np.floor(t_abs + 1e-4).astype(np.int64) + 1
        f = t_abs - (rk - 1)
        pk = np.where(f >= 0.85, 2, 1)
        for i in range(n):
            if k <= vp[i]:
                continue
            if np.isfinite(ms[i]):
                lv[i, k - 1] = slot_of(int(rnd[i]), int(ph[i]), int(rk[i]), int(pk[i]))
            else:
                lv[i, k - 1] = -(int(min(S - 1, 12)) + 2)
    return lv


def build(args, net):
    xs, tls, lvs, games, weights = [], [], [], [], []
    results = {}
    if args.source == "relab":
        for rp in args.results:
            for line in open(rp):
                try:
                    g = json.loads(line)
                except ValueError:  # a line cut by a writer that is still running
                    continue
                if not g.get("error") and g.get("finished") and g.get("records", 1) > 0:
                    results[int(g["seed"])] = g
    paths = find_shards(args.shards)
    if args.max_games:
        paths = paths[: args.max_games]
    with torch.no_grad():
        for pth in paths:
            seed = int(Path(pth).name[1:9]) if Path(pth).name[0] == "s" else None
            if args.source == "relab":
                res = results.get(seed)
                if res is None:
                    continue
                gdat = load_game(Path(pth), res)
                lab, ms = relabel(gdat, res)
                tl = np.zeros((gdat["n"], 20), dtype=np.float32)
                tl[:, :8] = lab[:, :8]
                tl[:, 8:18] = ms
                tl[:, 18:20] = lab[:, 18:20]
                lv = lab[:, 8:17].astype(np.int64)
            else:
                tl = np.asarray(read_array(Path(pth) / "tl"), dtype=np.float32)
                lv = lv_from_solo(tl)
            sh = Shard(pth)
            for lo in range(0, len(sh), 512):
                rows = np.arange(lo, min(len(sh), lo + 512))
                b = make_batch(sh, rows)
                tokens, valid, h = net.trunk(b)
                xs.append(torch.cat([h, tokens[:, sh.schema.max_sys]], dim=-1))
            tls.append(tl)
            lvs.append(lv)
            n = len(sh)
            games.append(np.full(n, seed if seed is not None else len(games), dtype=np.int64))
            # weight min(1, 10 / records of the game) per (game, actor): the records of each seat count separately
            act = np.asarray(sh.meta("actor"))
            w = np.ones(n, dtype=np.float32)
            for a in np.unique(act):
                m = act == a
                w[m] = min(1.0, 10.0 / m.sum())
            weights.append(w)
    return {"x": torch.cat(xs), "tl": torch.from_numpy(np.concatenate(tls)), "lv": torch.from_numpy(np.concatenate(lvs)), "game": np.concatenate(games), "w": torch.from_numpy(np.concatenate(weights))}


def mile_terms(zm: torch.Tensor, phase: torch.Tensor):
    z = zm.view(-1, MILE_LEVELS, S)
    v = valid_mask(phase)[:, None, :]
    lh = F.logsigmoid(z)
    ls = F.logsigmoid(-z) * v
    incl = torch.cumsum(ls, dim=2)
    return lh, ls, incl - ls, incl, v


def mile_nll(zm: torch.Tensor, lv: torch.Tensor, phase: torch.Tensor) -> torch.Tensor:
    """[n, 9] negative log likelihood per level (0 where masked)."""
    lh, ls, excl, incl, v = mile_terms(zm, phase)
    n = zm.shape[0]
    ev = lv >= 0
    cens = lv <= -2
    s_ev = lv.clamp(min=0, max=S - 1)
    cs = (-(lv + 2)).clamp(min=0, max=S - 1)
    ii, kk = torch.arange(n)[:, None], torch.arange(MILE_LEVELS)[None]
    l_ev = -(lh[ii, kk, s_ev] + excl[ii, kk, s_ev])
    l_beyond = -incl[:, :, -1]
    l_cens = -incl[ii, kk, cs]
    out = torch.where(ev & (lv < S), l_ev, torch.zeros_like(l_ev))
    out = torch.where(ev & (lv >= S), l_beyond, out)
    out = torch.where(cens & (-(lv + 2) >= 0), l_cens, out)
    return out


def crossing(zm: torch.Tensor, z_main: torch.Tensor, lv: torch.Tensor, phase: torch.Tensor) -> torch.Tensor:
    """No-crossing penalty: P(reach level k+1 by slot s) must not exceed P(reach level k by slot s) (level 10 = the main hazards)."""
    _, _, _, incl, _ = mile_terms(zm, phase)
    F_lv = 1 - torch.exp(incl)  # [n, 9, S]
    _, _, _, incl_m, _ = hazard_terms(z_main, phase)
    F_all = torch.cat([F_lv, (1 - torch.exp(incl_m))[:, None]], dim=1)  # [n, 10, S]
    both = (lv != -1)  # level k unmasked
    both = torch.cat([both, torch.ones(lv.shape[0], 1, dtype=torch.bool)], 1)
    pen = F.relu(F_all[:, 1:] - F_all[:, :-1]) * (both[:, 1:] & both[:, :-1])[:, :, None]
    return pen.sum((1, 2))


def total_loss(net, x, tl, lv, w, lam):
    z = head_forward(net, x)
    zm = net.m2(F.relu(net.m1(x)))
    l_main, _ = losses(net, x, tl, w)
    l_m = (w * mile_nll(zm, lv, tl[:, 3]).sum(1) / (lv != -1).sum(1).clamp(min=1)).sum() / w.sum()
    pen = (w * crossing(zm, z[:, :S], lv, tl[:, 3])).sum() / w.sum()
    return l_main + l_m + lam * pen, (float(l_main), float(l_m), float(pen))


@torch.no_grad()
def calibrate(net: Net, d: dict, rows: torch.Tensor) -> dict:
    x, tl, lv = d["x"][rows], d["tl"][rows], d["lv"][rows]
    z = head_forward(net, x)
    zm = net.m2(F.relu(net.m1(x)))
    out = {"records": int(len(rows)), "main_nll": float(nll(z, tl, "aware").mean()), "mile_nll": float((mile_nll(zm, lv, tl[:, 3]).sum(1) / (lv != -1).sum(1).clamp(min=1)).mean()),
           "crossing": float(crossing(zm, z[:, :S], lv, tl[:, 3]).mean())}
    # hazard calibration per slot (censoring-aware): predicted mean hazard vs events / at risk, main head and levels 3, 6, 9
    def haz(zh, slot, event, phase):
        h = torch.sigmoid(zh)
        v = valid_mask(phase)
        res = []
        for j in range(S):
            at = v[:, j] & (slot >= j)  # not won and not censored before slot j
            ev = at & event & (slot == j)
            if int(at.sum()) >= 50:
                res.append((j, int(at.sum()), float(h[at, j].mean()), float(ev.sum() / at.sum())))
        return res
    out["main_hazard"] = haz(z[:, :S], tl[:, 0].long(), tl[:, 1] > 0.5, tl[:, 3])
    for k in (3, 6, 9):
        code = lv[:, k - 1]
        okm = code != -1
        ev = code >= 0
        slot = torch.where(ev, code, -(code + 2))
        out[f"level{k}_hazard"] = haz(zm.view(-1, MILE_LEVELS, S)[okm][:, k - 1], slot[okm], ev[okm], tl[okm][:, 3])
    p, beyond, et = derived(z, tl[:, 3])
    evm = tl[:, 1] > 0.5
    out["mean_remaining_pred_winners"] = float(et[evm].mean())
    out["mean_remaining_true_winners"] = float(tl[evm, 2].mean())
    return out


def main(argv=None) -> None:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--source", choices=["relab", "solo"], required=True)
    ap.add_argument("--shards", nargs="+", required=True)
    ap.add_argument("--results", nargs="*", default=[])
    ap.add_argument("--init", required=True)
    ap.add_argument("--out", required=True)
    ap.add_argument("--epochs", type=int, default=30)
    ap.add_argument("--lr", type=float, default=2e-3)
    ap.add_argument("--lam", type=float, default=2.0)
    ap.add_argument("--max-games", type=int, default=0)
    ap.add_argument("--threads", type=int, default=3)
    ap.add_argument("--cache", default=None)
    ap.add_argument("--fixtures", action="store_true")
    args = ap.parse_args(argv)
    torch.set_num_threads(args.threads)
    first = Shard(find_shards(args.shards)[0])
    net = load_net(args.init, first.schema)
    cache = Path(args.cache) if args.cache else None
    if cache and cache.exists():
        d = torch.load(cache, weights_only=False)
    else:
        t0 = time.time()
        d = build(args, net)
        print(f"features {tuple(d['x'].shape)} in {time.time() - t0:.0f} s")
        if cache:
            torch.save(d, cache)
    game = d["game"]
    held_g = (game // 1) % 10 == 9 if args.source == "relab" else ((game - 20_000_016) // 24) % 10 == 9
    held = torch.from_numpy(np.nonzero(held_g)[0])
    train = torch.from_numpy(np.nonzero(~held_g)[0])
    print(f"records {len(game)}: train {len(train)} held {len(held)}")
    for p in net.parameters():
        p.requires_grad_(False)
    params = list(net.t1.parameters()) + list(net.t2.parameters()) + list(net.m1.parameters()) + list(net.m2.parameters())
    for p in params:
        p.requires_grad_(True)
    opt = torch.optim.Adam(params, lr=args.lr, weight_decay=1e-5)
    g = torch.Generator().manual_seed(0)
    best, best_state = 1e9, None
    for ep in range(args.epochs):
        perm = train[torch.randperm(len(train), generator=g)]
        for lo in range(0, len(perm), 512):
            r = perm[lo:lo + 512]
            loss, parts = total_loss(net, d["x"][r], d["tl"][r], d["lv"][r], d["w"][r], args.lam)
            opt.zero_grad()
            loss.backward()
            opt.step()
        with torch.no_grad():
            z = head_forward(net, d["x"][held])
            zm = net.m2(F.relu(net.m1(d["x"][held])))
            hl = float(nll(z, d["tl"][held], "aware").mean()) + float((mile_nll(zm, d["lv"][held], d["tl"][held][:, 3]).sum(1) / (d["lv"][held] != -1).sum(1).clamp(min=1)).mean())
        if hl < best:
            best, best_state = hl, {k: v.clone() for k, v in net.state_dict().items() if k.startswith(("t1.", "t2.", "m1.", "m2."))}
        if ep % 5 == 0 or ep == args.epochs - 1:
            print(f"epoch {ep}: loss {float(loss):.3f} parts {parts}, held {hl:.4f}", flush=True)
    net.load_state_dict(best_state, strict=False)
    rep = {"held": calibrate(net, d, held), "train": calibrate(net, d, train), "args": vars(args)}
    out = Path(args.out)
    out.mkdir(parents=True, exist_ok=True)
    (out / "report.json").write_text(json.dumps(rep, indent=1))
    write_weights(net.eval(), out / "weights.t4w")
    print(json.dumps({k: v for k, v in rep["held"].items() if not k.endswith("hazard")}))
    if args.fixtures:
        write_fixtures(net, first if False else Shard(find_shards(args.shards)[0]), out / "fixtures", n=60)


if __name__ == "__main__":
    main()
