#!/bin/bash
# row D: ck5 trunk + the fully fine-tuned greedy net g1ck5f (after greedy_bench.sh finished and the fine-tune wrote its weights)
D=/root/deploytmp/diversity; G=$D/greedy; BIN=$D/bin/mcts_tables; CK5=$D/nets/ck5/weights.t4w; GF=$G/g1ck5f/weights.t4w
while [ ! -f $G/summary.txt ] || [ ! -f $GF ]; do sleep 30; done
python3 - <<'P'
import json
net="/root/deploytmp/diversity/nets/ck5/weights.t4w"; gr="/root/deploytmp/diversity/greedy/g1ck5f/weights.t4w"
spec=f"mcts:net={net},greedy={gr},leaf=greedy,early=search,sims=64/16,m=8,gumbel=0,from=3,crit=max,winw=0.75,lead=product"
with open("/root/deploytmp/diversity/greedy/D-ck5-g1ck5f.tables.jsonl","w") as f:
    for i in range(240):
        p=(i//24)%4; seats=["rule"]*4; seats[p]=spec
        f.write(json.dumps({"id":f"D-{i}","seed":1000000+i,"place":p,"seats":seats,"players":["x"]*4,"group":"a","mine":[p]})+"\n")
P
TI4_MCTS_CARD_SET=te nice -n 15 $BIN --tables $G/D-ck5-g1ck5f.tables.jsonl --out $G/D-ck5-g1ck5f.jsonl --workers 2 --bot-version 7 --no-support-trade --rule-leadership-multi 2> $G/D.log
T=/root/TI4-Bot-Dev/.claude/worktrees/diversity-1/tools/mcts/diversity
{ for x in A-old B-ck5-g1te; do echo "D-ck5-g1ck5f vs $x: $(python3 $T/paired_diff.py $G/$x.jsonl $G/D-ck5-g1ck5f.jsonl)"; done; } > $G/summary2.txt
