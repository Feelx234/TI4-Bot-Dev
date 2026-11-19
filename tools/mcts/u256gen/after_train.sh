#!/bin/bash
# docs/MCTS_U256GEN.md: waits for both arm nets, then runs the two S2 benches (3 workers each, 6 cores total); hourly line in progress.txt.
U=/root/deploytmp/u256gen; T=$(dirname "$0")
line() { echo "$(date -u '+%Y-%m-%d %H:%M UTC') $1, free $(df -BG --output=avail /root | tail -n 1 | tr -d ' ')" >> $U/progress.txt; }
last=$(date +%s)
until [ -s $U/nets/U/weights.t4w ] && [ -s $U/nets/C/weights.t4w ] && [ -s $U/nets/U/train.json ] && [ -s $U/nets/C/train.json ]; do
  sleep 60
  if [ $(( $(date +%s) - last )) -ge 3600 ]; then line "stage T: U $(tail -n 1 $U/nets/U.log | cut -c1-40) | C $(tail -n 1 $U/nets/C.log | cut -c1-40)"; last=$(date +%s); fi
done
line "stage T done; stage B: benches U and C started (3 workers each)"
python3 $T/bench_u256.py U --workers 3 & python3 $T/bench_u256.py C --workers 3 &
last=$(date +%s)
while pgrep -f "bench/b960-[UC]-S2.tables" > /dev/null; do
  sleep 60
  if [ $(( $(date +%s) - last )) -ge 3600 ]; then line "stage B: U $(wc -l < $U/bench/b960-U-S2.jsonl)/960, C $(wc -l < $U/bench/b960-C-S2.jsonl)/960"; last=$(date +%s); fi
done
wait
python3 $T/bench_u256.py --report > $U/bench/report.txt 2>&1
line "stage B done: $(head -1 $U/bench/report.txt)"
touch $U/BENCH_DONE
