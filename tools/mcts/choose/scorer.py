"""Arm B: a dedicated option scorer on the frozen scratch-v3 trunk (docs/MCTS_BUDGET_BUILD.md).
Per option the input is [h_pre, h_after - h_pre, option columns] (h = the net's pooled state representation: readout + seat token, 96 numbers),
a small MLP gives one score; listwise loss against softmax(centered mean VP / T) of the window plus an auxiliary regression of the centered VP;
weight decay, per-game weights, early stopping on inner validation games. Windows from `finetune.collect`-style dumps (needs the 'pre' records)."""
import glob
import json
import sys
from pathlib import Path

import numpy as np
import torch

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
sys.path.insert(0, str(Path(__file__).resolve().parent))
from ti4mcts.data import Shard, make_batch  # noqa: E402
from ti4mcts.export import load_net  # noqa: E402
import gate  # noqa: E402


def hs_of(net, shard, rows):
    cap = {}
    hook = net.v1.register_forward_hook(lambda m, i, o: cap.__setitem__("h", i[0].detach()))
    out = []
    with torch.no_grad():
        for lo in range(0, len(rows), 256):
            b = make_batch(shard, np.array(rows[lo:lo + 256]))
            net(b)
            out.append(cap["h"])
    hook.remove()
    return torch.cat(out).numpy()


def val_of(net, shard, rows, ks):
    """(p, vp) of the seat (relative index ks[i]) for the records `rows`."""
    ps, vps = [], []
    with torch.no_grad():
        for lo in range(0, len(rows), 256):
            r = rows[lo:lo + 256]
            b = make_batch(shard, np.array(r))
            out = net(b)
            k = torch.tensor(ks[lo:lo + 256])
            ar = torch.arange(len(r))
            ps.append(torch.softmax(out["win"], -1)[ar, k])
            vps.append(out["vp"][ar, k] * 10)
    return torch.cat(ps).numpy(), torch.cat(vps).numpy()


def load_windows(dump, split, kind, lab, net, value_nets=None):
    """[{wid, game, key list, h_pre, H, F, vp, z, rule_idx}] for the windows of `lab` found in dump (files {split}-*.jsonl with 'pre' lines)."""
    wins = []
    for f in sorted(glob.glob(f"{dump}/{split}-*.jsonl")):
        lines = [json.loads(l) for l in open(f)]
        by = {}
        for l in lines:
            by.setdefault(l["at"], []).append(l)
        ats = list(dict.fromkeys(l["at"] for l in lines))
        if not lines:
            continue
        sd = Path(dump) / "shards" / split / (f"c{lines[0]['seed']}-" + "_".join(map(str, ats)))
        if not sd.exists():
            continue
        sh = Shard(sd)
        meta = sh.a["meta"]
        ix = [sh.schema.meta_index(f"rel{k}") for k in range(4)]
        for at, ls in by.items():
            pre = [l for l in ls if l["kind"] == "pre"]
            opts = [l for l in ls if l["kind"] == kind]
            w = lab.get((kind, ls[0]["seed"], at))
            if not pre or not opts or w is None:
                continue
            keep, keys = [], []
            for l in opts:
                key = tuple(sorted(l["seq"])) if kind == "prod" else int(l["bought"])
                if key in w["options"] and key not in keys:
                    keep.append(l)
                    keys.append(key)
            if len(keep) < 2 or w["rule_key"] not in keys:
                continue
            rows = [pre[0]["idx"]] + [l["idx"] for l in keep]
            H = hs_of(net, sh, rows)
            ks = [[int(meta[r, i]) for i in ix].index(0) for r in rows]
            vals = {}
            for name, vn in (value_nets or {}).items():
                p, vp = val_of(vn, sh, rows[1:], ks[1:])
                vals[name] = (p, vp)
            # the seat's relative index matters for the value heads only; the scorer sees the representation
            wins.append({"wid": (kind, ls[0]["seed"], at), "game": ls[0]["seed"], "keys": keys, "rule_idx": keys.index(w["rule_key"]), "h_pre": H[0], "H": H[1:],
                         "F": np.array([l["f"] for l in keep], dtype=np.float32), "vp": np.array([w["options"][k]["vp"] for k in keys], dtype=np.float32),
                         "z": np.array([w["options"][k]["z"] for k in keys], dtype=np.float32), "label_win": w, "values": [l["values"] for l in keep], "vals": vals, "po": [l.get("po") for l in keep]})
    return wins


def design(w):
    n = len(w["keys"])
    d = w["H"] - w["h_pre"][None]
    return np.concatenate([np.repeat(w["h_pre"][None], n, 0), d, w["F"]], axis=1).astype(np.float32)


class Scorer(torch.nn.Module):
    def __init__(self, dim, hidden=48, drop=0.2):
        super().__init__()
        self.net = torch.nn.Sequential(torch.nn.Linear(dim, hidden), torch.nn.ReLU(), torch.nn.Dropout(drop), torch.nn.Linear(hidden, hidden), torch.nn.ReLU(), torch.nn.Linear(hidden, 2))

    def forward(self, x):
        o = self.net(x)
        return o[..., 0], o[..., 1]


def fit(train, T=0.5, wd=1e-2, epochs=60, lr=3e-3, seed=0, aux=0.3, hidden=48, val_share=0.15):
    rng = np.random.default_rng(seed)
    torch.manual_seed(seed)
    if not train:
        return None
    X = [torch.from_numpy(design(w)) for w in train]
    mu = torch.cat(X).mean(0)
    sd = torch.cat(X).std(0).clamp(min=1e-3)
    cnt = {}
    for w in train:
        cnt[w["game"]] = cnt.get(w["game"], 0) + len(w["keys"])
    games = sorted(cnt)
    val_games = set(rng.choice(games, size=max(1, int(len(games) * val_share)), replace=False).tolist()) if len(games) > 6 else set()
    tr = [i for i, w in enumerate(train) if w["game"] not in val_games]
    va = [i for i, w in enumerate(train) if w["game"] in val_games]
    m = Scorer(X[0].shape[1], hidden)
    opt = torch.optim.AdamW(m.parameters(), lr=lr, weight_decay=wd)

    def loss_of(i):
        w = train[i]
        x = (X[i] - mu) / sd
        s, a = m(x)
        v = torch.from_numpy(w["vp"])
        c = v - v.mean()
        q = torch.softmax(c / T, 0)
        lw = min(1.0, 10.0 / cnt[w["game"]])
        return lw * (-(q * torch.log_softmax(s, 0)).sum() + aux * ((a - c) ** 2).mean())

    best, best_state, bad = 1e9, None, 0
    for ep in range(epochs):
        m.train()
        for i in rng.permutation(tr):
            opt.zero_grad()
            loss_of(i).backward()
            opt.step()
        if va:
            m.eval()
            with torch.no_grad():
                vl = float(np.mean([float(loss_of(i)) for i in va]))
            if vl < best - 1e-4:
                best, best_state, bad = vl, {k: v.clone() for k, v in m.state_dict().items()}, 0
            else:
                bad += 1
                if bad >= 8:
                    break
    if best_state:
        m.load_state_dict(best_state)
    m.eval()
    m.mu, m.sd = mu, sd
    return m


def predict(m, w):
    with torch.no_grad():
        s, _ = m((torch.from_numpy(design(w)) - m.mu) / m.sd)
    return s.numpy()


def to_scores(wins, fn):
    """{(kind, seed, at): {key: {"p": score}}} for gate.evaluate."""
    out = {}
    for w in wins:
        sc = fn(w)
        out[w["wid"]] = {k: {"p": float(sc[i]), "vp": float(sc[i]), "f": None} for i, k in enumerate(w["keys"])}
    return out


def gate_rows(wins, scores, margin=0.0):
    labw = [w["label_win"] for w in wins]
    return gate.evaluate(labw, scores, lambda s, r: s["p"], margin=margin)


def zs(x):
    x = np.asarray(x, float)
    return (x - x.mean()) / (x.std() + 1e-9)
