"""The policy + value network (docs/MCTS_BOT_PLAN.md 3.2), CPU sized.

```text
system tokens  [S, FS] --Linear--> [S, d] --2 x block (attention over S + adjacency bias)--> S
seat tokens    [4, FP] ++ faction emb (8) --Linear--> [4, d] (+ seat position)
objective tok. [O, FO] ++ objective emb (16) --Linear--> [O, d]
global token   [FG] ++ ask-kind emb (16) --Linear--> [1, d]
all tokens (+ type emb) --1 block--> pooled h [2d] = (readout of the valid tokens, the actor's seat token)
readout (`Config.pool`): "mean"  the masked mean of the valid tokens (format 1 nets)
                         "attn"  learned attention pooling: `pool_queries` learned queries + 1 query from [actor seat, global]
                                 attend (heads = `heads`) over the valid tokens (keys/values `pool_kv`), the query outputs
                                 concatenated -> `pool_out` -> [d]
value:  MLP(h) -> 4 win logits (actor-relative), 4 final VP / 10
policy: per option [h, sys token of ptr0 or 0, obj token of ptr1 or 0, option-kind emb (16), option features] -> MLP -> logit
```

Only these operations are used, so the Rust forward pass (lane L4) is small: Linear, LayerNorm, ReLU, softmax attention with an
additive bias and a key mask, embedding lookup, masked mean, gather (and, for `pool = "attn"`, the same masked softmax attention with fixed queries). `reference.py` is the same forward pass in NumPy over the
exported weights: the specification of the Rust port, and its parity oracle.
"""

from __future__ import annotations

import math
from dataclasses import asdict, dataclass

import torch
import torch.nn as nn
import torch.nn.functional as F

from .schema import Schema

NEG = -1e9
#: Outputs of the time head: 17 hazard logits, 17 slot offsets, 10 milestone remainders.
TIME_SLOTS = 17
TIME_OUT = 2 * TIME_SLOTS + 10
MILE_LEVELS = 9
MILE_OUT = MILE_LEVELS * TIME_SLOTS

#: Classes of the greedy head: the gain 0, 1, 2, 3, 4 and 5 or more.
GAIN_CLASSES = 6
#: Faction embedding rows: the core's `Faction` index + 1 (row 0 = no seat).
FACTION_ROWS = 35
#: Objective id rows: public index (0..40), secret index + 64 (64..104), + 1 (row 0 = empty).
OBJECTIVE_ROWS = 106


@dataclass
class Config:
    d: int = 64
    heads: int = 4
    ff: int = 128
    sys_blocks: int = 2
    joint_blocks: int = 1
    fac_dim: int = 8
    obj_dim: int = 16
    kind_dim: int = 16
    head_hidden: int = 64
    #: The readout of the joint tokens: "mean" (masked mean, format 1; the default since 2026-11-17, every shipped net is mean) or "attn"
    #: (learned attention pooling, weights format 2: pass pool="attn" / `--pool-mode attn` explicitly).
    pool: str = "mean"
    #: Learned (fixed) pooling queries of `pool = "attn"`; one more query is computed from the actor's seat and the global token.
    pool_queries: int = 3
    #: The greedy head (docs/MCTS_GREEDY_VALUE.md): per seat, 6 class logits of the victory points gained until the end of the round
    #: (0, 1, 2, 3, 4, 5 or more) from `[readout h, seat token]`, the same weights for every seat. Extra tensors `g1`, `g2` (the weights format is unchanged).
    gain: bool = False
    #: The next-round head (triple head): 6 class logits per seat of the points gained over the round after the current one (tensors `n1`, `n2`).
    gain2: bool = False
    #: The solo line's time head (docs/MCTS_SOLO.md): from `[readout h, actor seat token]`, `TIME_OUT` numbers: 17 hazard logits over the phase-aligned
    #: slots, 17 expected clock offsets of a win in each slot, 10 VP-milestone remaining times (tensors `t1`, `t2`; the weights format is unchanged).
    time: bool = False
    #: The first-win head of the two-seat setup (tensors `u1`, `u2`): the same layout as `time`, labels = the first win of ANY seat.
    time2: bool = False
    #: The VP-milestone hazard head (tensors `m1`, `m2`): for levels 1..9, hazards over the same slot grid as `time` (MILE_OUT = 9 * TIME_SLOTS logits); level 10 is the main time hazard.
    mile: bool = False
    #: The seat-general time head: the same `t1`/`t2`/`m1`/`m2` applied to EVERY seat's token (relative seats 0..3), trained with labels for all four seats; the
    #: weights then carry the marker tensor `rivals_flag` and the Rust forward pass also returns the rivals' outputs.
    time_all: bool = False

    def to_dict(self) -> dict:
        return asdict(self)

    @classmethod
    def from_dict(cls, d: dict) -> "Config":
        """A saved config: one written before the `pool` field existed is a mean-readout net."""
        d = dict(d)
        d.setdefault("pool", "mean")
        d.setdefault("gain", False)
        d.setdefault("gain2", False)
        d.setdefault("time", False)
        d.setdefault("time2", False)
        d.setdefault("mile", False)
        d.setdefault("time_all", False)
        return cls(**d)

    def __post_init__(self):
        if self.pool not in POOLS:
            raise ValueError(f"pool {self.pool!r}: expected one of {POOLS}")


POOLS = ("mean", "attn")


class Block(nn.Module):
    """Pre-LayerNorm transformer block: x + Attn(LN(x)), then x + FF(LN(x)) with ReLU."""

    def __init__(self, d: int, heads: int, ff: int):
        super().__init__()
        self.heads = heads
        self.ln1 = nn.LayerNorm(d)
        self.qkv = nn.Linear(d, 3 * d)
        self.out = nn.Linear(d, d)
        self.ln2 = nn.LayerNorm(d)
        self.ff1 = nn.Linear(d, ff)
        self.ff2 = nn.Linear(ff, d)

    def forward(self, x: torch.Tensor, key_valid: torch.Tensor, bias: torch.Tensor | None = None) -> torch.Tensor:
        b, t, d = x.shape
        h = self.heads
        dh = d // h
        q, k, v = self.qkv(self.ln1(x)).split(d, dim=-1)
        q = q.view(b, t, h, dh).transpose(1, 2)
        k = k.view(b, t, h, dh).transpose(1, 2)
        v = v.view(b, t, h, dh).transpose(1, 2)
        att = (q @ k.transpose(-1, -2)) / math.sqrt(dh)
        if bias is not None:
            att = att + bias
        att = att.masked_fill(~key_valid[:, None, None, :], NEG)
        att = torch.softmax(att, dim=-1)
        y = (att @ v).transpose(1, 2).reshape(b, t, d)
        x = x + self.out(y)
        return x + self.ff2(F.relu(self.ff1(self.ln2(x))))


class Net(nn.Module):
    def __init__(self, schema: Schema, cfg: Config | None = None):
        super().__init__()
        self.schema = schema
        self.cfg = cfg = cfg or Config()
        d = cfg.d
        self.sys_in = nn.Linear(schema.fs, d)
        # Per head: the attention bias of an adjacent pair and of a system to itself.
        self.adj_bias = nn.Parameter(torch.zeros(cfg.heads))
        self.self_bias = nn.Parameter(torch.zeros(cfg.heads))
        self.sys_blocks = nn.ModuleList([Block(d, cfg.heads, cfg.ff) for _ in range(cfg.sys_blocks)])
        self.fac_emb = nn.Embedding(FACTION_ROWS, cfg.fac_dim)
        self.seat_in = nn.Linear(schema.fp + cfg.fac_dim, d)
        self.seat_pos = nn.Parameter(torch.zeros(schema.seats, d))
        self.obj_emb = nn.Embedding(OBJECTIVE_ROWS, cfg.obj_dim)
        self.obj_in = nn.Linear(schema.fo + cfg.obj_dim, d)
        self.ask_emb = nn.Embedding(schema.kind_buckets, cfg.kind_dim)
        self.glob_in = nn.Linear(schema.fg + cfg.kind_dim, d)
        # Token types: system, seat, objective, global.
        self.type_emb = nn.Parameter(torch.zeros(4, d))
        self.joint_blocks = nn.ModuleList([Block(d, cfg.heads, cfg.ff) for _ in range(cfg.joint_blocks)])
        self.ln_out = nn.LayerNorm(d)
        if cfg.pool == "attn":
            nq = cfg.pool_queries
            self.pool_q = nn.Parameter(torch.zeros(nq, d))
            self.pool_cond = nn.Linear(2 * d, d)
            self.pool_kv = nn.Linear(d, 2 * d)
            self.pool_out = nn.Linear((nq + 1) * d, d)
        self.v1 = nn.Linear(2 * d, cfg.head_hidden)
        self.v_win = nn.Linear(cfg.head_hidden, schema.seats)
        self.v_vp = nn.Linear(cfg.head_hidden, schema.seats)
        if cfg.gain:
            self.g1 = nn.Linear(3 * d, cfg.head_hidden)
            self.g2 = nn.Linear(cfg.head_hidden, GAIN_CLASSES)
        if cfg.gain2:
            self.n1 = nn.Linear(3 * d, cfg.head_hidden)
            self.n2 = nn.Linear(cfg.head_hidden, GAIN_CLASSES)
        if cfg.time:
            self.t1 = nn.Linear(3 * d, cfg.head_hidden)
            self.t2 = nn.Linear(cfg.head_hidden, TIME_OUT)
        if cfg.time2:
            self.u1 = nn.Linear(3 * d, cfg.head_hidden)
            self.u2 = nn.Linear(cfg.head_hidden, TIME_OUT)
        if cfg.time_all:
            self.rivals_flag = nn.Parameter(torch.zeros(1), requires_grad=False)
        if cfg.mile:
            self.m1 = nn.Linear(3 * d, cfg.head_hidden)
            self.m2 = nn.Linear(cfg.head_hidden, MILE_OUT)
        self.kind_emb = nn.Embedding(schema.kind_buckets, cfg.kind_dim)
        self.p1 = nn.Linear(2 * d + d + d + cfg.kind_dim + schema.fa, cfg.head_hidden)
        self.p2 = nn.Linear(cfg.head_hidden, 1)
        nn.init.normal_(self.seat_pos, std=0.02)
        nn.init.normal_(self.type_emb, std=0.02)
        if cfg.pool == "attn":
            nn.init.normal_(self.pool_q, std=0.02)

    def readout(self, tokens: torch.Tensor, valid: torch.Tensor) -> torch.Tensor:
        """The pooled [n, d] of the joint tokens (after `ln_out`)."""
        s, cfg = self.schema, self.cfg
        if cfg.pool == "mean":
            w = valid.to(tokens.dtype)[..., None]
            return (tokens * w).sum(dim=1) / w.sum(dim=1).clamp(min=1.0)
        n, t, d = tokens.shape
        h = cfg.heads
        dh = d // h
        me, glob = tokens[:, s.max_sys], tokens[:, -1]
        q = torch.cat([self.pool_q[None].expand(n, -1, -1), self.pool_cond(torch.cat([me, glob], dim=-1))[:, None]], dim=1)
        nq = q.shape[1]
        k, v = self.pool_kv(tokens).split(d, dim=-1)
        q = q.view(n, nq, h, dh).transpose(1, 2)
        k = k.view(n, t, h, dh).transpose(1, 2)
        v = v.view(n, t, h, dh).transpose(1, 2)
        att = (q @ k.transpose(-1, -2)) / math.sqrt(dh)
        att = att.masked_fill(~valid[:, None, None, :], NEG)
        y = (torch.softmax(att, dim=-1) @ v).transpose(1, 2).reshape(n, nq * d)
        return self.pool_out(y)

    def trunk(self, b: dict[str, torch.Tensor]) -> tuple[torch.Tensor, torch.Tensor, torch.Tensor]:
        """The joint tokens [n, T, d], their validity mask and the readout h [n, 2d] (`[pooled, actor seat token]`)."""
        s, cfg = self.schema, self.cfg
        n = b["sys"].shape[0]
        sys_valid = b["sys_mask"]
        x = self.sys_in(b["sys"])
        eye = torch.eye(s.max_sys, dtype=x.dtype)
        bias = self.adj_bias[None, :, None, None] * b["adj"].to(x.dtype)[:, None] + self.self_bias[None, :, None, None] * eye[None, None]
        for blk in self.sys_blocks:
            x = blk(x, sys_valid, bias)
        fac = self.fac_emb((b["seat_fac"] + 1).clamp(min=0))
        seat = self.seat_in(torch.cat([b["seat"], fac], dim=-1)) + self.seat_pos[None]
        seat_valid = b["seat_fac"] >= 0
        oid = self.obj_emb((b["obj_id"] + 1).clamp(min=0))
        obj = self.obj_in(torch.cat([b["obj"], oid], dim=-1))
        obj_valid = b["obj_mask"]
        glob = self.glob_in(torch.cat([b["glob"], self.ask_emb(b["ask_kind"])], dim=-1))[:, None]
        tokens = torch.cat([x + self.type_emb[0], seat + self.type_emb[1], obj + self.type_emb[2], glob + self.type_emb[3]], dim=1)
        valid = torch.cat([sys_valid, seat_valid, obj_valid, torch.ones(n, 1, dtype=torch.bool)], dim=1)
        for blk in self.joint_blocks:
            tokens = blk(tokens, valid)
        tokens = self.ln_out(tokens)
        me = tokens[:, s.max_sys]
        h = torch.cat([self.readout(tokens, valid), me], dim=-1)
        return tokens, valid, h

    def forward(self, b: dict[str, torch.Tensor], policy: bool = True) -> dict[str, torch.Tensor]:
        s, cfg = self.schema, self.cfg
        tokens, valid, h = self.trunk(b)
        n = tokens.shape[0]
        hv = F.relu(self.v1(h))
        win = self.v_win(hv)
        vp = self.v_vp(hv)
        if not policy:
            res = {"win": win, "vp": vp, "logits": torch.zeros(n, 1)}
            if cfg.gain:
                res["gain"] = self._gain(h, tokens)
            if cfg.gain2:
                res["gain2"] = self._gain(h, tokens, second=True)
            if cfg.time:
                res["time"] = self.t2(F.relu(self.t1(torch.cat([h, tokens[:, s.max_sys]], dim=-1))))
            if cfg.time2:
                res["time2"] = self.u2(F.relu(self.u1(torch.cat([h, tokens[:, s.max_sys]], dim=-1))))
            if cfg.mile:
                res["mile"] = self.m2(F.relu(self.m1(torch.cat([h, tokens[:, s.max_sys]], dim=-1))))
            if cfg.time_all:
                res.update(self._time_all(h, tokens))
            return res
        # Policy.
        k = b["opt"].shape[1]
        sys_tok = tokens[:, : s.max_sys]
        obj_tok = tokens[:, s.max_sys + s.seats : s.max_sys + s.seats + s.max_obj]
        p0 = b["opt_ptr"][..., 0]
        p1 = b["opt_ptr"][..., 1]
        g_sys = torch.gather(sys_tok, 1, p0.clamp(min=0)[..., None].expand(n, k, cfg.d)) * (p0 >= 0)[..., None].to(tokens.dtype)
        g_obj = torch.gather(obj_tok, 1, p1.clamp(min=0)[..., None].expand(n, k, cfg.d)) * (p1 >= 0)[..., None].to(tokens.dtype)
        e = torch.cat([h[:, None].expand(n, k, 2 * cfg.d), g_sys, g_obj, self.kind_emb(b["opt_kind"]), b["opt"]], dim=-1)
        logits = self.p2(F.relu(self.p1(e)))[..., 0]
        res = {"win": win, "vp": vp, "logits": logits}
        if cfg.gain:
            res["gain"] = self._gain(h, tokens)
        if cfg.gain2:
            res["gain2"] = self._gain(h, tokens, second=True)
        if cfg.time:
            res["time"] = self.t2(F.relu(self.t1(torch.cat([h, tokens[:, s.max_sys]], dim=-1))))
        if cfg.time2:
            res["time2"] = self.u2(F.relu(self.u1(torch.cat([h, tokens[:, s.max_sys]], dim=-1))))
        if cfg.mile:
            res["mile"] = self.m2(F.relu(self.m1(torch.cat([h, tokens[:, s.max_sys]], dim=-1))))
        if cfg.time_all:
            res.update(self._time_all(h, tokens))
        return res

    def _time_all(self, h: torch.Tensor, tokens: torch.Tensor) -> dict:
        """The time and milestone heads on every relative seat's token: `time_s` [n, seats, TIME_OUT], `mile_s` [n, seats, MILE_OUT]."""
        s, n = self.schema, h.shape[0]
        seat_tok = tokens[:, s.max_sys : s.max_sys + s.seats]
        x = torch.cat([h[:, None].expand(n, s.seats, h.shape[-1]), seat_tok], dim=-1)
        out = {"time_s": self.t2(F.relu(self.t1(x)))}
        if self.cfg.mile:
            out["mile_s"] = self.m2(F.relu(self.m1(x)))
        return out

    def _gain(self, h: torch.Tensor, tokens: torch.Tensor, second: bool = False) -> torch.Tensor:
        """[n, seats, 6] class logits of the gain of each (actor-relative) seat."""
        s, n = self.schema, h.shape[0]
        seat_tok = tokens[:, s.max_sys : s.max_sys + s.seats]
        hg = torch.cat([h[:, None].expand(n, s.seats, h.shape[-1]), seat_tok], dim=-1)
        if second:
            return self.n2(F.relu(self.n1(hg)))
        return self.g2(F.relu(self.g1(hg)))


def allowed(b: dict[str, torch.Tensor]) -> torch.Tensor:
    return b["opt_valid"] & b["opt_mask"]


def masked_logits(out: dict, b: dict) -> torch.Tensor:
    return out["logits"].masked_fill(~allowed(b), NEG)


@dataclass
class Losses:
    total: torch.Tensor
    policy: torch.Tensor
    value: torch.Tensor
    vp: torch.Tensor
    agree: float
    agree_n: int


def losses(out: dict, b: dict, smoothing: float = 0.05, w_value: float = 1.0, w_vp: float = 0.1) -> Losses:
    ok = allowed(b)
    logits = masked_logits(out, b)
    logp = torch.log_softmax(logits, dim=-1)
    has = b["has_pi"]
    k_ok = ok.sum(dim=-1, keepdim=True).clamp(min=1).to(logp.dtype)
    target = (1 - smoothing) * b["pi"] + smoothing * ok.to(logp.dtype) / k_ok
    target = target * ok
    wp = b.get("w_policy")
    wv = b.get("w_value")
    if has.any():
        ce = -(target * logp.masked_fill(~ok, 0.0)).sum(dim=-1)
        if wp is None:
            pol = ce[has].mean()
        else:
            pol = (ce * wp)[has].sum() / wp[has].sum().clamp(min=1e-6)
        agree_rows = has
        pred = logits.argmax(dim=-1)
        best = b["pi"].argmax(dim=-1)
        agree = (pred[agree_rows] == best[agree_rows]).float().mean().item()
        agree_n = int(agree_rows.sum().item())
    else:
        pol = logits.sum() * 0.0
        agree, agree_n = 0.0, 0
    vce = -(b["z"] * torch.log_softmax(out["win"], dim=-1)).sum(dim=-1)
    vmse = ((out["vp"] - b["vp"]) ** 2).mean(dim=-1)
    if wv is None:
        val, vp = vce.mean(), vmse.mean()
    else:
        # Per-game subsampling of the value targets: each game counts with at most a fixed number of records.
        den = wv.sum().clamp(min=1e-6)
        val, vp = (vce * wv).sum() / den, (vmse * wv).sum() / den
    return Losses(total=pol + w_value * val + w_vp * vp, policy=pol, value=val, vp=vp, agree=agree, agree_n=agree_n)


def parameter_count(net: nn.Module) -> int:
    return sum(p.numel() for p in net.parameters())
