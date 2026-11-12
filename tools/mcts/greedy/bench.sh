#!/bin/bash
# bench.sh NAME SPEC [N=240] [WORKERS=4] [extra mcts_tables flags...]: N paired tables (seeds 1,000,000..; the tested seat cycles through the 4 places, 24 seats each,
# the other three seats rule bots v7) into /root/deploytmp/greedy1/results/NAME.jsonl. SPEC is a seat spec ("rule" or "mcts:...").
set -e
NAME=$1; SPEC=$2; N=${3:-240}; W=${4:-4}; shift 4 || shift $#
D=/root/deploytmp/greedy1
BIN=${BIN:-$D/../greedy1-target/gate/mcts_tables}
mkdir -p $D/results $D/tables
/root/mcts-venv/bin/python - "$NAME" "$SPEC" "$N" <<'P'
import json, sys
name, spec, n = sys.argv[1], sys.argv[2], int(sys.argv[3])
with open(f"/root/deploytmp/greedy1/tables/{name}.jsonl", "w") as f:
    for i in range(n):
        p = (i // 24) % 4
        seats = ["rule"] * 4
        seats[p] = spec
        f.write(json.dumps({"id": f"{name}-{i}", "seed": 1000000 + i, "place": p, "seats": seats, "players": ["x"] * 4}) + "\n")
P
$BIN --tables $D/tables/$NAME.jsonl --out $D/results/$NAME.jsonl --workers $W --bot-version 7 "$@" 2> $D/results/$NAME.log
touch $D/results/$NAME.done
