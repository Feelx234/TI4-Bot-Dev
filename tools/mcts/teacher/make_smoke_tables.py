#!/usr/bin/env python3
"""Smoke tables of the teacher knobs (docs/MCTS_GENERATION_TEACHER_KNOBS.md): one tables.jsonl per arm, all four seats the same
generator seat key (plain 256/64 recipe, no kb schedule) with the arm's knobs; the same seeds in every arm.

usage: make_smoke_tables.py OUT_DIR [--first 8090000] [--games 8] [--net PATH] [--ens PATH+PATH] [--arms a,b,..]
"""
import argparse
import json
import os

NETS = "/root/deploytmp/diversity/nets"
BASE = "mcts:net={net},sims={sims},m=8,gumbel=1,full=0.25,lead=product,waste=both,wpen=0.02,wmove=1,hgate=1,reach=1"
ARMS = {
    "baseline-256": ("256/64", ""),
    "kavg2-two-full-searches-512": ("512/128", ",kavg=2"),
    "kavg2-equal-cost-256": ("256/64", ",kavg=2"),
    "kavg4-equal-cost-256": ("256/64", ",kavg=4"),
    "ensemble3-256": ("256/64", ",ens={ens}"),
    "nodes8192-1024": ("1024/256", ",nodes=8192"),
    "default-cap-1024": ("1024/256", ""),
    "profile-baseline-256": ("256/64", ""),
    "cscale0.1-256": ("256/64", ",cscale=0.1"),
    "cscale0.3-256": ("256/64", ",cscale=0.3"),
    "qnorm-floor0.05-256": ("256/64", ",qnorm=floor0.05"),
    "target-only-cscale0.1-256": ("256/64", ",tcscale=0.1"),
}


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("out")
    ap.add_argument("--first", type=int, default=8090000)
    ap.add_argument("--games", type=int, default=8)
    ap.add_argument("--net", default=f"{NETS}/warm-start-20261128-1800/weights.t4w")
    ap.add_argument("--ens", default=f"{NETS}/warm-start-20261128-1200/weights.t4w+{NETS}/warm-start-20261128-0600/weights.t4w")
    ap.add_argument("--arms", default=",".join(ARMS))
    a = ap.parse_args()
    for arm in a.arms.split(","):
        sims, extra = ARMS[arm]
        seat = BASE.format(net=a.net, sims=sims) + extra.format(ens=a.ens)
        d = os.path.join(a.out, arm)
        os.makedirs(d, exist_ok=True)
        with open(os.path.join(d, "tables.jsonl"), "w") as f:
            for seed in range(a.first, a.first + a.games):
                line = {"id": f"tk-{arm}-{seed}", "seed": seed, "place": 0, "seats": [seat] * 4, "players": ["x"] * 4,
                        "xp": [{"tally": True}] * 4, "type": "allnet", "source": f"teacher-knobs-{arm}", "recorded": [True] * 4}
                f.write(json.dumps(line) + "\n")
        print(d, seat)


if __name__ == "__main__":
    main()
