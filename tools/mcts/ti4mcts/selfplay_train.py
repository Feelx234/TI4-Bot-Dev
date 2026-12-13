"""One generation of self-play training (lane L8, docs/L8_RESUME.md; plan docs/MCTS_BOT_PLAN.md 4.2), CPU only.

```text
python -m ti4mcts.selfplay_train --init NET_K.t4w --selfplay GEN_DIR [GEN_DIR...] --imitation /root/deploytmp/mcts-data/v1 \
    --out NET_K1_DIR [--samples 200000] [--ratio 2] [--imit-frac 0.25] [--lr 3e-4] [--threads 4]
```

* Starts from net_k (`.t4w`), trains on the **replay buffer** (the shards of the generation directories given: the loop passes the last
  N generations) mixed with the rule-bot **imitation** data (`--imit-frac` of every pool's records, the regulariser that keeps the net
  near sensible play; the imitation records keep their one-hot rule-bot targets and their game outcomes).
* Self-play records carry the Gumbel search's improved policy (`pi`, soft) and the TD(lambda) value target (`z`, 4-seat, actor-relative);
  the outcome itself is `zo` (diagnostics). The losses are `model.losses` (policy CE against the target with smoothing 0.05, value CE on
  the 4-seat vector, 0.1 x VP MSE); the value loss is subsampled per game (`--value-per-game`).
* Imitation share by kind (lane selfplay-3, user 2026-11-08): `--imit-search-frac` of the samples are imitation records of the kinds the
  search decides (draft, menu, activate, score, imperial and the Xxcha kinds; the loop anneals it from 0.05 towards 0 over the
  generations), `--imit-keep-frac` imitation records of the `--keep-kinds` (default move, closing: the loop keeps a small share so they do
  not drift). `--imit-frac` (the old single share over all kinds) is used when both are left unset.
* Per-kind agreement: top-1 against the rule bot on the imitation held-out shards per tree kind, before and after
  (`imitation_top1_by_kind`); a drop on the search-decided kinds is intended, on the keep kinds a warning.
* Samples: `min(--samples, --ratio x new records)` (new = the newest generation's records), at least one pass over the newest generation.
* Held out: the newest generation's last shard (policy CE / top-1 against the search target, value CE against the TD target and the
  outcome) and 3,000 records of the imitation held-out shards (top-1 against the rule bot: the drift away from imitation); both for the
  initial and the trained net. Writes `OUT/weights.t4w`, `OUT/model.pt`, `OUT/train.json`.
"""

from __future__ import annotations

import argparse
import json
import math
import os
import time
from pathlib import Path

import numpy as np
import torch

from . import shardpack
from .data import Shard, make_batch, read_array, target_schema
from .export import load_net, write_weights
from .model import losses, masked_logits
from .stream import TREE_KINDS, find_shards, split_shards, value_weights

#: The tree kinds the search decides at full strength; the rest of the imitation records (`KEEP_KINDS`) keep a fixed share.
KEEP_KINDS = ("move", "closing")


def selfplay_shards(gen_dirs: list[str | Path]) -> list[list[Path]]:
    out = []
    for g in gen_dirs:
        try:
            out.append(find_shards([g]))
        except FileNotFoundError:
            out.append([])
    return out


def load_sp(path: Path, per_game: float) -> Shard:
    s = Shard(path)
    s.w_value = value_weights(s, per_game)
    if "zo" in s.a:   # selected / grouped shard (docs/MCTS_STRONGDATA.md): the outcome rows travel with the selection
        s.zo = s.a["zo"]
        return s
    s.zo = read_array(path / "zo") if shardpack.has_array(path / "zo") else None
    return s


_ADAPT = None


def adapt_mask(s: Shard, rows: np.ndarray):
    """Rows whose policy target came from the adaptive search schedule's cheap budget: records of games of tables tagged `sched=adaptive` (seeds listed in the file
    `TI4_ADAPT_SEEDS`) for the minor kinds searched at 16/4 (secondary, score, imperial, peace, agent_planet, agent_infantry, research, construct). Their policy loss is
    masked (weight 0); the value targets stay. `None` when the variable is unset (default: nothing masked)."""
    global _ADAPT
    path = os.environ.get("TI4_ADAPT_SEEDS")
    if not path:
        return None
    if _ADAPT is None or _ADAPT[0] != path:
        _ADAPT = (path, np.array(sorted({int(x) for x in open(path).read().split()}), dtype=np.int64))
    minor = [TREE_KINDS.index(k) for k in ("secondary", "score", "imperial", "peace", "agent_planet", "agent_infantry", "research", "construct", "target", "window", "legendary_use") if k in TREE_KINDS]  # the cheap 16/4 kinds of the adaptive schedule (21-kind layout adds target, window, legendary_use; token_split is NOT minor: plain budget, docs/MCTS_TOKENSPLIT.md)
    seeds = s.meta("seed").astype(np.int64)[rows]
    kinds = s.meta("tree_kind").astype(np.int64)[rows]
    return np.isin(seeds, _ADAPT[1]) & np.isin(kinds, minor)


_KEEP = None


def keep_rows(s: Shard) -> np.ndarray:
    """docs/MCTS_SHORTGAMES.md: the training rows of a self-play shard whose game seed is listed in the file `TI4_KEEP_SEEDS` (whole games kept or
    dropped; held-out shards are not filtered). All rows when the variable is unset (default)."""
    global _KEEP
    path = os.environ.get("TI4_KEEP_SEEDS")
    if not path:
        return np.arange(len(s))
    if _KEEP is None or _KEEP[0] != path:
        _KEEP = (path, np.array(sorted({int(x) for x in open(path).read().split()}), dtype=np.int64))
    return np.flatnonzero(np.isin(s.meta("seed").astype(np.int64), _KEEP[1]))


def batch_of(s: Shard, rows: np.ndarray, w_policy: float) -> dict:
    rows = np.sort(rows)
    b = make_batch(s, rows)
    b["w_value"] = torch.from_numpy(s.w_value[rows])
    b["w_policy"] = torch.full((len(rows),), float(w_policy))
    m = adapt_mask(s, rows)
    if m is not None and m.any():
        b["w_policy"][torch.from_numpy(m)] = 0.0
    if getattr(s, "zo", None) is not None:
        b["zo"] = torch.from_numpy(np.asarray(s.zo[rows], dtype=np.float32))
    return b


@torch.no_grad()
def held_report(net, sp: list[Shard], im: list[tuple[Shard, np.ndarray]], batch: int = 512, keep_kinds: tuple[str, ...] = KEEP_KINDS) -> dict:
    net.eval()
    r = {"sp_records": 0, "sp_policy_ce": 0.0, "sp_top1": 0.0, "sp_value_ce_td": 0.0, "sp_value_ce_outcome": 0.0, "im_records": 0, "im_top1": 0.0, "im_value_ce": 0.0}
    im_kind = {k: [0, 0] for k in TREE_KINDS}
    sp_kind = {k: [0, 0] for k in TREE_KINDS}
    for s in sp:
        for lo in range(0, len(s), batch):
            rows = np.arange(lo, min(len(s), lo + batch))
            b = batch_of(s, rows, 1.0)
            out = net(b)
            logp = torch.log_softmax(masked_logits(out, b), -1)
            has = b["has_pi"]
            ce = -(b["pi"] * logp.masked_fill(~(b["opt_valid"] & b["opt_mask"]), 0.0)).sum(-1)
            r["sp_policy_ce"] += float(ce[has].sum())
            hit = logp.argmax(-1) == b["pi"].argmax(-1)
            r["sp_top1"] += float(hit[has].float().sum())
            for ki, h, ok in zip(b["tree_kind"].tolist(), hit.tolist(), has.tolist()):
                if ok and 0 <= ki < len(TREE_KINDS):
                    sp_kind[TREE_KINDS[ki]][0] += int(h)
                    sp_kind[TREE_KINDS[ki]][1] += 1
            lw = torch.log_softmax(out["win"], -1)
            r["sp_value_ce_td"] += float(-(b["z"] * lw).sum(-1).sum())
            zo = b.get("zo", b["z"])
            r["sp_value_ce_outcome"] += float(-(zo * lw).sum(-1).sum())
            r["sp_records"] += len(rows)
    for s, rows_all in im:
        for lo in range(0, len(rows_all), batch):
            rows = rows_all[lo:lo + batch]
            b = make_batch(s, rows)
            out = net(b)
            logits = masked_logits(out, b)
            has = b["has_pi"]
            hit = logits.argmax(-1) == b["pi"].argmax(-1)
            r["im_top1"] += float(hit[has].float().sum())
            for ki, h, ok in zip(b["tree_kind"].tolist(), hit.tolist(), has.tolist()):
                if ok and 0 <= ki < len(TREE_KINDS):
                    im_kind[TREE_KINDS[ki]][0] += int(h)
                    im_kind[TREE_KINDS[ki]][1] += 1
            r["im_value_ce"] += float(-(b["z"] * torch.log_softmax(out["win"], -1)).sum(-1).sum())
            r["im_records"] += int(has.sum())
    n, m = max(1, r["sp_records"]), max(1, r["im_records"])
    return {"selfplay_records": r["sp_records"], "policy_ce_vs_search": r["sp_policy_ce"] / n, "top1_vs_search": r["sp_top1"] / n,
            "value_ce_vs_td": r["sp_value_ce_td"] / n, "value_ce_vs_outcome": r["sp_value_ce_outcome"] / n,
            "imitation_records": r["im_records"], "imitation_top1": r["im_top1"] / m, "imitation_value_ce": r["im_value_ce"] / m,
            "imitation_top1_by_kind": {k: {"top1": v[0] / v[1], "n": v[1]} for k, v in im_kind.items() if v[1]},
            "imitation_top1_search_kinds": share_of(im_kind, [k for k in TREE_KINDS if k not in keep_kinds]),
            "imitation_top1_keep_kinds": share_of(im_kind, list(keep_kinds)),
            "top1_vs_search_by_kind": {k: {"top1": v[0] / v[1], "n": v[1]} for k, v in sp_kind.items() if v[1]}}


def share_of(by_kind: dict, kinds: list[str]) -> float | None:
    hit = sum(by_kind[k][0] for k in kinds if k in by_kind)
    n = sum(by_kind[k][1] for k in kinds if k in by_kind)
    return hit / n if n else None


def latest_ckpt(out: Path) -> Path | None:
    cks = sorted(out.glob("ckpt-*.pt"), key=lambda p: int(p.stem.split("-")[1]))
    return cks[-1] if cks else None


def save_ckpt(out: Path, state: dict) -> None:
    """Atomic training checkpoint (temp file, then rename); only the last two are kept."""
    path = out / f"ckpt-{state['step']}.pt"
    tmp = out / f"ckpt-{state['step']}.pt.tmp"
    with open(tmp, "wb") as f:
        torch.save(state, f)
        f.flush()
        os.fsync(f.fileno())     # a power cut must not leave a renamed but empty checkpoint
    os.replace(tmp, path)
    fd = os.open(out, os.O_RDONLY)
    try:
        os.fsync(fd)
    finally:
        os.close(fd)
    cks = sorted(out.glob("ckpt-*.pt"), key=lambda p: int(p.stem.split("-")[1]))
    for old in cks[:-2]:
        old.unlink()


def load_ckpt(out: Path, log=print) -> tuple[Path | None, dict | None]:
    """The newest checkpoint of `out` that loads (the one before it if the newest is damaged)."""
    for tmp in out.glob("ckpt-*.pt.tmp"):
        tmp.unlink()
    for path in sorted(out.glob("ckpt-*.pt"), key=lambda p: int(p.stem.split("-")[1]), reverse=True):
        try:
            return path, torch.load(path, map_location="cpu", weights_only=False)
        except Exception as e:     # noqa: BLE001
            log(f"checkpoint {path.name} unreadable ({type(e).__name__}): trying the one before")
    return None, None


def train_generation(init: str | Path, gen_dirs: list[str | Path], imitation: list[str | Path], out: Path, samples: int = 200_000, ratio: float = 2.0,
                     imit_frac: float = 0.25, lr: float = 3e-4, batch: int = 256, pool: int = 8, value_per_game: float = 40.0,
                     imit_value_per_game: float = 10.0, weight_decay: float = 1e-4, seed: int = 0, max_minutes: float | None = None,
                     im_held_records: int = 3000, log=print, imit_search_frac: float | None = None, imit_keep_frac: float | None = None,
                     keep_kinds: tuple[str, ...] = KEEP_KINDS, im_held_shards: int = 1, new_repeat: int = 1, held_selfplay: list[str] | None = None,
                     held_imitation: list[str] | None = None, ckpt_minutes: float = 12.0, resume: bool = False) -> dict:
    """`imit_search_frac` / `imit_keep_frac` (both `None`: the single `imit_frac` over all kinds): the imitation shares of the samples by kind,
    see the module doc. `im_held_shards` imitation held-out shards are scored whole when `im_held_records` is 0 (else that many records of
    the first)."""
    by_kind = imit_search_frac is not None or imit_keep_frac is not None
    fs = float(imit_search_frac or 0.0) if by_kind else 0.0
    fk = float(imit_keep_frac or 0.0) if by_kind else 0.0
    keep_ids = np.array([TREE_KINDS.index(k) for k in keep_kinds if k in TREE_KINDS], dtype=np.int64)
    any_imit = (fs + fk > 0) if by_kind else imit_frac > 0
    torch.manual_seed(seed)
    rng = np.random.default_rng(seed)
    out.mkdir(parents=True, exist_ok=True)
    gens = selfplay_shards(gen_dirs)
    newest = gens[-1] if gens else []
    if not newest:
        raise FileNotFoundError(f"no self-play shard in the newest generation {gen_dirs[-1] if gen_dirs else None}")
    held_sp_paths = [newest[-1]] if len(newest) > 1 else []
    if held_selfplay:
        # Explicit held-out self-play shards (not among the training shards): the games the distilled net was scored on.
        held_sp_paths = find_shards(held_selfplay)
    train_sp = [p for g in gens for p in g if p not in held_sp_paths]
    im_train, im_held = ([], [])
    if imitation:
        im_train, im_held = split_shards(find_shards(imitation))
        if held_imitation:
            im_train, im_held = find_shards(imitation), find_shards(held_imitation)
        if not any_imit:
            im_train = []
    # The newest generation is visited `new_repeat` times per pass (the records that carry the reach columns count more).
    train_sp = train_sp + [p for p in newest if p not in held_sp_paths] * (max(1, new_repeat) - 1)
    held_sp = [load_sp(p, value_per_game) for p in held_sp_paths]
    schema = target_schema(held_sp[0].schema if held_sp else Shard(train_sp[0]).schema)
    held_im = []
    if im_held and im_held_records > 0:
        s = Shard(im_held[0])
        held_im.append((s, np.sort(rng.choice(len(s), size=min(im_held_records, len(s)), replace=False))))
    elif im_held:
        for p in im_held[:im_held_shards]:
            s = Shard(p)
            held_im.append((s, np.arange(len(s))))
    if str(init).startswith("scratch-cfg:"):
        # docs/MCTS_GENERATION_STUDENT_SCALING.md: random init in an explicit architecture (JSON file with model.Config fields), e.g. a wider net.
        from .model import Config, Net

        net = Net(schema, Config.from_dict(json.load(open(str(init)[len("scratch-cfg:"):]))))
    elif str(init).startswith("scratch:"):
        # Random init in the architecture of the net `scratch:WEIGHTS.t4w` (its header config), on the target feature version.
        from .export import read_weights
        from .model import Config, Net

        header, _ = read_weights(str(init)[len("scratch:"):])
        net = Net(schema, Config.from_dict(header["config"]))
    else:
        net = load_net(init, schema)
    out.mkdir(parents=True, exist_ok=True)
    ck, saved = load_ckpt(out, log) if resume else (None, None)
    if saved:
        net.load_state_dict(saved["net"])
        before = saved["before"]
        log(f"resumed from {ck.name}: step {saved['step']}, next chunk {saved['next_lo']}")
    else:
        before = held_report(net, held_sp, held_im, keep_kinds=keep_kinds)
        log(json.dumps({"before": before}))
    if os.environ.get("TI4_SKIP_NEW_COUNT"):
        # docs/MCTS_GENERATION_STUDENT_SCALING.md: the newest dir is a large group dir; counting it (loading it whole) is skipped, the budget is --samples.
        new_records, total = -1, int(samples)
    else:
        new_records = sum(len(Shard(p)) for p in newest if p not in held_sp_paths)
        total = int(min(samples, max(ratio * new_records, new_records)))
    curve_every = int(os.environ.get("TI4_CURVE_EVERY", "0") or 0)   # samples between learning-curve snapshots (out/curve/s<samples>.pt, model.pt format); 0: off
    next_curve = curve_every
    steps = max(1, total // batch)
    opt = torch.optim.AdamW(net.parameters(), lr=lr, weight_decay=weight_decay)
    warm = min(100, steps // 10 + 1)
    sched = torch.optim.lr_scheduler.LambdaLR(opt, lambda k: min(1.0, (k + 1) / warm) * (0.1 + 0.9 * 0.5 * (1 + math.cos(math.pi * min(1.0, k / steps)))))
    started = time.time()
    step, seen_sp, seen_im = 0, 0, 0
    run = {"loss": 0.0, "policy": 0.0, "value": 0.0, "n": 0}
    stop = False
    resume_order, resume_lo, last_ckpt = None, 0, time.time()
    if saved:
        opt.load_state_dict(saved["opt"])
        sched.load_state_dict(saved["sched"])
        step, seen_sp, seen_im, run = saved["step"], saved["seen_sp"], saved["seen_im"], saved["run"]
        started = time.time() - saved["elapsed"]
        rng.bit_generator.state = saved["rng"]
        torch.set_rng_state(saved["torch_rng"])
        resume_order, resume_lo = saved["order"], saved["next_lo"]
        if saved.get("train_shards", len(train_sp)) != len(train_sp):
            log(f"the training shard list changed ({saved['train_shards']} -> {len(train_sp)}): a new pass order")
            resume_order, resume_lo = None, 0
        saved = None
    while not stop:
        if resume_order is not None:
            order_idx, first = resume_order, resume_lo  # the interrupted pass: the same order, from the next chunk
            resume_order, resume_lo = None, 0
        else:
            order_idx, first = [int(i) for i in rng.permutation(len(train_sp))], 0
        order = [train_sp[i] for i in order_idx]
        for lo in range(first, len(order), pool):
            net.train()
            sps = [load_sp(p, value_per_game) for p in order[lo:lo + pool]]
            plan = []
            n_sp = 0
            for s in sps:
                rows = rng.permutation(keep_rows(s))
                n_sp += len(rows)
                plan += [(s, rows[i:i + batch], 1.0) for i in range(0, len(rows), batch)]
            if im_train and not by_kind:
                im = load_sp(im_train[int(rng.integers(len(im_train)))], imit_value_per_game)
                k = min(len(im), int(n_sp * imit_frac / max(1e-9, 1 - imit_frac)))
                rows = rng.choice(len(im), size=k, replace=False)
                plan += [(im, rows[i:i + batch], 1.0) for i in range(0, len(rows), batch)]
            elif im_train:
                im = load_sp(im_train[int(rng.integers(len(im_train)))], imit_value_per_game)
                keep = np.isin(im.meta("tree_kind").astype(np.int64), keep_ids)
                rows = np.zeros(0, dtype=np.int64)
                for frac, pool_rows in ((fs, np.flatnonzero(~keep)), (fk, np.flatnonzero(keep))):
                    k = min(len(pool_rows), int(n_sp * frac / max(1e-9, 1 - fs - fk)))
                    if k > 0:
                        rows = np.concatenate([rows, rng.choice(pool_rows, size=k, replace=False)])
                rows = rng.permutation(rows)
                plan += [(im, rows[i:i + batch], 1.0) for i in range(0, len(rows), batch)]
            for i in rng.permutation(len(plan)):
                s, rows, wp = plan[i]
                if len(rows) == 0:
                    continue
                b = batch_of(s, rows, wp)
                l = losses(net(b), b, w_value=float(os.environ.get("TI4_W_VALUE", "1.0")), w_vp=float(os.environ.get("TI4_W_VP", "0.1")))
                opt.zero_grad()
                l.total.backward()
                torch.nn.utils.clip_grad_norm_(net.parameters(), 1.0)
                opt.step()
                sched.step()
                step += 1
                if s in sps:
                    seen_sp += len(rows)
                else:
                    seen_im += len(rows)
                run["loss"] += float(l.total.detach())
                run["policy"] += float(l.policy.detach())
                run["value"] += float(l.value.detach())
                run["n"] += 1
                if curve_every and step * batch >= next_curve:
                    (out / "curve").mkdir(exist_ok=True)
                    torch.save({"state": net.state_dict(), "config": net.cfg.to_dict(), "dims": schema.dims(), "step": step, "samples": step * batch,
                                "train_loss_cum": run["loss"] / run["n"], "train_policy_cum": run["policy"] / run["n"], "train_value_cum": run["value"] / run["n"]},
                               out / "curve" / f"s{next_curve:09d}.pt")
                    next_curve += curve_every
                    net.train()
                if step >= steps or (max_minutes is not None and time.time() - started > max_minutes * 60):
                    stop = True
                    break
            el = time.time() - started
            log(f"step {step}/{steps}: self-play {seen_sp}, imitation {seen_im} records, loss {run['loss'] / max(1, run['n']):.4f}, {(seen_sp + seen_im) / max(1e-9, el):.0f} records/s, {el:.0f} s")
            del sps
            if stop:
                break
            if ckpt_minutes > 0 and time.time() - last_ckpt >= ckpt_minutes * 60:
                save_ckpt(out, {"net": net.state_dict(), "opt": opt.state_dict(), "sched": sched.state_dict(), "step": step, "seen_sp": seen_sp, "seen_im": seen_im,
                                "run": run, "elapsed": time.time() - started, "rng": rng.bit_generator.state, "torch_rng": torch.get_rng_state(), "order": order_idx,
                                "next_lo": lo + pool, "before": before, "train_shards": len(train_sp), "args": {"samples": total, "lr": lr, "seed": seed}})
                last_ckpt = time.time()
    after = held_report(net, held_sp, held_im, keep_kinds=keep_kinds)
    n = max(1, run["n"])
    result = {"init": str(init), "generations": [str(g) for g in gen_dirs], "train_shards": len(train_sp), "held_selfplay": [str(p) for p in held_sp_paths],
              "new_records": new_records, "samples": total, "steps": step, "selfplay_samples": seen_sp, "imitation_samples": seen_im, "lr": lr, "imit_frac": imit_frac,
              "imit_by_kind": {"search_frac": fs, "keep_frac": fk, "keep_kinds": list(keep_kinds)} if by_kind else None,
              "train_loss": run["loss"] / n, "train_policy": run["policy"] / n, "train_value": run["value"] / n, "before": before, "after": after,
              "seconds": round(time.time() - started, 1)}
    log(json.dumps(result))
    torch.save({"state": net.state_dict(), "config": net.cfg.to_dict(), "dims": schema.dims()}, out / "model.pt")
    write_weights(net, out / "weights.t4w")
    (out / "train.json").write_text(json.dumps(result, indent=1))
    for f in out.glob("ckpt-*.pt"):
        f.unlink()
    return result


def main(argv: list[str] | None = None) -> None:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--init", required=True)
    ap.add_argument("--selfplay", nargs="+", required=True, help="generation directories, oldest first (the newest is the last)")
    ap.add_argument("--imitation", nargs="*", default=[])
    ap.add_argument("--out", required=True)
    ap.add_argument("--samples", type=int, default=200_000)
    ap.add_argument("--ratio", type=float, default=2.0)
    ap.add_argument("--imit-frac", type=float, default=0.25)
    ap.add_argument("--imit-search-frac", type=float, default=None, help="imitation share of the search-decided kinds (with --imit-keep-frac: replaces --imit-frac)")
    ap.add_argument("--imit-keep-frac", type=float, default=None, help="imitation share of the --keep-kinds")
    ap.add_argument("--keep-kinds", default=",".join(KEEP_KINDS))
    ap.add_argument("--held-selfplay", nargs="*", default=None, help="explicit held-out self-play shards (directories of shards)")
    ap.add_argument("--held-imitation", nargs="*", default=None, help="explicit held-out imitation shards; --imitation is then all training")
    ap.add_argument("--im-held-records", type=int, default=3000, help="0: score the first --im-held-shards imitation held-out shards whole")
    ap.add_argument("--im-held-shards", type=int, default=1)
    ap.add_argument("--new-repeat", type=int, default=1, help="visit the newest generation's training shards this many times per pass")
    ap.add_argument("--lr", type=float, default=3e-4)
    ap.add_argument("--batch", type=int, default=256)
    ap.add_argument("--pool", type=int, default=8)
    ap.add_argument("--value-per-game", type=float, default=40.0)
    ap.add_argument("--threads", type=int, default=4)
    ap.add_argument("--seed", type=int, default=0)
    ap.add_argument("--max-minutes", type=float, default=None)
    ap.add_argument("--ckpt-minutes", type=float, default=12.0, help="resumable checkpoint every N minutes (0: off); atomic, the last two kept")
    ap.add_argument("--resume", action="store_true", help="continue from the latest checkpoint in --out (no checkpoint: start)")
    args = ap.parse_args(argv)
    torch.set_num_threads(args.threads)
    train_generation(args.init, args.selfplay, args.imitation, Path(args.out), samples=args.samples, ratio=args.ratio, imit_frac=args.imit_frac, lr=args.lr,
                     batch=args.batch, pool=args.pool, value_per_game=args.value_per_game, seed=args.seed, max_minutes=args.max_minutes,
                     imit_search_frac=args.imit_search_frac, imit_keep_frac=args.imit_keep_frac, keep_kinds=tuple(k for k in args.keep_kinds.split(",") if k),
                     im_held_records=args.im_held_records, im_held_shards=args.im_held_shards, held_selfplay=args.held_selfplay, held_imitation=args.held_imitation, ckpt_minutes=args.ckpt_minutes, resume=args.resume, new_repeat=args.new_repeat)


if __name__ == "__main__":
    main()
