#!/usr/bin/env python3
"""4-player benches of the net seat against rule bots (place rotating): solo4_report.py BASE.jsonl RESULTS.jsonl [...]: win share (SE), mean VP, the clock of
the game's end, the clock of the seat's own win, and the paired win difference to BASE on the same seeds."""
import json, sys, statistics as st

def load(p):
    return {json.loads(l)["seed"]: json.loads(l) for l in open(p) if l.strip() and not json.loads(l).get("error")}

base = load(sys.argv[1])
for path in sys.argv[1:]:
    d = load(path)
    z = [g["z"][g["place"]] for g in d.values()]
    vp = [g["vp"][g["place"]] for g in d.values()]
    tend = [g["win"]["t"] if g.get("win") and g["finished"] else 12 for g in d.values()]
    tw = [g["win"]["t"] for g in d.values() if g.get("win") and g["win"]["seat"] == g["place"]]
    common = [s for s in d if s in base]
    dz = [d[s]["z"][d[s]["place"]] - base[s]["z"][base[s]["place"]] for s in common]
    k = len(z); p = sum(z) / k
    print(f"{path}: n {k}, win share {p:.3f} (SE {(p*(1-p)/k)**.5:.3f}), mean VP {st.mean(vp):.2f}, game end clock {st.mean(tend):.2f}, own win clock {st.mean(tw):.2f} (n {len(tw)}), paired win diff {st.mean(dz):+.3f} (SE {st.stdev(dz)/len(dz)**.5 if len(dz)>1 else 0:.3f})")
