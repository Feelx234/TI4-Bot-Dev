#!/bin/bash
# verify that --record does not change play
cd /root/deploytmp/distill
python3 mk_test.py
rm -rf t_plain.jsonl t_rec.jsonl t_shards
bin/mcts_tables --tables t_test.jsonl --out t_plain.jsonl --workers 3 --bot-version 7 2>/dev/null
bin/mcts_tables --tables t_test.jsonl --out t_rec.jsonl --workers 3 --bot-version 7 --record /root/deploytmp/distill/t_shards 2>/dev/null
python3 cmp.py
ls t_shards
