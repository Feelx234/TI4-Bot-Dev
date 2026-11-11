import json
def L(f): return {j['id']:j for j in map(json.loads,open('/root/deploytmp/distill/'+f))}
a,b=L('t_plain.jsonl'),L('t_rec.jsonl')
for k in a: print(k,a[k]['vp']==b[k]['vp'],a[k]['z']==b[k]['z'],a[k]['round'],b[k].get('records'))
