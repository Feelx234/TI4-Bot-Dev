#!/usr/bin/env python3
"""Fixed evaluation tables (paired across checkpoints): make_eval.py OUT NET [PREV_NET]
Seeds 6,000,000.. (never trained on: reshard_div skips them, no --record). The net seat plays 64/16 (m 8, Gumbel 0, lead=product).
Groups (120 games each; the rule bots run with leadership_multi ON via the harness flag --rule-leadership-multi):
 a rule : net + 3 rule bots        b nets: net + te-s3 + scratch-v3 + net-gb (64/16)     c greedy: net + hybrid + stage 2 + 1 rule
 d h2h  : net, PREV, net, PREV (places alternate; PREV = the previous checkpoint net, te-s3 for the first)
Line fields: group, mine = places of the net seat(s)."""
import json, sys
import re as _re
def hg(net):
    """home gate (core-mcts-homegate-1): `hgate=1` for the net seat of checkpoints ck10 and later (their training data carries gated features); te-s3 and ck<=9 stay ungated."""
    if "/reach/nets/" in net:  # v4/v5-header nets (v5 is the default net): hgate + reach columns
        return ",hgate=1,reach=1"
    m = _re.search(r"/ck(\d+)/", net)
    return ",hgate=1" if m and int(m.group(1)) >= 10 else ""
sys.argv = sys.argv
out, net = sys.argv[1], sys.argv[2]
prev = sys.argv[3] if len(sys.argv) > 3 else "/root/deploytmp/te-redo/nets/te-s3/weights.t4w"
TE, S3, GB = "/root/deploytmp/te-redo/nets/te-s3/weights.t4w", "/root/deploytmp/features-v3/nets/scratch-v3/weights.t4w", "/root/deploytmp/mcts-data/distill/net-gb/weights.t4w"
G1, G1TE = "/root/deploytmp/greedy1/nets/g1/weights.t4w", "/root/deploytmp/greedy1/nets/g1te/weights.t4w"
sp = lambda n: f"mcts:net={n},sims=64/16,m=8,gumbel=0,lead=product{hg(n)}"
HYB = f"mcts:net={TE},greedy={G1TE},leaf=greedy,early=search,sims=64/16,m=8,gumbel=0,from=3,crit=max,winw=0.75,lead=product"
S2 = f"mcts:net={S3},greedy={G1},leaf=greedy,early=search,sims=64/16,m=8,gumbel=0,from=3,crit=max,lead=product"
BASE = int(sys.argv[4]) if len(sys.argv) > 4 else 6000000
PER = int(sys.argv[5]) if len(sys.argv) > 5 else 120
TAG = sys.argv[6] if len(sys.argv) > 6 else "ev"
GROUPS = dict((x.split(":")[0], int(x.split(":")[1])) for x in sys.argv[7].split(",")) if len(sys.argv) > 7 else {g: PER for g in "abcd"}
rows = []
for g, grp in enumerate("abcd"):
    for i in range(GROUPS.get(grp, 0)):
        p = i % 4
        if grp == "a": seats, mine = ["rule"] * 4, [p]; seats[p] = sp(net)
        elif grp == "b": o = [sp(TE), sp(S3), sp(GB)]; seats = o[:p] + [sp(net)] + o[p:]; mine = [p]
        elif grp == "c": o = [HYB, S2, "rule"]; seats = o[:p] + [sp(net)] + o[p:]; mine = [p]
        else: seats = [sp(net) if (j + p) % 2 == 0 else sp(prev) for j in range(4)]; mine = [j for j in range(4) if (j + p) % 2 == 0]
        rows.append({"id": f"{TAG}-{grp}-{i}", "seed": BASE + 1000 * g + i, "place": p, "seats": seats, "players": ["x"] * 4, "group": grp, "mine": mine, "type": "eval-rotating" if TAG != "ev" else "eval-fixed", "cells": ["eval-rotating:" + grp] * 4})
with open(out, "w") as f:
    for r in rows: f.write(json.dumps(r) + "\n")
