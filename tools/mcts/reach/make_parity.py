"""make_parity.py VERSION SHARD OUT_DIR [N] [WEIGHTS|scratch:CONFIG_WEIGHTS]: parity fixtures of a net on feature VERSION (3, 4 or 5) views of a shard.
A random-init net (default `scratch:` the config of ck9) exercises the new reach columns (a zero-init warm start would not).
`TI4_MCTS_FIXTURES=OUT_DIR cargo test -p ti4-mcts-net --test parity` then compares the Rust forward pass (tolerance 1e-4)."""
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import torch  # noqa: E402

from ti4mcts import data  # noqa: E402
from ti4mcts.export import load_net, read_weights, write_fixtures  # noqa: E402
from ti4mcts.model import Config, Net  # noqa: E402

version, shard, out = int(sys.argv[1]), sys.argv[2], sys.argv[3]
n = int(sys.argv[4]) if len(sys.argv) > 4 else 200
w = sys.argv[5] if len(sys.argv) > 5 else "scratch:/root/deploytmp/diversity/nets/ck9/weights.t4w"
data.set_target_version(version)
s = data.Shard(shard)
schema = data.target_schema(s.schema)
if w.startswith("scratch:"):
    torch.manual_seed(1)
    net = Net(schema, Config.from_dict(read_weights(w[8:])[0]["config"]))
else:
    net = load_net(w, schema)
print(write_fixtures(net, s, out, n=n, seed=0))
