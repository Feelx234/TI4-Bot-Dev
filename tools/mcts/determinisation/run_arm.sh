#!/bin/bash
# run_arm.sh ARM BUDGET REPEAT DET GUMBEL CHANCE ORACLE : one mcts_reanalyse pass over the 960 held rows of the budget study
# (docs/MCTS_DETERMINISATION_NOISE.md). Output /root/deploytmp/determinisation-noise/ra/<arm>/b<BUDGET>-r<REPEAT>. Resumable (skips finished runs).
# The three salts select the determinisation / Gumbel / chance stream independently (TI4_NOISE_SPLIT, agent.rs); ORACLE=1 searches the true hidden state.
set -u
ARM=$1; b=$2; R=$3; DET=$4; GUM=$5; CH=$6; OR=${7:-0}
B=/root/deploytmp/budget-targets; D=/root/deploytmp/determinisation-noise; W=/root/deploytmp/reach/nets/reach-w5f/weights.t4w
f=$((b / 4)); [ $f -lt 1 ] && f=1
OUT=$D/ra/$ARM/b$b-r$R
[ -f $OUT.done ] && exit 0
mkdir -p $D/ra/$ARM
spec="mcts:net=$W,sims=$b/$f,m=8,gumbel=1,full=1,lead=product,waste=both,wpen=0.02,wmove=1,hgate=1,reach=1"
TI4_NOISE_SPLIT=1 TI4_SALT_DET=$DET TI4_SALT_GUMBEL=$GUM TI4_SALT_CHANCE=$CH TI4_ORACLE=$OR TI4_MAX_NODES=${TI4_MAX_NODES:-2048} TI4_REACH_CACHE=1 TI4_MCTS_CARD_SET=te \
  nice -n 10 $D/mcts_reanalyse --answers $B/gen/H/answers.jsonl --shards $B/gen/H/shards --kinds all --workers ${WORKERS:-4} --bot-version 10 \
  --no-support-trade --tables $B/tab/H.jsonl --spec "$spec" --rows $B/tab/rows.txt --repeats 1 --salt 0 --out $OUT > $OUT.out 2> $OUT.log && touch $OUT.done
