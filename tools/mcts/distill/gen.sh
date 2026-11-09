#!/bin/bash
# gen.sh TAG FIRST GAMES WORKERS MAXSECS : distillation generation (lane distill-1)
tag=$1; first=$2; games=$3; workers=$4; maxsecs=$5
NET=/root/deploytmp/mcts-selfplay/loop3-mean/gen2/net/weights.t4w
OUT=/root/deploytmp/mcts-data/distill/gen-$tag
mkdir -p $OUT
cat > $OUT/manifest.json <<E
{"tag":"$tag","net":"$NET","rule_bot_version":7,"sims":"256/64","m":8,"gumbel":1.0,"full_fraction":0.25,"half_kinds":true,
 "rule3":0.5,"mix":0.0,"table_mix":"50% one net seat vs 3 rule bots (recorded seat drawn by seed); 50% 4-net self-play (all 4 seats recorded)",
 "first_seed":$first,"games_max":$games,"workers":$workers,"max_secs":$maxsecs,"lambda":0.95,"per_shard":20,
 "binary":"mcts_selfplay from branch core-mcts-distill-1 (--rule3, --m), built -C target-cpu=x86-64-v3","started":"$(TZ=Europe/Berlin date -Iseconds)"}
E
exec nice -n 5 /root/deploytmp/distill/bin/mcts_selfplay --net $NET --gen 0 --games $games --first $first --out $OUT --workers $workers \
  --sims 256/64 --m 8 --full 0.25 --gumbel 1 --mix 0 --rule3 0.5 --bot-version 7 --per-shard 20 --max-secs $maxsecs --seed $first 2> $OUT/gen.log
