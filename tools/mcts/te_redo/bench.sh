#!/bin/bash
# te redo bench row: bench.sh NAME NET SIMS TAG CARDS N [WORKERS]   rows in /root/deploytmp/te-redo/results/NAME-TAG[-pok].jsonl
# 960 (or N) paired seeds 1,000,000.., place = (i/24)%4, the net seat against 3 rule bots v7, m 8, Gumbel 0, Support trades off for ALL rows.
D=/root/deploytmp/te-redo; R=$D/results; mkdir -p $R
NAME=$1 NET=$2 SIMS=$3 TAG=$4 CARDS=$5 N=${6:-960}
ROW=$NAME-$TAG; [ "$CARDS" = pok ] && ROW=$ROW-pok
[ -f $R/$ROW.done ] && exit 0
python3 - "$ROW" "$NET" "$SIMS" "$N" <<'P'
import json, sys
row, net, sims, n = sys.argv[1], sys.argv[2], sys.argv[3], int(sys.argv[4])
spec = f"mcts:net={net},sims={sims},m=8,gumbel=0"
with open(f"/root/deploytmp/te-redo/results/tables-{row}.jsonl", "w") as f:
    for i in range(n):
        p = (i // 24) % 4
        seats = ["rule"] * 4
        seats[p] = spec
        f.write(json.dumps({"id": f"{row}-{i}", "seed": 1000000 + i, "place": p, "seats": seats, "players": ["x"] * 4}) + "\n")
P
TI4_MCTS_CARD_SET=$CARDS nice -n 10 $D/bin/mcts_tables --tables $R/tables-$ROW.jsonl --out $R/$ROW.jsonl --workers ${7:-6} --bot-version 7 --no-support-trade 2> $R/$ROW.log
touch $R/$ROW.done
