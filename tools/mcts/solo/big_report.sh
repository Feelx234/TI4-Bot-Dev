#!/bin/bash
# The 256/64 fallback follow-up: per block and pooled paired tables (own-seat = C5 actor-token head: bigA/bigB/bigAb/bigBb; any-leaf = RV seat-general head: rbA1/rbB1/rbA2/rbB2).
# Run in /root/deploytmp/solo/solo; the "few" column of the last block of each row is the share of root decisions with too few samples.
S=/root/TI4-Bot-Dev/.claude/worktrees/solo-1/tools/mcts/solo/solo4_sweep.py
echo "== block 1M (base big0)";  python3 $S big0.out.jsonl  own-z1.0=bigA.out.jsonl own-z0.5=bigB.out.jsonl any-z1.0=rbA1.out.jsonl any-z0.5=rbB1.out.jsonl
echo "== block 2M (base big0b)"; python3 $S big0b.out.jsonl own-z1.0=bigAb.out.jsonl own-z0.5=bigBb.out.jsonl any-z1.0=rbA2.out.jsonl any-z0.5=rbB2.out.jsonl
echo "== pooled 480"; python3 $S big0.out.jsonl,big0b.out.jsonl own-z1.0=bigA.out.jsonl,bigAb.out.jsonl own-z0.5=bigB.out.jsonl,bigBb.out.jsonl any-z1.0=rbA1.out.jsonl,rbA2.out.jsonl any-z0.5=rbB1.out.jsonl,rbB2.out.jsonl
