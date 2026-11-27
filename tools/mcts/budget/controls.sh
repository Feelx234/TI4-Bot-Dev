#!/bin/bash
# controls.sh: data-sampling control of the budget study. The head-to-head ordering of the arms (2x-N 40.7 % < 4x-N < 1x-N 49.6 %) reproduces across training seeds
# (1x-N-s1 49.3, 2x-N-s1 40.3), so it is a property of the DATA SET. Two more samples of 250 games at 1x (games 251-500 and 501-750 of the 1x run, seeds
# never used by an arm) are trained and played the same way: how much does the strength of a net vary with the 250 games it was fine-tuned on?
T=$(dirname "$(readlink -f "$0")"); B=/root/deploytmp/budget-targets; P=/root/mcts-venv/bin/python; PY=/root/deploytmp/reanalyse/py
log() { echo "$(TZ=Europe/Berlin date +%m-%d\ %H:%M) $*" >> $B/pipeline.log; }
$P -c "
s=open('$B/tab/X1x.seeds').read().split()
open('$B/tab/ctrl-b.seeds','w').write(' '.join(s[0:250])); open('$B/tab/ctrl-c.seeds','w').write(' '.join(s[250:500]))"
for c in b c; do
  [ -f $B/done/ctrl-$c ] && continue
  log "start ctrl-$c"
  TI4_PY=$PY $P $T/../reanalyse/reshard_rl.py --src $B/gen/1x/shards --seeds $B/tab/ctrl-$c.seeds --out $B/data/train-1x-N-$c --prefix t > /dev/null
  bash $T/train_budget.sh 1x-N-$c $B/data/train-1x-N-$c 300000
  $P $T/mk_h2h.py $B/bench/h2h-1x-N-$c.tables.jsonl 1x-N-$c $B/nets/1x-N-$c/weights.t4w 1920
  TI4_MCTS_CARD_SET=te TI4_REACH_CACHE=1 nice -n 5 /root/deploytmp/diversity/bin-speed/mcts_tables --tables $B/bench/h2h-1x-N-$c.tables.jsonl --out $B/bench/h2h-1x-N-$c.jsonl --workers 4 \
    --bot-version 10 --no-support-trade --rule-leadership-multi --game-timeout 1200 --max-decisions 15000 2>> $B/bench/h2h-1x-N-$c.log
  touch $B/done/ctrl-$c; log "end ctrl-$c"
done
TI4_PY=$PY TI4_FEATURE_VERSION=5 THREADS=4 nice -n 5 $P $T/held_rows.py $B/eval/rows-ctrl.npz $B/data/held-deep $B/gen/H/shards /root/deploytmp/reach/nets/reach-w5f/weights.t4w:W5f $B/nets/1x-N-b/weights.t4w:1x-N-b $B/nets/1x-N-c/weights.t4w:1x-N-c > $B/eval/rows-ctrl.out 2>&1
