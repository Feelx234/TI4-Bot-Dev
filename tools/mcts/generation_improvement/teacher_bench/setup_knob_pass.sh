#!/bin/bash
# setup_knob_pass.sh: the revised queue of 2026-11-28 ~22:15 Berlin (lead): knob arms on the knob binary (both sides), h2h 960 + 24-game timing,
# no recording, no rule-bot part. Leader fixed by name (scratch-20261125); ensemble members = the next two league nets by rating `strength`
# besides the leader at netpool-status 2026-11-28 22:07: warm-start-20261128-0600, warm-start-20261127-1200.
set -eu
T=$(dirname $(readlink -f $0)); M="python3 $T/mk_tables.py"
L=scratch-20261125; KB=/root/deploytmp/generation-improvement/bin/mcts_tables; N=/root/deploytmp/diversity/nets
E1=$N/warm-start-20261128-0600/weights.t4w; E2=$N/warm-start-20261127-1200/weights.t4w
arm() { # name recipe candidate-extra h2h-first timing-first [games]
  $M --arm $1 --candidate "$2:$L+$3" --baseline gen:$L --seeds $4 ${6:-960} --mode h2h --bin $KB --record off
  $M --arm $1 --candidate "$2:$L+$3" --baseline gen:$L --seeds $5 24 --mode timing --bin $KB --record off
}
arm search-cscale-0p1-vs-standard            gen          cscale=0.1        8012000 8010500
arm k-averaged-2x128-equal-cost-vs-standard  gen          kavg=2            8013000 8010600
arm k-averaged-4x64-equal-cost-vs-standard   gen          kavg=4            8014000 8010700
arm search-qnorm-floor-0p05-vs-standard      gen          qnorm=floor0.05   8015000 8010800
arm search-cscale-0p3-vs-standard            gen          cscale=0.3        8016000 8010900
arm net-ensemble-3-vs-standard               gen          "ens=$E1+$E2"     8017000 8019000
arm sims-1024-nodes-8192-vs-256              gen@1024/256 nodes=8192        8018000 8019100 480
exit 0  # the arm below was added later; run its line by hand (re-running the arms above would undo the 480 cuts)
# 2026-11-29 01:15 (lead): how much strength does the generator's Gumbel-SAMPLED final pick give away? No seat key separates the final pick from
# the search's Gumbel draw (search.rs run: one g vector ranks the top-m candidates AND the final root_scores; `kpick=argmax` exists only with kavg),
# so the candidate is gumbel=0: argmax final pick AND top-m candidates by logits only (no Gumbel exploration of the candidate set). Equal cost.
$M --arm search-argmax-play-vs-gumbel-sampled-play --candidate "gen:$L+gumbel=0" --baseline gen:$L --seeds 8041000 480 --mode h2h --bin $KB --record off
