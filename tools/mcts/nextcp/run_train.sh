#!/bin/sh
# docs/MCTS_NEXT_CHECKPOINT.md: the three arms in parallel (THREADS each, default 2), detached; pid files in nets/<arm>.pid,
# exit codes in nets/<arm>.rc. Re-run resumes from the 12-minute checkpoints; a finished arm is skipped.
cd "$(dirname "$0")"
O=/root/deploytmp/nextcp-target; mkdir -p $O/nets
for arm in ${ARMS:-strong-weighted-with-v3-pool strong-weighted-v5-only continued-training-control}; do
  ( python3 train_arm.py $arm --threads ${THREADS:-2}; echo $? > $O/nets/$arm.rc ) > $O/nets/$arm.run.out 2>&1 &
  echo $! > $O/nets/$arm.pid
done
