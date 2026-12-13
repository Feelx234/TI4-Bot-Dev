#!/usr/bin/env python3
"""soup.py OUT.t4w NET.t4w [NET.t4w ...]: the unweighted mean of the weights of several nets of one architecture (weight averaging)."""
import sys
from pathlib import Path
import numpy as np
sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from ti4mcts.export import read_weights


def main():
    out, nets = sys.argv[1], sys.argv[2:]
    header0, _ = read_weights(nets[0])
    ws = []
    for p in nets:
        h, w = read_weights(p)
        assert h["config"] == header0["config"] and h["dims"] == header0["dims"] and [(t["name"], t["shape"]) for t in h["tensors"]] == [(t["name"], t["shape"]) for t in header0["tensors"]], p
        ws.append(w)
    raw = Path(nets[0]).read_bytes()
    n = int.from_bytes(raw[8:12], "little")
    mean = np.concatenate([np.mean([w[t["name"]] for w in ws], axis=0).astype("<f4").ravel() for t in header0["tensors"]])
    Path(out).parent.mkdir(parents=True, exist_ok=True)
    Path(out).write_bytes(raw[:12 + n] + mean.tobytes())
    first = np.frombuffer(raw, dtype="<f4", offset=12 + n)
    print(f"{out}: mean of {len(nets)} nets, {mean.size} floats; rms distance from the first net {np.sqrt(np.mean((mean - first) ** 2)):.5f} (rms of the first {np.sqrt(np.mean(first ** 2)):.3f})")


main()
