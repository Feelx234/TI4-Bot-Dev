#!/bin/bash
# bench.sh ARM "SEAT-SPEC" [N=240] [BIN]: the b960 seeds 0..N-1 (place (i/24)%4, 3 rule bots v7 leadership_multi, te, no Support trades) on cores 10,11
# (2 workers); results /root/deploytmp/speed-c/bench/ARM.jsonl, CPU (user+sys of the whole run) in ARM.cpu. SPEC may use {NET} (ck9).
D=/root/deploytmp/speed-c/bench; T=$(dirname "$0")
ARM=$1 SPEC=$2 N=${3:-240} BIN=${4:-/root/deploytmp/speed-c/bin_c2}
[ -f $D/$ARM.done ] && exit 0
python3 $T/make_tables.py $D/tables-$ARM.jsonl "$SPEC" $N 0 $ARM
TI4_MCTS_CARD_SET=te TI4_MCTS_SPEED=1 /usr/bin/time -f "%U %S %e" -o $D/$ARM.time nice -n 5 taskset -c 10,11 $BIN --tables $D/tables-$ARM.jsonl --out $D/$ARM.jsonl --workers 2 --bot-version 7 --no-support-trade --rule-leadership-multi 2> $D/$ARM.log
awk -v n=$N '{printf "%.2f\n", ($1+$2)/n}' $D/$ARM.time > $D/$ARM.cpu
touch $D/$ARM.done
