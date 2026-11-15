"""held_v5.py NAME VERSION...: held-out report of nets/NAME on the v5-held shards (the records that carry the reach columns), net seen as feature VERSION."""
import json, os, sys
V = int(sys.argv[2]); os.environ["TI4_FEATURE_VERSION"] = str(V)
sys.path.insert(0, os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
import torch
torch.set_num_threads(1)
from ti4mcts.data import Shard, target_schema
from ti4mcts.export import load_net
from ti4mcts.selfplay_train import held_report, load_sp
from ti4mcts.stream import find_shards
sp = [load_sp(p, 40.0) for p in find_shards(["/root/deploytmp/reach/data/v5-held"])]
net = load_net(sys.argv[1] if sys.argv[1].endswith(".t4w") else f"/root/deploytmp/reach/nets/{sys.argv[1]}/weights.t4w", target_schema(sp[0].schema))
r = held_report(net, sp, [])
print(sys.argv[1], V, json.dumps({k: round(r[k], 4) for k in ("selfplay_records", "policy_ce_vs_search", "top1_vs_search", "value_ce_vs_td", "value_ce_vs_outcome")}))
