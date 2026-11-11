#!/bin/bash
# pipeline_gen.sh: re-encode the distillation data in feature version 3 by REPLAYING the games (same seeds, same teacher, same search flags,
# so every search, answer and target is the stored one; only the recorder's encoding differs). One game per shard directory (per-game
# shards; reshard.py groups them). Stages skip when their output exists. Log: /root/deploytmp/features-v3/pipeline_gen.log
#   v7   : mcts_dataset --bot-version 7 --first 310000 --games 12000 (rule bot imitation data)
#   gen-a: mcts_selfplay start net, 256/64, seeds 5,000,000 .. 5,002,999 (as tools/mcts/distill/gen.sh a)
#   gen-b: mcts_selfplay --mode round, teacher net-d1, seeds 6,000,000 .. 6,001,499 (the first half of the original 3,000 games)
D=/root/deploytmp/features-v3
B=$D/bin
O=$D/data
START=/root/deploytmp/mcts-selfplay/loop3-mean/gen2/net/weights.t4w
D1=/root/deploytmp/mcts-data/distill/net-d1/weights.t4w
W=${WORKERS:-8}
export MCTS_RECORD_FEATURES=3
log() { echo "[$(TZ=Europe/Berlin date +%m-%d\ %H:%M:%S)] $*" >> $D/pipeline_gen.log; }
mkdir -p $O
if [ ! -f $O/v7.done ]; then
  log "v7 start"
  nice -n 5 $B/mcts_dataset --out $O/v7 --games 12000 --first 310000 --workers $W --per-shard 1 --bot-version 7 2> $O/v7.log
  touch $O/v7.done; log "v7 done"
fi
if [ ! -f $O/gen-a.done ]; then
  log "gen-a start"
  nice -n 5 $B/mcts_selfplay --net $START --gen 0 --games 3000 --first 5000000 --out $O/gen-a --workers $W \
    --sims 256/64 --m 8 --full 0.25 --gumbel 1 --mix 0 --rule3 0.5 --bot-version 7 --per-shard 1 --seed 5000000 2> $O/gen-a.log > $O/gen-a.out
  touch $O/gen-a.done; log "gen-a done"
fi
if [ ! -f $O/gen-b.done ]; then
  log "gen-b start"
  nice -n 5 $B/mcts_selfplay --net $D1 --gen 1 --games ${GENB_GAMES:-1500} --first 6000000 --out $O/gen-b --workers $W \
    --sims 256/64 --m 8 --mode round --full 0.25 --gumbel 1 --mix 0 --rule3 0.5 --bot-version 7 --per-shard 1 --seed 6000000 2> $O/gen-b.log > $O/gen-b.out
  touch $O/gen-b.done; log "gen-b done"
fi
log "pipeline_gen: all done"
