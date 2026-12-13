#!/bin/bash
# setup_kind_attribution.sh: where does the search-vs-prior-only gap (arm search-256-vs-prior-only-leader, 81.0 %) come from (lead 2026-11-28 ~23:40).
# Candidate = the generator seat key with base sims=1/1 (prior-only everywhere) plus kb=<kinds>@256/64 (kb can raise above the base; Move /
# Closing keep their half budget: budget_at halves kb budgets too). Baseline = leader prior-only (sims=1/1, gumbel=0, no waste) as in arm 2.
# Control arm generator-key-no-search-vs-prior-only: the generator key at sims=1/1 with no kb = the non-search part of the generator seat
# (waste filter / penalty, Gumbel-sampled root at 1 simulation, product chooser) against the plain prior-only seat.
# 480 h2h games each, knob binary, no recording, no rule-bot part.
set -eu
T=$(dirname $(readlink -f $0)); M="python3 $T/mk_tables.py"
L=scratch-20261125; KB=/root/deploytmp/generation-improvement/bin/mcts_tables
MINOR=secondary+score+imperial+peace+agent_planet+agent_infantry+research+construct+target+window+legendary_use+jolnar_hero
arm() { # name extra first
  $M --arm $1 --candidate "gen@1/1:$L${2:++$2}" --baseline prior:$L --seeds $3 480 --mode h2h --bin $KB --record off
}
[ "${FIRST_SET:-}" = 1 ] && {
arm search-only-draft-vs-prior-only                      kb=draft@256/64            8030000
arm search-only-menu-activate-vs-prior-only              kb=menu+activate@256/64    8031000
arm search-only-move-closing-vs-prior-only               kb=move+closing@256/64     8032000
arm search-only-secondary-and-minor-kinds-vs-prior-only  kb=$MINOR@256/64           8033000
arm generator-key-no-search-vs-prior-only                ""                         8034000
}

# 2026-11-29 01:05: the control above gave 11.2 % (the generator key at 1 simulation is far WEAKER than the plain prior: with gumbel=1 the
# 1-sim root plays a Gumbel sample of the prior), so the gumbel=1 kind arms would mostly measure the rescue from that handicap. search-only-draft
# was stopped at 81 games (seeds 8,030,000-8,030,080 burned); the arms on 8,031,000-8,033,479 were never played. Redo with gumbel=0 (unsearched
# kinds then play the prior argmax as the baseline does; searched kinds play the argmax of the improved policy instead of a sample), plus a
# gumbel=0 control and a gumbel=0 all-kinds reference. (`gumbel=0` is appended after the generator key's gumbel=1; the last value wins.)
arm0() { $M --arm $1 --candidate "gen@${4:-1/1}:$L+gumbel=0${2:+,$2}" --baseline prior:$L --seeds $3 480 --mode h2h --bin $KB --record off; }
arm0 search-only-draft-gumbel0-vs-prior-only                      kb=draft@256/64            8035000
arm0 search-only-menu-activate-gumbel0-vs-prior-only              kb=menu+activate@256/64    8036000
arm0 search-only-move-closing-gumbel0-vs-prior-only               kb=move+closing@256/64     8037000
arm0 search-only-secondary-and-minor-kinds-gumbel0-vs-prior-only  kb=$MINOR@256/64           8038000
arm0 generator-key-gumbel0-no-search-vs-prior-only                ""                         8039000
arm0 search-all-kinds-gumbel0-vs-prior-only                       ""                         8040000 256/64
