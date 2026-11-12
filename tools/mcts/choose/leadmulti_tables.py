import json, sys
name, kind, n = sys.argv[1:4]
V3="/root/deploytmp/features-v3/nets/scratch-v3/weights.t4w"
spec=f"mcts:net={V3},sims=64/16,m=8,gumbel=0"
if kind=="netprod": spec+=",lead=product"
with open(f"results/tables-{name}.jsonl","w") as f:
    for i in range(int(n)):
        p=(i//24)%4
        seats=["rule"]*4
        d={"id":f"{name}-{i}","seed":1000000+i,"place":p,"players":["x"]*4}
        if kind in("net","netprod"):
            seats[p]=spec; d["lead_multi"]=[q for q in range(4) if q!=p]
        elif kind=="tested": d["lead_multi"]=[p]
        d["seats"]=seats
        f.write(json.dumps(d)+"\n")
