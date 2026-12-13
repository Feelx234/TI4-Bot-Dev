#!/usr/bin/env python3
"""extrapolate.py OUT.t4w FROM.t4w TO.t4w ALPHA : weights FROM + ALPHA * (TO - FROM) (ALPHA 1 = TO, > 1 = a longer step along the fine-tune direction)."""
import sys
from pathlib import Path
import numpy as np

out, a, b, alpha = sys.argv[1], sys.argv[2], sys.argv[3], float(sys.argv[4])
ra, rb = Path(a).read_bytes(), Path(b).read_bytes()
n = int.from_bytes(ra[8:12], "little")
assert ra[:12 + n] == rb[:12 + n], "nets differ in header"
x, y = (np.frombuffer(r, dtype="<f4", offset=12 + n) for r in (ra, rb))
Path(out).parent.mkdir(parents=True, exist_ok=True)
Path(out).write_bytes(ra[:12 + n] + (x + alpha * (y - x)).astype("<f4").tobytes())
print(out)
