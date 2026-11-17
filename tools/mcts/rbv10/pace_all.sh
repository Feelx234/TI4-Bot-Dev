#!/usr/bin/env bash
# vp_pace replays of every finished rbv10 arm (docs/MCTS_RB_V10.md), one core at nice 10; waits for the bench sequence.
cd /root/deploytmp/rbv10 || exit 1
arms="ref-480 i2-480 i5-480 i34-480 i3-480 i4-480 i1-480 v10-960 ref-480-480"
while true; do
  left=0
  for a in $arms; do
    if [ -f "$a.done" ] && [ ! -s "$a.pace.jsonl" ]; then
      nice -n 10 bin/vp_pace --answers "$a.answers.jsonl" > "$a.pace.jsonl" 2> "$a.pace.err"
      echo "paced $a"
    fi
    [ -s "$a.pace.jsonl" ] || left=1
  done
  [ "$left" = 0 ] && exit 0
  sleep 30
done
