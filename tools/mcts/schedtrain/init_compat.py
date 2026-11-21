"""Dry check: does a weights file load into the trainer's model on the v5 target schema (same path as selfplay_train's non-scratch --init)?
usage: init_compat.py WEIGHTS [HELD_DIR]  -> prints one JSON line {"ok": bool, "why": str}; exit 0 either way."""
import json, os, sys
sys.path.insert(0, os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
os.environ.setdefault("TI4_FEATURE_VERSION", "5")
try:
    from ti4mcts.data import Shard, target_schema
    from ti4mcts.export import load_net
    from ti4mcts.stream import find_shards
    held = sys.argv[2] if len(sys.argv) > 2 else "/root/deploytmp/reach/data/v5-held"
    sp = find_shards([held])
    schema = target_schema(Shard(sp[0]).schema)
    load_net(sys.argv[1], schema)
    print(json.dumps({"ok": True, "why": "loads"}))
except BaseException as e:
    print(json.dumps({"ok": False, "why": f"{type(e).__name__}: {str(e)[:300]}"}))
