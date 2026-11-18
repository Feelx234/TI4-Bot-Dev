#!/bin/bash
# Paired summary of turn-halving and baseline arms vs normal 64/16 on seeds 0..N-1. usage: arms.sh N ARM [ARM ..]
# Inputs: /root/deploytmp/fakeopp/bench/bench.jsonl (normal, normal256, blend arms) + /root/deploytmp/halving/bench/{baseline,halving,extend,extend_n256}.jsonl
N=$1; shift
T=$(dirname "$0")/..
TMP=$(mktemp)
cat /root/deploytmp/fakeopp/bench/bench.jsonl /root/deploytmp/halving/bench/baseline.jsonl /root/deploytmp/halving/bench/halving.jsonl /root/deploytmp/halving/bench/extend.jsonl /root/deploytmp/halving/bench/extend_n256.jsonl 2>/dev/null \
  | python3 -c "
import json, sys
for l in sys.stdin:
    r = json.loads(l)
    if int(r['id'].rsplit('-', 1)[1]) < $N:
        sys.stdout.write(l)" > $TMP
for a in "$@"; do
  python3 $T/fakeopp/bench_report.py $TMP normal $a | python3 -c "
import sys
rows = {}
for l in sys.stdin:
    p = l.split()
    if p and len(p) == 5 and p[0] not in rows and p[0] in ('win','win_by5','win_by6','win_by7','vp_after_r2','vp_after_r3','vp_after_r4','vp_after_r5','round','secs'):
        rows[p[0]] = (p[-2], p[-1], p[-3])
    if l.startswith('/'):
        n = l.split(':')[1].split()[0]
print('$a'.ljust(56), 'n', n, ' win %s +- %s' % rows['win'][:2], ' by5/6/7 %s/%s/%s' % (rows['win_by5'][0], rows['win_by6'][0], rows['win_by7'][0]),
      ' VP r2-5 %s/%s/%s/%s' % tuple(rows[k][0] for k in ('vp_after_r2','vp_after_r3','vp_after_r4','vp_after_r5')), ' round %s' % rows['round'][0], ' s/game %s' % rows['secs'][2])
"
done
rm -f $TMP
