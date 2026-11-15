#!/bin/bash
# bench_net.sh NAME NET [WORKERS=4] [N=960] [EXTRA_SEAT_KEYS=hgate=1,reach=1]
# 960 paired seeds 1,000,000.. (place = (i/24)%4), the net seat (64/16, m 8, Gumbel 0, lead=product) against 3 rule bots v7 (--no-support-trade --rule-leadership-multi, te cards),
# the seat spec of the new nets with hgate=1,reach=1 (the data is gated; a net's own header picks its feature version). Rows: /root/deploytmp/reach/bench/NAME.jsonl
D=/root/deploytmp/diversity; B=/root/deploytmp/reach/bench; mkdir -p $B
NAME=$1 NET=$2 W=${3:-4} N=${4:-960} EXTRA=${5:-hgate=1,reach=1}
[ -f $B/$NAME.done ] && exit 0
python3 - "$NAME" "$NET" "$N" "$EXTRA" <<'P'
import json, sys
row, net, n, extra = sys.argv[1], sys.argv[2], int(sys.argv[3]), sys.argv[4]
spec = f"mcts:net={net},sims=64/16,m=8,gumbel=0,lead=product" + ("," + extra if extra else "")
# the same tables as the baselines b960-ck*.jsonl (seeds 1,000,000.., the net at seat 0), only the net seat's spec changes
with open("/root/deploytmp/diversity/loop/b960-ck9.tables.jsonl") as src, open(f"/root/deploytmp/reach/bench/tables-{row}.jsonl", "w") as f:
    for i, line in enumerate(src):
        if i >= n: break
        t = json.loads(line); t["id"] = f"{row}-{i}"; t["seats"][t["mine"][0]] = spec
        f.write(json.dumps(t) + "\n")
P
BIN=$D/bin/mcts_tables; [ -x /root/deploytmp/reach/bin/mcts_tables ] && BIN=/root/deploytmp/reach/bin/mcts_tables   # the reach-cache build
TI4_REACH_CACHE=1 TI4_MCTS_CARD_SET=te nice -n 10 $BIN --tables $B/tables-$NAME.jsonl --out $B/$NAME.jsonl --workers $W --bot-version 7 --no-support-trade --rule-leadership-multi 2> $B/$NAME.log
touch $B/$NAME.done
