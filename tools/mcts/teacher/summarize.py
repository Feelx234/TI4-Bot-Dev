#!/usr/bin/env python3
"""Summaries of teacher-knob smoke runs (docs/MCTS_GENERATION_TEACHER_KNOBS.md).

  summarize.py compare DIR_A DIR_B          determinism: per seed winner, VP, decisions, searched counts, answer log equal?
  summarize.py cost DIR [DIR ...]           per arm: games, errors, CPU-s / game, CPU-s / searched decision, records, shards loadable
"""
import glob
import gzip
import io
import json
import os
import sys

import numpy as np


def results(d):
    out = {}
    for line in open(os.path.join(d, "results.jsonl")):
        r = json.loads(line)
        out[r["seed"]] = r
    return out


def key(r):
    z = r.get("z")
    return (r.get("error"), tuple(r.get("vp", [])), z and tuple(z), r.get("decisions"), r.get("steps"), tuple(c["searched"] for c in r.get("counts", [])),
            tuple(c["delegated"] for c in r.get("counts", [])), r.get("records"))


def answers(d):
    by = {}
    for line in open(os.path.join(d, "answers.jsonl")):
        r = json.loads(line)
        by[r.get("seed")] = line
    return by


def compare(a, b):
    ra, rb = results(a), results(b)
    same = True
    for s in sorted(set(ra) | set(rb)):
        x, y = ra.get(s), rb.get(s)
        eq = x is not None and y is not None and key(x) == key(y)
        same &= eq
        print(s, "equal" if eq else "DIFFERENT", key(x) if x else None, "" if eq else key(y) if y else None)
    aa, ab = answers(a), answers(b)
    ans_eq = aa == ab
    print("results equal:", same, "| answer logs equal:", ans_eq, f"({len(aa)} vs {len(ab)} games)")


def cpu(d):
    t = open(os.path.join(d, "time.txt")).read().split()
    return float(t[1]) + float(t[3])


def shards_ok(d):
    n, bad = 0, 0
    for sd in glob.glob(os.path.join(d, "shards", "*")):
        for f in glob.glob(os.path.join(sd, "*.npy.gz")):
            try:
                a = np.load(io.BytesIO(gzip.decompress(open(f, "rb").read())))
                n += 1
                if a.dtype.kind == "f" and not np.isfinite(a.astype(np.float64)).all():
                    bad += 1
            except Exception:
                bad += 1
    return n, bad


def pi_rows(d, stats=None):
    """Policy-target rows (sum of each row of pi over its mask) as a sanity check; `stats` (a list) gets (entropy nats, max) per row."""
    sums = []
    for sd in glob.glob(os.path.join(d, "shards", "*")):
        f, o = os.path.join(sd, "pi.npy.gz"), os.path.join(sd, "opt_off.npy.gz")
        if os.path.exists(f) and os.path.exists(o):
            pi = np.load(io.BytesIO(gzip.decompress(open(f, "rb").read()))).astype(np.float64)
            off = np.load(io.BytesIO(gzip.decompress(open(o, "rb").read()))).astype(np.int64)
            sums.extend(np.add.reduceat(pi, off[:-1]).tolist() if len(off) > 1 else [])
            if stats is not None:
                for a, b in zip(off[:-1], off[1:]):
                    p = pi[a:b]
                    q = p[p > 0]
                    stats.append((float(-(q * np.log(q)).sum()), float(p.max()) if len(p) else 1.0))
    return np.array(sums)


def cost(dirs):
    print("| arm | games | errors | finished | CPU-s/game | searched decisions/game | CPU-ms/searched decision | sims/searched decision | records | shard files (bad) | pi row sum min-max | target entropy (nats) | one-hot targets (max > 0.99) |")
    print("|---|---|---|---|---|---|---|---|---|---|---|---|---|")
    for d in dirs:
        r = results(d)
        g = len(r)
        err = sum(1 for x in r.values() if x.get("error"))
        fin = sum(1 for x in r.values() if x.get("finished"))
        searched = sum(c["searched"] for x in r.values() for c in x.get("counts", []))
        sims = [c["kavg"][3] for x in r.values() for c in x.get("counts", []) if "kavg" in c]
        recs = sum(x.get("records", 0) for x in r.values())
        c = cpu(d)
        n, bad = shards_ok(d)
        st = []
        ps = pi_rows(d, st)
        ent = np.mean([e for e, _ in st]) if st else float("nan")
        oh = np.mean([m > 0.99 for _, m in st]) if st else float("nan")
        spd = f"{sum(sims) / searched:.0f}" if sims else "-"
        prange = f"{ps.min():.3f}-{ps.max():.3f}" if len(ps) else "-"
        print(f"| {os.path.basename(d.rstrip('/'))} | {g} | {err} | {fin} | {c / g:.0f} | {searched / g:.0f} | {1000 * c / max(searched, 1):.0f} | {spd} | {recs} | {n} ({bad}) | {prange} | {ent:.3f} | {100 * oh:.1f} % |")


if __name__ == "__main__":
    if sys.argv[1] == "compare":
        compare(sys.argv[2], sys.argv[3])
    else:
        cost(sys.argv[2:])
