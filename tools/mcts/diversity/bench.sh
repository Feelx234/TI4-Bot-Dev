#!/bin/bash
# diversity bench row: bench.sh NAME NET SIMS LM(on|off) [N=960] [WORKERS=3]    rows in /root/deploytmp/diversity/results/NAME.jsonl
# N paired seeds 1,000,000.., place = (i/24)%4, the net seat (lead=product, m 8, Gumbel 0) against 3 rule bots v7 with leadership_multi
# ON (new default) or OFF, Support trades off (--no-support-trade), te cards.
D=/root/deploytmp/diversity; R=$D/results; mkdir -p $R
NAME=$1 NET=$2 SIMS=$3 LM=$4 N=${5:-960}
[ -f $R/$NAME.done ] && exit 0
python3 - "$NAME" "$NET" "$SIMS" "$N" <<'P'
import json, sys
row, net, sims, n = sys.argv[1], sys.argv[2], sys.argv[3], int(sys.argv[4])
spec = f"mcts:net={net},sims={sims},m=8,gumbel=0,lead=product"
with open(f"/root/deploytmp/diversity/results/tables-{row}.jsonl", "w") as f:
    for i in range(n):
        p = (i // 24) % 4
        seats = ["rule"] * 4
        seats[p] = spec
        f.write(json.dumps({"id": f"{row}-{i}", "seed": 1000000 + i, "place": p, "seats": seats, "players": ["x"] * 4}) + "\n")
P
FLAG=; [ "$LM" = on ] && FLAG=--rule-leadership-multi
TI4_MCTS_CARD_SET=te nice -n 10 $D/bin/mcts_tables --tables $R/tables-$NAME.jsonl --out $R/$NAME.jsonl --workers ${6:-3} --bot-version 7 --no-support-trade $FLAG 2> $R/$NAME.log
touch $R/$NAME.done
