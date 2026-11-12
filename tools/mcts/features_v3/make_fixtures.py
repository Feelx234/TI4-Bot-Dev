"""make_fixtures.py WEIGHTS.t4w SHARD OUT_DIR [N]: parity fixtures (inputs, PyTorch outputs, weights) of a trained net on N records of a shard.
`TI4_MCTS_FIXTURES=OUT_DIR cargo test -p ti4-mcts-net --test parity` then compares the Rust forward pass; `mcts_net_bench --weights OUT/weights.t4w --inputs OUT/inputs`
times it. A v2 net on a v3 shard is expanded with zero columns (not a v2 timing: use a v2 shard for that)."""
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from ti4mcts.data import Shard  # noqa: E402
from ti4mcts.export import load_net, write_fixtures  # noqa: E402

w, shard, out = sys.argv[1:4]
n = int(sys.argv[4]) if len(sys.argv) > 4 else 200
s = Shard(shard)
print(write_fixtures(load_net(w, s.schema), s, out, n=n, seed=0))
