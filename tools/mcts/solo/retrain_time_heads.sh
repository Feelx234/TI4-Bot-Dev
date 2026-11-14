#!/bin/bash
# Retrain the 4-player time + milestone heads on a new checkpoint trunk in one command (frozen trunk, relabelled diversity games, no replay).
#   retrain_time_heads.sh CKPT_WEIGHTS.t4w OUT_DIR [GEN_DIR ...]      (GEN_DIRs default: every /root/deploytmp/diversity/gen* with results.jsonl and shards/)
# Writes OUT_DIR/weights.t4w (the checkpoint's net + heads t1/t2 and m1/m2; use it in a seat as mcts:net=OUT_DIR/weights.t4w,...,time=neg,tw=0.0,fb=10,fbz=Z),
# OUT_DIR/report.json (held calibration per relative seat: main hazard, milestone levels). About 65 min on 3 threads for 1.3M records and 4 seats (feature extraction ~35 min dominates;
# the features are cached in OUT_DIR/cache.pt, so a rerun with other epochs/lr is fast).
set -e
CK=${1:?checkpoint weights.t4w}; OUT=${2:?output dir}; shift 2
DIRS=${@:-$(ls -d /root/deploytmp/diversity/gen* | while read d; do { [ -f $d/results.jsonl ] && [ -d $d/shards ] && echo $d; } || true; done)}
SH=""; RS=""
for d in $DIRS; do SH="$SH $d/shards"; RS="$RS $d/results.jsonl"; done
T=$(cd "$(dirname "$0")/.." && pwd)
mkdir -p "$OUT"
cd "$T"
# ALL_SEATS=1 (default): the seat-general head (rivals' readings too, needed for the any-leaf fallback `fb=10` and fbopp); ALL_SEATS=0: actor-only heads
if [ "${ALL_SEATS:-1}" = 1 ]; then
  OMP_NUM_THREADS=${THREADS:-3} nice /root/mcts-venv/bin/python -m ti4mcts.time_train4_all --shards $SH --results $RS --init "$CK" --out "$OUT" --epochs ${EPOCHS:-10} --cache "$OUT/cache.pt"
else
  OMP_NUM_THREADS=${THREADS:-3} nice /root/mcts-venv/bin/python -m ti4mcts.time_train4 --source relab --shards $SH --results $RS --init "$CK" --out "$OUT" --epochs ${EPOCHS:-15} --cache "$OUT/cache.pt" --fixtures
fi
echo "heads: $OUT/weights.t4w"
