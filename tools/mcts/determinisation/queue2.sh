#!/bin/bash
# queue2.sh: completes the 2^3 factorial (the pairs determinisation+chance and determinisation+Gumbel) after queue.sh has finished.
T=$(dirname "$(readlink -f "$0")"); A=$T/run_arm.sh
until grep -q "queue done" /root/deploytmp/determinisation-noise/queue.log; do sleep 30; done
for b in 256 1024; do
  for r in 1 2 3 4; do
    $A determinisation-and-chance-varied $b $r $r 0 $r
    $A determinisation-and-gumbel-varied $b $r $r $r 0
  done
done
echo "$(TZ=Europe/Berlin date +%m-%d\ %H:%M) queue2 done" >> /root/deploytmp/determinisation-noise/queue.log
