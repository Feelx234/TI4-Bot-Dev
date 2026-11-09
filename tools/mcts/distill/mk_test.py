import json
N="/root/deploytmp/mcts-selfplay/loop3-mean/gen2/net/weights.t4w"
with open("/root/deploytmp/distill/t_test.jsonl","w") as f:
    for i in range(6):
        s=["rule"]*4; s[i%4]=f"mcts:net={N},sims=64/16,m=8,gumbel=0"
        f.write(json.dumps({"id":f"t{i}","seed":9000000+i,"place":i%4,"seats":s,"players":["x"]*4})+"\n")
