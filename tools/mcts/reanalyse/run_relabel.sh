#!/bin/bash
# The reanalyse experiment's relabelling (docs/MCTS_REANALYSE.md): v5 games (rules 36, 13 kinds, ck9 teacher), W5f at 256/64, all 13 kinds, 3 workers:
# a pilot of 100 training games, 100 held-out games with 4 searches averaged per row (the reference targets), then the rest of the 1,000 training games.
# Seed lists: /root/deploytmp/reanalyse/{train100,train1000,held100}.seeds (train: seed % 20 != 19, random 1,000 of the logged v5 games).
R=/root/deploytmp/reanalyse; BIN=/root/deploytmp/reanalyse-target/release/mcts_reanalyse; W=/root/deploytmp/reach/nets/reach-w5f/weights.t4w
SPEC="mcts:net=$W,sims=256/64,m=8,gumbel=1,full=1,lead=product,waste=both,wpen=0.02,wmove=1,hgate=1,reach=1"
mkdir -p $R/relabel
run() { TI4_REACH_CACHE=1 TI4_MCTS_CARD_SET=te nice -n 10 $BIN --answers /root/deploytmp/diversity/v5/answers.jsonl --shards /root/deploytmp/diversity/v5/shards --kinds all --workers 3 --bot-version 7 --no-support-trade --tables /root/deploytmp/diversity/v5/tables.jsonl --spec "$SPEC" "$@"; }
run --seeds $R/train100.seeds --out $R/relabel/train --stats $R/relabel/train.jsonl > $R/relabel/train100.out 2> $R/relabel/train100.log
touch $R/relabel/train100.done
run --seeds $R/held100.seeds --out $R/relabel/held4 --stats $R/relabel/held4.jsonl --repeats 4 > $R/relabel/held4.out 2> $R/relabel/held4.log
touch $R/relabel/held4.done
run --seeds $R/train1000.seeds --out $R/relabel/train --stats $R/relabel/train.jsonl > $R/relabel/train1000.out 2> $R/relabel/train1000.log
touch $R/relabel/train1000.done
