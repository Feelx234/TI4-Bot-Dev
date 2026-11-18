#!/bin/sh
# docs/MCTS_STRONGDATA.md: the training queue (one arm at a time, 4 threads): warm arms first (A strong-only, D control, B no-v3, C policy-strong),
# then the repeat-noise arm E, then the scratch arms F, G. Each arm resumes from its checkpoint when re-run; a finished arm is skipped.
cd "$(dirname "$0")"
for arm in ${ARMS:-A D B C E F G}; do
  echo "$(date -u +%H:%M) start $arm"
  python3 train_arm.py $arm --threads ${THREADS:-4} ${SAMPLES:+--samples $SAMPLES}
  echo "$(date -u +%H:%M) end $arm rc $?"
done
