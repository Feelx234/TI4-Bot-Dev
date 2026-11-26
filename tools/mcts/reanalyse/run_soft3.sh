#!/bin/bash
# Reanalyse round 3 (docs/MCTS_REANALYSE3.md): averaged soft targets on split rows. The rows of ROWS (seed decision; selected by W5f prior
# margin <= .2 and original target != round-1 W5f relabel argmax) of the 861 round-1 training games are searched 3 times with fresh salts
# (W5f 256/64, the round-1 spec), soft_merge keeps the averaged target where the 3 searches split (margin <= .4), then reshard -> arm B3,
# train as round 1 (train_arm.sh recipe), held-out eval with W5f / arm A (round 1, original targets) / B (round 1) / B3. 5 cores, nice 10.
set -e
T=$(dirname "$(readlink -f "$0")"); R=/root/deploytmp/reanalyse; R3=/root/deploytmp/reanalyse3; P=/root/mcts-venv/bin/python
BIN=/root/deploytmp/reanalyse3-target/release/mcts_reanalyse; W=/root/deploytmp/reach/nets/reach-w5f/weights.t4w
SPEC="mcts:net=$W,sims=256/64,m=8,gumbel=1,full=1,lead=product,waste=both,wpen=0.02,wmove=1,hgate=1,reach=1"
export PYTHONDONTWRITEBYTECODE=1
if [ ! -f $R3/relabel.done ]; then
  TI4_REACH_CACHE=1 TI4_MCTS_CARD_SET=te nice -n 10 $BIN --answers /root/deploytmp/diversity/v5/answers.jsonl --shards /root/deploytmp/diversity/v5/shards \
    --kinds all --workers 5 --bot-version 7 --no-support-trade --tables /root/deploytmp/diversity/v5/tables.jsonl --spec "$SPEC" \
    --seeds $R/t1000.ok.seeds --rows $R3/rows-p02d.txt --repeats 3 --salt 1000 --out $R3/relabel --stats $R3/relabel.jsonl > $R3/relabel.out 2> $R3/relabel.log
  $P $T/soft_merge.py $R3/relabel /root/deploytmp/diversity/v5/shards 0.4 > $R3/merge.out
  touch $R3/relabel.done
fi
[ -d $R3/data/t1000-B3 ] || TI4_PY=$R/py $P $T/reshard_rl.py --src $R3/relabel --seeds $R/t1000.ok.seeds --out $R3/data/t1000-B3 > $R3/reshard.out
NETS=$R3/nets bash $T/train_arm.sh armB3 $R3/data/t1000-B3 400000
TI4_FEATURE_VERSION=5 THREADS=5 nice -n 10 $P $T/held_eval.py $R3/eval-arms.json $R/data/held-deep $R/data/held-orig \
  $W:W5f $R/nets/armA/weights.t4w:armA $R/nets/armB/weights.t4w:armB $R3/nets/armB3/weights.t4w:armB3 > $R3/eval-arms.out 2>&1
touch $R3/train.done
