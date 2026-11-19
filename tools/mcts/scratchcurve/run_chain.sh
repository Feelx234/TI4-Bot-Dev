#!/bin/sh
# docs/MCTS_SCRATCH_LEARNING_CURVE.md: the three arms in sequence on ONE thread (25 %, 50 %, 100 %), each followed by its held eval
# (strongdata held_eval.py: ref4 / strong / mixed, 1 thread) into held.json; after the 100 % arm the prior-only bench (sims=1/1, 480 seeds
# 1,000,000+, 1 worker, the next-checkpoint binary and flags) of it and of F (same binary, for a paired comparison with W5f's stored file).
# Detached; pid in chain.pid, progress in chain.out. SAMPLES_SCALE (default 1) scales every arm's samples (16M x share x scale).
cd "$(dirname "$0")"
O=/root/deploytmp/scratchcurve-target; echo $$ > $O/chain.pid
PY=/root/mcts-venv/bin/python; NB=../nextcp/bench.py
log() { echo "$(date -u '+%m-%d %H:%M') $*" >> $O/chain.out; }
for arm in ${ARMS-scratch-strong-25pct scratch-strong-50pct scratch-strong-100pct}; do
  case $arm in *25pct) s=4000000;; *50pct) s=8000000;; *) s=16000000;; esac
  s=$(python3 -c "print(int($s * ${SAMPLES_SCALE:-1}))")
  log "train $arm samples $s"; python3 train_arm.py $arm --samples $s --threads 1 >> $O/nets/$arm.run.out 2>&1; rc=$?
  echo $rc > $O/nets/$arm.rc; log "train $arm rc $rc"
  [ -f $O/nets/$arm/weights.t4w ] || continue
  log "held $arm"; nice -n 5 $PY ../strongdata/held_eval.py $O/held.json $arm=$O/nets/$arm/weights.t4w --threads 1 >> $O/held.out 2>&1
  log "held $arm done rc $?"
done
A=$O/nets/scratch-strong-100pct/weights.t4w
if [ -z "$NO_BENCH" ] && [ -f $A ]; then
  # the next-checkpoint binary was removed by then: a fresh -j 1 build of this branch (build/), so W5f is re-benched on it for the pairing
  export BENCH_ROOT=$O BENCH_BIN=$O/build/release/mcts_tables
  for x in W5f=/root/deploytmp/reach/nets/reach-w5f/weights.t4w scratch-strong-100pct=$A scratch-F-strongdata=/root/deploytmp/strongdata-target/nets/F/weights.t4w; do
    log "prior ${x%%=*}"; python3 $NB ${x%%=*} ${x#*=} prior 1m 480 --workers 1
  done
fi
log "chain done"
