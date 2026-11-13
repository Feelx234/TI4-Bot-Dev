#!/bin/bash
# greedy hybrid on the ck5 trunk: waits for greedy/g1ck5/weights.t4w, then 3 paired 240-seed rows (seeds 1,000,000.., place (i/24)%4, 3 rule bots with
# leadership_multi on, Support knob on, te cards, 2 workers, low priority): A old (te-s3 + g1te), B (ck5 + g1te), C (ck5 + g1ck5). Results in /root/deploytmp/diversity/greedy.
D=/root/deploytmp/diversity; G=$D/greedy; BIN=$D/bin/mcts_tables
TE=/root/deploytmp/te-redo/nets/te-s3/weights.t4w; CK5=$D/nets/ck5/weights.t4w; G1TE=/root/deploytmp/greedy1/nets/g1te/weights.t4w; G1CK5=$G/g1ck5/weights.t4w
while [ ! -f $G1CK5 ]; do sleep 30; done
row() { NAME=$1 NET=$2 GR=$3
  [ -f $G/$NAME.done ] && return
  python3 - "$NAME" "$NET" "$GR" <<'P'
import json, sys
name, net, gr = sys.argv[1:4]
spec = f"mcts:net={net},greedy={gr},leaf=greedy,early=search,sims=64/16,m=8,gumbel=0,from=3,crit=max,winw=0.75,lead=product"
with open(f"/root/deploytmp/diversity/greedy/{name}.tables.jsonl", "w") as f:
    for i in range(240):
        p = (i // 24) % 4; seats = ["rule"] * 4; seats[p] = spec
        f.write(json.dumps({"id": f"{name}-{i}", "seed": 1000000 + i, "place": p, "seats": seats, "players": ["x"] * 4, "group": "a", "mine": [p]}) + "\n")
P
  TI4_MCTS_CARD_SET=te nice -n 15 $BIN --tables $G/$NAME.tables.jsonl --out $G/$NAME.jsonl --workers 2 --bot-version 7 --no-support-trade --rule-leadership-multi 2> $G/$NAME.log
  touch $G/$NAME.done; }
row A-old $TE $G1TE
row B-ck5-g1te $CK5 $G1TE
row C-ck5-g1ck5 $CK5 $G1CK5
T=/root/TI4-Bot-Dev/.claude/worktrees/diversity-1/tools/mcts/diversity
{ for p in "A-old B-ck5-g1te" "A-old C-ck5-g1ck5" "B-ck5-g1te C-ck5-g1ck5"; do set -- $p; echo "$2 vs $1: $(python3 $T/paired_diff.py $G/$1.jsonl $G/$2.jsonl)"; done; } > $G/summary.txt
