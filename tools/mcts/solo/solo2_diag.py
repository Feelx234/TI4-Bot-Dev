#!/usr/bin/env python3
"""Why do two actual seats slow each other: solo2_diag.py TWO_TRACE.jsonl SOLO_TRACE.jsonl (mcts_tables --trace-play results of the same seeds).
Per actual seat and round: own actions, tactical actions, planets controlled, VP, combat questions answered, tactical tokens at the round start, the
strategy cards held (shares), and who holds Imperial/Warfare. Compared seat by seat: the first actual seat of the two-seat games against the same seat alone."""
import json, sys, statistics as st
from collections import defaultdict, Counter
N = {1: "Lead", 2: "Dipl", 3: "Poli", 4: "Cons", 5: "Trad", 6: "Warf", 7: "Tech", 8: "Impe"}

def games(p):
    for l in open(p):
        g = json.loads(l)
        if g.get("trace") and not g.get("error"): yield g

def actual(g): return [i for i, s in enumerate(g["seats"]) if not s.startswith("dummy")]

def stats(path, seats_of):
    acc = defaultdict(lambda: defaultdict(list)); cards = Counter(); n = 0; cq = defaultdict(list)
    for g in games(path):
        seats = seats_of(g)
        n += len(seats)
        per = defaultdict(lambda: defaultdict(int))
        for e in g["trace"]:
            if e["k"] == "round_end":
                r = min(e["r"], 6)
                for s in seats:
                    acc["acts"][r].append(e["acts"][s]); acc["vp"][r].append(e["vp"][s]); acc["planets"][r].append(e["planets"][s])
                    acc["cq"][r].append(per[(e["r"], s)]["cq"])
            elif e["k"] == "cq": per[(e["r"], e["s"])]["cq"] += 1
            elif e["k"] == "round_start":
                for s in seats: acc["tac_tokens"][min(e["r"], 6)].append(e["tk"][s][0])
            elif e["k"] == "draft" and e["s"] in seats: cards[e["c"]] += 1
            elif e["k"] == "menu" and e["s"] in seats and e["a"] == "T": acc["tact"][min(e["r"], 6)].append(1)
    return acc, cards, n

if __name__ == "__main__":
    two_acc, two_cards, n2 = stats(sys.argv[1], actual)
    sol_acc, sol_cards, n1 = stats(sys.argv[2], lambda g: [g["place"]])
    # solo seat = first actual seat of the two-seat game: same place
    first_acc, first_cards, nf = stats(sys.argv[1], lambda g: [g["place"]])
    print(f"seat-games: two-seat {n2} (first seat only {nf}), solo {n1}")
    for key in ("vp", "planets", "acts", "cq", "tac_tokens"):
        print(f"\n{key} per round (mean): first seat in two-seat / the same seat alone / the other actual seat")
        for r in range(1, 7):
            a, b = first_acc[key].get(r, []), sol_acc[key].get(r, [])
            print(f"  r{r}: {st.mean(a) if a else float('nan'):.2f} / {st.mean(b) if b else float('nan'):.2f}")
    print("\ncards picked per seat-game (draft events of the actual seats, all rounds):")
    print("  first seat in two-seat:", {N[c]: round(first_cards[c] / nf, 2) for c in range(1, 9)})
    print("  solo:                  ", {N[c]: round(sol_cards[c] / n1, 2) for c in range(1, 9)})
