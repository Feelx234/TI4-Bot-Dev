#!/bin/bash
# The reanalyse training experiment (docs/MCTS_REANALYSE.md): arm A (original targets) and arm B (W5f 256/64 relabel) of the same 861 v5 games,
# warm from W5f, 400,000 samples each, then the held-out tables against the 4-search reference targets and one 960-seed bench per arm. 3 cores.
T=$(dirname "$(readlink -f "$0")"); R=/root/deploytmp/reanalyse; P=/root/mcts-venv/bin/python
export PYTHONDONTWRITEBYTECODE=1
bash $T/train_arm.sh armA $R/data/t1000-A 400000
bash $T/train_arm.sh armB $R/data/t1000-B 400000
TI4_FEATURE_VERSION=5 THREADS=3 nice -n 10 $P $T/held_eval.py $R/eval-arms.json $R/data/held-deep $R/data/held-orig \
  /root/deploytmp/reach/nets/reach-w5f/weights.t4w:W5f $R/nets/armA/weights.t4w:armA $R/nets/armB/weights.t4w:armB > $R/eval-arms.out 2>&1
nice -n 10 $P $T/bench_arm.py armA $R/nets/armA/weights.t4w 3 > $R/bench-armA.out 2>&1
nice -n 10 $P $T/bench_arm.py armB $R/nets/armB/weights.t4w 3 > $R/bench-armB.out 2>&1
touch $R/experiment.done
