#!/bin/bash
# waste bench row: run.sh NAME "EXTRA_SEAT_KEYS" [N=960] [WORKERS=2] [NET=te-s3 path]
# N paired seeds 1,000,000.., place = (i/24)%4, the net seat (64/16, m 8, Gumbel 0, lead=product + EXTRA) against 3 rule bots v7 with
# leadership_multi ON, Support trades off, te cards, the waste meter on (read-only). Rows in /root/deploytmp/waste/results/NAME.jsonl.
D=/root/deploytmp/waste; R=$D/results; mkdir -p $R
NAME=$1 EXTRA=$2 N=${3:-960} W=${4:-2} NET=${5:-/root/deploytmp/te-redo/nets/te-s3/weights.t4w}
[ -f $R/$NAME.done ] && exit 0
[ -f $R/bin-$NAME ] || cp $D/target/release/mcts_tables $R/bin-$NAME
python3 - "$NAME" "$NET" "$EXTRA" "$N" <<'P'
import json, sys
row, net, extra, n = sys.argv[1], sys.argv[2], sys.argv[3], int(sys.argv[4])
spec = f"mcts:net={net},sims=64/16,m=8,gumbel=0,lead=product" + (("," + extra) if extra else "")
with open(f"/root/deploytmp/waste/results/tables-{row}.jsonl", "w") as f:
    for i in range(n):
        p = (i // 24) % 4
        seats = ["rule"] * 4
        seats[p] = spec
        f.write(json.dumps({"id": f"{row}-{i}", "seed": 1000000 + i, "place": p, "seats": seats, "players": ["x"] * 4, "mine": [p]}) + "\n")
P
TI4_MCTS_CARD_SET=te nice -n 10 $R/bin-$NAME --tables $R/tables-$NAME.jsonl --out $R/$NAME.jsonl --workers $W --bot-version 7 --no-support-trade --rule-leadership-multi --waste-trace 2> $R/$NAME.log && [ $(wc -l < $R/$NAME.jsonl) -ge $N ] && touch $R/$NAME.done
