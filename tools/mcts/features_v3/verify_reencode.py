"""Check a re-encoded (v3) generation against the stored (v2) one: same records, same option counts, v2 columns identical.

python tools/mcts/features_v3/verify_reencode.py OLD [OLD...] --new NEW [NEW...] [--seeds S...] [--out report.json]
Records are matched by (seed, actor, decision) from the meta columns. Prints a JSON report; exit 1 on any mismatch.
"""
from __future__ import annotations

import argparse
import json
import sys
from pathlib import Path

import numpy as np

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from ti4mcts.data import Shard  # noqa: E402
from ti4mcts.stream import find_shards  # noqa: E402


def index(paths, seeds=None):
    """key -> (shard number, row), and the shards."""
    out, shards = {}, []
    for p in find_shards(paths):
        s = Shard(p)
        shards.append(s)
        seed, actor, dec = s.meta("seed"), s.meta("actor"), s.meta("decision")
        for r in range(len(s)):
            if seeds is not None and int(seed[r]) not in seeds:
                continue
            out[(int(seed[r]), int(actor[r]), int(dec[r]))] = (len(shards) - 1, r)
    return out, shards


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("old", nargs="+")
    ap.add_argument("--new", nargs="+", required=True)
    ap.add_argument("--seeds", nargs="*", type=int, default=None, help="only these game seeds")
    ap.add_argument("--out", default=None)
    a = ap.parse_args()
    seeds = set(a.seeds) if a.seeds else None
    new, ns = index(a.new, seeds)
    old, os_ = index(a.old, {k[0] for k in new} if seeds is None else seeds)
    res = {"old_records": len(old), "new_records": len(new), "missing_in_new": len([k for k in old if k not in new]),
           "extra_in_new": len([k for k in new if k not in old]), "k_mismatch": 0, "v2_columns_mismatch": 0, "target_mismatch": 0, "checked": 0, "first_bad": []}
    o0 = os_[0].schema
    for key, (si, r) in old.items():
        if key not in new:
            continue
        sj, q = new[key]
        ao, an = os_[si].a, ns[sj].a
        lo, hi = int(ao["opt_off"][r]), int(ao["opt_off"][r + 1])
        lo2, hi2 = int(an["opt_off"][q]), int(an["opt_off"][q + 1])
        res["checked"] += 1
        bad = None
        if hi - lo != hi2 - lo2:
            res["k_mismatch"] += 1
            bad = "k"
        else:
            same = (
                np.array_equal(ao["sys"][r], an["sys"][q][:, : o0.fs])
                and np.array_equal(ao["seat"][r], an["seat"][q][:, : o0.fp])
                and np.array_equal(ao["obj"][r], an["obj"][q][:, : o0.fo])
                and np.array_equal(ao["glob"][r], an["glob"][q][: o0.fg])
                and np.array_equal(ao["opt"][lo:hi], an["opt"][lo2:hi2])
                and np.array_equal(ao["sys_id"][r], an["sys_id"][q])
                and np.array_equal(ao["adj"][r], an["adj"][q])
                and np.array_equal(ao["seat_fac"][r], an["seat_fac"][q])
                and np.array_equal(ao["obj_id"][r], an["obj_id"][q])
                and np.array_equal(ao["opt_kind"][lo:hi], an["opt_kind"][lo2:hi2])
                and np.array_equal(ao["opt_ptr"][lo:hi], an["opt_ptr"][lo2:hi2])
                and np.array_equal(ao["opt_mask"][lo:hi], an["opt_mask"][lo2:hi2])
                and int(ao["ask_kind"][r]) == int(an["ask_kind"][q])
            )
            if not same:
                res["v2_columns_mismatch"] += 1
                bad = "v2"
            elif not (
                np.array_equal(ao["pi"][lo:hi], an["pi"][lo2:hi2])
                and np.array_equal(ao["z"][r], an["z"][q])
                and np.array_equal(ao["vp"][r], an["vp"][q])
                and np.array_equal(ao["meta"][r], an["meta"][q])
            ):
                res["target_mismatch"] += 1
                bad = "target"
        if bad and len(res["first_bad"]) < 10:
            res["first_bad"].append([list(key), bad])
    res["ok"] = not (res["missing_in_new"] or res["extra_in_new"] or res["k_mismatch"] or res["v2_columns_mismatch"] or res["target_mismatch"])
    print(json.dumps(res))
    if a.out:
        Path(a.out).write_text(json.dumps(res, indent=1))
    sys.exit(0 if res["ok"] else 1)


if __name__ == "__main__":
    main()
