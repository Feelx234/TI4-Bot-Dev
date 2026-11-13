"""The solo line's time heads on a FROZEN trunk (docs/MCTS_SOLO.md): phase-aligned slot hazards (censoring-aware discrete-time loss), the expected
clock offset of a win in each slot, and the VP-milestone remaining times, trained from the `tl.npy` labels of `mcts_tables --time-labels` shards.

    python -m ti4mcts.time_train --shards DIR [DIR..] --init te-s3/weights.t4w --out RUN [--held-mod 10] [--epochs 40] [--cut T] [--naive drop|cutoff]

`--cut T`: administrative censoring (the labels are rewritten as if every game stopped at clock T): the test of the loss against the naive treatments
(`--naive drop`: censored records dropped; `--naive cutoff`: the cutoff taken as the victory time), evaluated on the uncensored held-out labels.
"""

from __future__ import annotations

import argparse
import json
import math
import time
from pathlib import Path

import numpy as np
import torch
import torch.nn.functional as F

from .data import Shard, make_batch
from .export import read_weights, write_fixtures, write_weights
from .model import TIME_OUT, TIME_SLOTS, Config, Net
from .stream import find_shards

S = TIME_SLOTS
BEYOND_OFFSET = 9.0


def load_net_time(path: str | Path, schema, two: bool = False) -> Net:
    """The net of `path` with a fresh time head (`t1`, `t2`; with `two` also the first-win head `u1`, `u2`) on top; every other tensor as saved."""
    header, weights = read_weights(path)
    cfg = Config.from_dict(header["config"])
    cfg.time = True
    cfg.time2 = two or cfg.time2
    net = Net(schema, cfg)
    state = {k: torch.from_numpy(np.array(v)) for k, v in weights.items()}
    missing, unexpected = net.load_state_dict(state, strict=False)
    assert not unexpected and all(m.startswith(("t1.", "t2.", "u1.", "u2.")) for m in missing), (missing, unexpected)
    return net.eval()


def features(net: Net, shards: list[Shard], batch: int = 512) -> dict:
    """Frozen trunk: per record the head input [h, actor seat token] and the labels."""
    xs, tls, game, nrec, facs, acts = [], [], [], [], [], []
    with torch.no_grad():
        for sh in shards:
            tl = np.asarray(sh.a["tl"]) if "tl" in sh.a else None
            if tl is None:
                continue
            keys = sh.game_keys()
            for lo in range(0, len(sh), batch):
                rows = np.arange(lo, min(len(sh), lo + batch))
                b = make_batch(sh, rows)
                tokens, valid, h = net.trunk(b)
                xs.append(torch.cat([h, tokens[:, sh.schema.max_sys]], dim=-1))
            tls.append(tl)
            game.append(keys)
            facs.append(np.asarray(sh.meta('faction')))
            acts.append(np.asarray(sh.meta('actor')))
    x = torch.cat(xs)
    tl = torch.from_numpy(np.concatenate(tls).astype(np.float32))
    g = np.concatenate(game)
    _, inv, cnt = np.unique(g, return_inverse=True, return_counts=True)
    w = torch.from_numpy(np.minimum(1.0, 10.0 / cnt[inv]).astype(np.float32))
    return {"x": x, "tl": tl, "game": g, "w": w, "fac": np.concatenate(facs), "actor": np.concatenate(acts)}


def head_forward(net: Net, x: torch.Tensor, which: str = "time") -> torch.Tensor:
    if which == "time2":
        return net.u2(F.relu(net.u1(x)))
    return net.t2(F.relu(net.t1(x)))


def first_win_labels(tl: torch.Tensor) -> torch.Tensor:
    """The labels of the first-win head: the game-end slot and offset (columns 18, 19), always an event (a capped game survives every slot)."""
    t2 = tl.clone()
    t2[:, 0] = tl[:, 18]
    t2[:, 1] = 1.0
    t2[:, 2] = tl[:, 19]
    t2[:, 8:18] = float("nan")
    return t2


def valid_mask(phase: torch.Tensor) -> torch.Tensor:
    v = torch.ones(phase.shape[0], S, dtype=torch.bool)
    v[:, 0:2] = (phase < 2)[:, None]
    return v


def hazard_terms(z: torch.Tensor, phase: torch.Tensor):
    """log h, log(1-h) masked by the slot validity, the cumulative survival log before / after each slot."""
    v = valid_mask(phase)
    lh = F.logsigmoid(z[:, :S])
    ls = F.logsigmoid(-z[:, :S]) * v
    incl = torch.cumsum(ls, dim=1)
    excl = incl - ls
    return lh, ls, excl, incl, v


def nll(z: torch.Tensor, tl: torch.Tensor, mode: str = "aware") -> torch.Tensor:
    """Per-record negative log likelihood of the label (slot, event) under the hazards."""
    slot, event, phase = tl[:, 0].long(), tl[:, 1] > 0.5, tl[:, 3]
    lh, ls, excl, incl, v = hazard_terms(z, phase)
    n = z.shape[0]
    idx = torch.arange(n)
    s_c = slot.clamp(min=0, max=S - 1)
    win_in = event & (slot < S)
    out = torch.zeros(n)
    out = torch.where(win_in, -(lh[idx, s_c] + excl[idx, s_c]), out)
    out = torch.where(event & (slot >= S), -incl[:, -1], out)
    if mode == "aware":
        out = torch.where(~event & (slot >= 0), -incl[idx, s_c.clamp(min=0)], out)
    return out


def losses(net: Net, x: torch.Tensor, tl: torch.Tensor, w: torch.Tensor, mode: str = "aware", which: str = "time"):
    z = head_forward(net, x, which)
    keep = torch.ones_like(w, dtype=torch.bool) if mode != "drop" else tl[:, 1] > 0.5
    l_nll = nll(z, tl, mode)
    slot, event = tl[:, 0].long(), tl[:, 1] > 0.5
    win_in = event & (slot < S)
    off_pred = z[:, S:2 * S].gather(1, slot.clamp(min=0, max=S - 1)[:, None])[:, 0]
    l_off = torch.where(win_in, F.huber_loss(off_pred, tl[:, 2], reduction="none", delta=1.0), torch.zeros_like(off_pred))
    ms = tl[:, 8:18]
    ok = ~torch.isnan(ms)
    l_ms = torch.where(ok, F.huber_loss(z[:, 2 * S:], torch.nan_to_num(ms), reduction="none", delta=1.0), torch.zeros_like(ms)).sum(1) / ok.sum(1).clamp(min=1)
    tot = (w * keep.float() * (l_nll + 0.5 * l_off + 0.5 * l_ms)).sum() / (w * keep.float()).sum().clamp(min=1e-9)
    return tot, l_nll


def derived(z: torch.Tensor, phase: torch.Tensor):
    """P(win in slot s) [n, S], the mass beyond the horizon, E[T] (rounds, from the slot offsets) per record."""
    lh, ls, excl, incl, v = hazard_terms(z, phase)
    p = torch.exp(lh + excl) * v
    beyond = torch.exp(incl[:, -1])
    off = z[:, S:2 * S].clamp(min=0.0)
    et = (p * off).sum(1) + beyond * BEYOND_OFFSET
    return p, beyond, et


def apply_cut(tl: torch.Tensor, cut: float, mode: str) -> torch.Tensor:
    """Administrative censoring at clock `cut`: a win later than the cut becomes censored at the slot of the cut (`mode` cutoff: an event there)."""
    tl = tl.clone()
    t_win = tl[:, 5] + tl[:, 2]
    late = (tl[:, 1] > 0.5) & (t_win > cut)
    rnd = torch.tensor(math.floor(cut))
    # censoring slot: the last slot that ends before the cut: status slot of round floor(cut) (cut is a round boundary in the experiments)
    d = (rnd - tl[:, 6]).clamp(min=0)
    cs = torch.where(d == 0, torch.full_like(d, 2.0), 3 + 2 * (d - 1) + 1).clamp(max=S - 1)
    tl[late, 0] = cs[late]
    tl[late, 1] = 0.0
    if mode == "cutoff":
        tl[late, 1] = 1.0
        tl[late, 2] = (cut - tl[late, 5]).clamp(min=0)
    return tl


def evaluate(net: Net, d: dict, rows: torch.Tensor, tl_true: torch.Tensor, which: str = "time") -> dict:
    with torch.no_grad():
        z = head_forward(net, d["x"][rows], which)
        tl = tl_true[rows]
        p, beyond, et = derived(z, tl[:, 3])
        l = nll(z, tl, "aware")
        true_rem = tl[:, 2]
        ev = tl[:, 1] > 0.5
        lh, ls, excl, incl, v = hazard_terms(z, tl[:, 3])
        pred_by = 1 - torch.exp(incl)  # P(win by the end of slot j)
        slot = tl[:, 0].long()
        emp_by = (slot[:, None] <= torch.arange(S)[None]) & ev[:, None]
        cal = []
        for j in range(S):
            m = v[:, j]
            if m.sum() < 30:
                continue
            cal.append((j, int(m.sum()), float(pred_by[m, j].mean()), float(emp_by[m, j].float().mean())))
        # prior: the marginal slot distribution per record's own validity (hazard from counts), log loss of the empirical distribution
        return {"records": int(len(rows)), "nll": float(l.mean()), "pred_mean_remaining": float(et.mean()), "true_mean_remaining": float(true_rem[ev].mean()),
                "mae_remaining": float((et - true_rem)[ev].abs().mean()), "corr": float(np.corrcoef(et[ev].numpy(), true_rem[ev].numpy())[0, 1]),
                "calibration": cal}


def main(argv=None) -> None:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--shards", nargs="+", required=True)
    ap.add_argument("--init", required=True)
    ap.add_argument("--out", required=True)
    ap.add_argument("--held-mod", type=int, default=10)
    ap.add_argument("--epochs", type=int, default=60)
    ap.add_argument("--lr", type=float, default=2e-3)
    ap.add_argument("--cut", type=float, default=None)
    ap.add_argument("--naive", default="aware", choices=["aware", "drop", "cutoff"])
    ap.add_argument("--eval-shards", nargs="*", default=None, help="held-out games from ANOTHER generator (e.g. the strong player): the shards of --shards are all training then")
    ap.add_argument("--held-upto", type=int, default=None, help="held-out = every held-mod-th game among the first N games only (a fixed held set across the stages; later games all train)")
    ap.add_argument("--games", type=int, default=None, help="train on the first N games by seed order (the held-out games stay the same: the learning curve)")
    ap.add_argument("--threads", type=int, default=3)
    ap.add_argument("--two", action="store_true", help="the two-seat setup: also train the first-win head (u1, u2) on the game-end labels (columns 18, 19)")
    ap.add_argument("--fixtures", action="store_true")
    ap.add_argument("--cache", default=None, help="a .pt file: the features are computed once and kept there")
    args = ap.parse_args(argv)
    torch.set_num_threads(args.threads)
    from .data import read_array

    def load_shards(dirs):
        paths = find_shards(dirs)
        out = [Shard(p) for p in paths]
        for sh, p in zip(out, paths):
            try:
                sh.a["tl"] = read_array(Path(p) / "tl")
            except Exception:
                pass
        return out

    shards = load_shards(args.shards)
    net = load_net_time(args.init, shards[0].schema, args.two)
    out = Path(args.out)
    out.mkdir(parents=True, exist_ok=True)
    cache = Path(args.cache) if args.cache else None
    if cache and cache.exists():
        d = torch.load(cache, weights_only=False)
    else:
        t0 = time.time()
        d = features(net, shards)
        print(f"features {tuple(d['x'].shape)} in {time.time() - t0:.0f} s")
        if cache:
            torch.save(d, cache)
    if args.eval_shards:
        de = features(net, load_shards(args.eval_shards))
        d = {"x": torch.cat([d["x"], de["x"]]), "tl": torch.cat([d["tl"], de["tl"]]), "game": np.concatenate([d["game"], de["game"]]), "w": torch.cat([d["w"], de["w"]]), "fac": np.concatenate([d["fac"], de["fac"]]), "actor": np.concatenate([d["actor"], de["actor"]])}
        n_train = len(d["x"]) - len(de["x"])
    game = d["game"]
    held_game = ((game // 1_000_003) // 24) % args.held_mod == args.held_mod - 1  # by seed, whole games
    if args.held_upto:
        gi = ((game // 1_000_003) - 20_000_016) // 24
        held_game = (gi < args.held_upto) & (gi % args.held_mod == args.held_mod - 1)
        sd = game // 1_000_003
        gn = (sd - 50_000_016) // 24  # the distillation batch (seeds 50,000,016+24i): every held-mod-th game held out as well
        held_game = held_game | ((sd >= 50_000_000) & (sd < 60_000_000) & (gn % args.held_mod == args.held_mod - 1))
        held_game = held_game | ((sd >= 60_000_000) & (sd < 70_000_000) & ((sd - 60_000_000) % args.held_mod == args.held_mod - 1))  # the faction/place batch (seeds 60,000,000+i)
        held_game = held_game | ((sd >= 70_000_000) & ((sd - 70_000_000) % args.held_mod == args.held_mod - 1))  # the two-seat batch (seeds 70,000,000+i)
    if args.eval_shards:
        held_game = np.arange(len(game)) >= n_train
    held = torch.from_numpy(np.nonzero(held_game)[0])
    gidx = ((game // 1_000_003) - 20_000_016) // 24
    keep = ~held_game if args.games is None else (~held_game) & (gidx < args.games)
    train = torch.from_numpy(np.nonzero(keep)[0])
    tl_true = d["tl"]
    tl_train = tl_true if args.cut is None else apply_cut(tl_true, args.cut, "cutoff" if args.naive == "cutoff" else "aware")
    print(f"records {len(tl_true)}: train {len(train)} held {len(held)}" + (f", cut at {args.cut} ({'%.0f' % float((tl_train[:, 1] < .5).float().mean() * 100)} % censored)" if args.cut else ""))
    params = list(net.t1.parameters()) + list(net.t2.parameters()) + (list(net.u1.parameters()) + list(net.u2.parameters()) if args.two else [])
    for p in net.parameters():
        p.requires_grad_(False)
    for p in params:
        p.requires_grad_(True)
    opt = torch.optim.Adam(params, lr=args.lr, weight_decay=1e-5)
    g = torch.Generator().manual_seed(0)
    best, best_state = 1e9, None
    for ep in range(args.epochs):
        perm = train[torch.randperm(len(train), generator=g)]
        for lo in range(0, len(perm), 512):
            r = perm[lo:lo + 512]
            loss, _ = losses(net, d["x"][r], tl_train[r], d["w"][r], args.naive if args.naive != "cutoff" else "aware")
            if args.two:
                loss = loss + losses(net, d["x"][r], first_win_labels(tl_train[r]), d["w"][r], "aware", "time2")[0]
            opt.zero_grad()
            loss.backward()
            opt.step()
        with torch.no_grad():
            z = head_forward(net, d["x"][held])
            hl = float(nll(z, tl_true[held], "aware").mean())
            if args.two:
                hl += float(nll(head_forward(net, d["x"][held], "time2"), first_win_labels(tl_true[held]), "aware").mean())
        if hl < best:
            best, best_state = hl, {k: v.clone() for k, v in net.state_dict().items() if k.startswith(("t1.", "t2.", "u1.", "u2."))}
        if ep % 10 == 0 or ep == args.epochs - 1:
            print(f"epoch {ep}: train loss {float(loss):.4f}, held nll {hl:.4f}")
    net.load_state_dict(best_state, strict=False)
    rep = {"train": evaluate(net, d, train, tl_true), "held": evaluate(net, d, held, tl_true), "args": vars(args)}
    by = {}
    for f in sorted(set(d["fac"][held.numpy()].tolist())):
        rows = held[torch.from_numpy(d["fac"][held.numpy()] == f)]
        if len(rows) > 200:
            r = evaluate(net, d, rows, tl_true)
            errs = [abs(p - e) for j, n, p, e in r["calibration"] if 2 <= j <= 10]
            by[int(f)] = {"records": r["records"], "nll": r["nll"], "pred_mean_remaining": r["pred_mean_remaining"], "true_mean_remaining": r["true_mean_remaining"], "mae": r["mae_remaining"], "calib_err_slots_2_10": sum(errs) / max(1, len(errs))}
    rep["by_faction"] = by
    print("by faction", json.dumps(by))
    if args.two:
        rep["first_win"] = {"train": evaluate(net, d, train, first_win_labels(tl_true), "time2"), "held": evaluate(net, d, held, first_win_labels(tl_true), "time2")}
        print("first-win head held", json.dumps({k: v for k, v in rep["first_win"]["held"].items() if k != "calibration"}))
    (out / "report.json").write_text(json.dumps(rep, indent=1))
    print(json.dumps({k: v for k, v in rep["held"].items() if k != "calibration"}))
    if args.naive == "aware" and args.cut is None:
        write_weights(net, out / "weights.t4w")
        torch.save(net.state_dict(), out / "model.pt")
        if args.fixtures:
            write_fixtures(net, shards[0], out / "fixtures", n=100)


if __name__ == "__main__":
    main()
