#!/bin/bash
# queue.sh: the whole study, in priority order (each run resumable). Run: nohup bash tools/mcts/determinisation/queue.sh &
T=$(dirname "$(readlink -f "$0")"); A=$T/run_arm.sh
d() { echo "$(TZ=Europe/Berlin date +%m-%d\ %H:%M) $*" >> /root/deploytmp/determinisation-noise/queue.log; }
factorial() { # BUDGET NREP_VARIED
  local b=$1 n=$2 r
  d "factorial $b start"
  for r in 0 1; do $A identical-repeat-control $b $r 0 0 0; done
  for r in $(seq 1 $n); do
    $A determinisation-only-varied $b $r $r 0 0
    $A chance-rng-only-varied $b $r 0 0 $r
    $A gumbel-only-varied $b $r 0 $r 0
    $A all-three-varied $b $r $r $r $r
    $A oracle-hidden-state-all-else-varied $b $r 0 $r $r 1
  done
  for r in 0 1; do $A oracle-identical-repeat-control $b $r 0 0 0 1; done
  for r in $(seq 1 $n); do
    $A oracle-chance-only-varied $b $r 0 0 $r 1
    $A oracle-gumbel-only-varied $b $r 0 $r 0 1
  done
  d "factorial $b done"
}
factorial 256 4
factorial 1024 4
# K-averaging study: more all-varied and oracle repeats at 256/64, and the equal-total-sims budgets 128/32 and 512/128
for r in $(seq 5 16); do $A all-three-varied 256 $r $r $r $r; done
for r in $(seq 5 8); do $A oracle-hidden-state-all-else-varied 256 $r 0 $r $r 1; done
for r in $(seq 1 8); do $A all-three-varied 128 $r $r $r $r; $A oracle-hidden-state-all-else-varied 128 $r 0 $r $r 1; done
for r in $(seq 1 4); do $A all-three-varied 512 $r $r $r $r; done
for r in $(seq 5 8); do $A all-three-varied 1024 $r $r $r $r; $A oracle-hidden-state-all-else-varied 1024 $r 0 $r $r 1; done
for r in $(seq 5 8); do $A determinisation-only-varied 256 $r $r 0 0; done
d "queue done"
