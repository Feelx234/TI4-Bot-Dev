#!/usr/bin/env python3
"""Two actual seats vs two dummies: solo2_report.py TWO.jsonl [SOLO_A.jsonl SOLO_B.jsonl]  (seats = the non-dummy seats of each line).
Reports the clock of the game's end (the first win), who wins, the other seat's VP at the end, and, given the two seats' SOLO runs on the same seeds
(SOLO_A: the actual seat at place p alone, SOLO_B: at place p+2 alone; lines matched by seed), the independence check: the empirical time to the first
win against min(T_A, T_B) of the solo marginals paired by seed (the two seats' solo times on the same seed) and against the independent-survival prediction
1 - (1 - F_A(t))(1 - F_B(t)) from the solo marginals."""
import json, sys, statistics as st

CAP = 12.0

def rows(path):
    return {json.loads(l)["seed"]: json.loads(l) for l in open(path) if l.strip()}

def solo_t(g):
    w = g.get("win")
    return w["t"] if g.get("finished") and w else CAP

if __name__ == "__main__":
    two = rows(sys.argv[1])
    ok = [g for g in two.values() if not g.get("error")]
    ts, first, second_vp, margin = [], 0, [], []
    for g in ok:
        actual = [i for i, s in enumerate(g["seats"]) if not s.startswith("dummy")]
        w = g.get("win")
        t = w["t"] if g.get("finished") and w else CAP
        ts.append(t)
        if w and w["seat"] == actual[0]: first += 1
        other = [g["vp"][i] for i in actual if not (w and i == w["seat"])]
        second_vp += other
    n = len(ts)
    qs = sorted(ts)
    print(f"{n} games, errors {len(two) - n}: time of the first win mean {st.mean(ts):.3f} (SE {st.stdev(ts)/n**.5:.3f}), quartiles {qs[n//4]:.2f}/{qs[n//2]:.2f}/{qs[3*n//4]:.2f}, by 6.0/6.5/7.0 {sum(t<=6.0 for t in ts)/n:.2f}/{sum(t<=6.5 for t in ts)/n:.2f}/{sum(t<=7.0 for t in ts)/n:.2f}")
    print(f"first actual seat (lower place) wins {first/n:.2f}; the losing actual seat ends with {st.mean(second_vp):.2f} VP on average")
    if len(sys.argv) >= 4:
        A, B = rows(sys.argv[2]), rows(sys.argv[3])
        seeds = [s for s in two if s in A and s in B and not two[s].get("error")]
        mins = [min(solo_t(A[s]), solo_t(B[s])) for s in seeds]
        emp = [two[s]["win"]["t"] if two[s].get("win") else CAP for s in seeds]
        ta, tb = sorted(solo_t(A[s]) for s in seeds), sorted(solo_t(B[s]) for s in seeds)
        F = lambda xs, t: sum(x <= t for x in xs) / len(xs)
        print(f"independence check on {len(seeds)} seeds: two-seat first win {st.mean(emp):.3f}; min of the two solo times on the same seed {st.mean(mins):.3f}")
        grid = [5.0, 5.5, 6.0, 6.5, 7.0, 7.5]
        print("P(game over by t): two-seat empirical / independent-survival prediction from the solo marginals / paired min")
        for t in grid:
            pred = 1 - (1 - F(ta, t)) * (1 - F(tb, t))
            print(f"  t<={t}: {F(emp, t):.2f} / {pred:.2f} / {F(mins, t):.2f}")
