#!/usr/bin/env python3
"""Teacher head-to-head bench tables (docs/MCTS_GENERATION_TEACHER_BENCH.md).

usage: mk_tables.py --arm NAME --candidate KEY --baseline KEY --seeds FIRST N --mode h2h|rulebots|timing
                    [--bin PATH] [--env K=V ...] [--record auto|on|off] [--root DIR]

Writes ROOT/<arm>/<part>/tables.jsonl and ROOT/<arm>/arm.json (binary, env, record flag, seat keys, seeds) for run_arm.sh.
Parts:
  h2h       one game per seed: candidate at places p, p+2, baseline at the other two; p = (i + i // 24) % 2 with i = seed - FIRST. The game
            deals factions as permutation seed % 24 whose parity alternates with the seed, so over every 48 seeds each deal is played with
            both place pairs (places and factions balanced; plain i % 2 confounds them).
  rulebots  part rb-cand: candidate at place ((seed-FIRST)//24) % 4 vs three `rule` seats (rule bot v10, --rule-leadership-multi as the
            scheduled bench); part rb-base: the baseline at the same place on the SAME seeds (paired by seed).
  timing    parts time-cand / time-base: all four seats candidate resp. baseline on the same seeds (cost per seat; never recorded).

Seat KEY: a full seat spec (`mcts:net=...` or `rule`), or a shortcut `<recipe>:<net>[+<extra keys>]`:
  recipe  gen       = generator seat, plain:  sims=256/64,m=8,gumbel=1,full=0.25,lead=product,waste=both,wpen=0.02,wmove=1,hgate=1,reach=1
          adaptive  = gen + the even-seed adaptive suffix ,kb=menu+activate+jolnar_hero@256/64,kb=<11 minor kinds>@16/4
          prior     = prior-only seat of sched.py: sims=1/1,m=8,gumbel=0,lead=product,hgate=1,reach=1
          gen@F/f   = gen with sims=F/f instead of 256/64
  net     leader (league leader by rating `strength` in netpool-status.json, resolved NOW and frozen into the rows), w5f, a pool net name,
          or a weights path.
  extra   appended verbatim after a comma, e.g. `gen:leader+kb=draft@1024/256`, `gen:leader+kavg=4`.
Rows carry the generator's table fields (xp tally, recorded flags, sched/budget tags), source=generation-improvement-<arm>, id gi-<arm>-<seed>
(rulebots baseline part: gi-<arm>-base-<seed>; timing: gi-<arm>-time-{cand,base}-<seed>).
"""
import argparse, json, os, sys

ROOT = "/root/deploytmp/generation-improvement/teacher-bench"
NETS = "/root/deploytmp/diversity/nets"
W5F = "/root/deploytmp/reach/nets/reach-w5f/weights.t4w"
GEN_BIN = "/root/deploytmp/diversity/bin-speed/mcts_tables"
MINOR = "secondary+score+imperial+peace+agent_planet+agent_infantry+research+construct+target+window+legendary_use"
ADAPT = f",kb=menu+activate+jolnar_hero@256/64,kb={MINOR}@16/4"
GEN = "sims={s},m=8,gumbel=1,full=0.25,lead=product,waste=both,wpen=0.02,wmove=1,hgate=1,reach=1"
PRIOR = "sims=1/1,m=8,gumbel=0,lead=product,hgate=1,reach=1"


def leader():
    st = json.load(open(f"{NETS}/netpool-status.json"))
    cand = [n for n in st["nets"] if n.get("strength") is not None and n.get("groups")]
    best = max(cand, key=lambda n: n["strength"])
    return best["net"], st["at"]


def net_path(name, notes):
    if name == "leader":
        n, at = leader(); notes["leader"] = {"net": n, "status_at": at}; name = n
    if name.lower() == "w5f":
        return W5F
    if "/" in name:
        return name
    p = f"{NETS}/{name}/weights.t4w"
    assert os.path.exists(p), p
    return p


def resolve(key, notes):
    if key == "rule" or key.startswith("mcts:"):
        return key
    recipe, rest = key.split(":", 1)
    net, _, extra = rest.partition("+")
    w = net_path(net, notes)
    if recipe == "gen":
        body = GEN.format(s="256/64")
    elif recipe.startswith("gen@"):
        body = GEN.format(s=recipe[4:])
    elif recipe == "adaptive":
        body = GEN.format(s="256/64") + ADAPT
    elif recipe == "prior":
        body = PRIOR
    else:
        sys.exit(f"unknown recipe {recipe}")
    return f"mcts:net={w},{body}" + (f",{extra}" if extra else "")


def searched(spec):
    """An MCTS seat that searches (not the prior-only sims=1/1 key)."""
    return spec.startswith("mcts:") and "sims=1/1" not in spec.split(",")


def row(arm, rid, seed, place, seats, roles, part):
    mc = [s.startswith("mcts:") for s in seats]
    return {"id": rid, "seed": seed, "place": place, "seats": seats, "players": roles, "roles": roles, "mine": [i for i, r in enumerate(roles) if r == "cand"],
            "xp": [{"tally": True} if m else {} for m in mc], "xprof": ["off"] * 4, "est": 40.0, "waste": [("waste=" in s) for s in seats],
            "hgate": [("hgate=1" in s) for s in seats], "type": "teacher-bench", "sub": part, "teacher": "generation-improvement", "layout": "k22",
            "sched": ["adaptive" if "kb=menu+activate" in s else ("prior" if not searched(s) and m else ("rule" if not m else "base")) for s, m in zip(seats, mc)],
            "budget": "teacher-bench", "net_tag": "generation-improvement", "alt_seats": 0, "th_seat": None, "th_record": False, "th_recorded": False,
            "recorded": [searched(s) for s in seats], "warm_mode": None, "warm_seats": [], "warm_nets": [], "source": f"generation-improvement-{arm}", "arm": arm}


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--arm", required=True); ap.add_argument("--candidate", required=True); ap.add_argument("--baseline", required=True)
    ap.add_argument("--seeds", nargs=2, type=int, required=True, metavar=("FIRST", "N"))
    ap.add_argument("--mode", choices=["h2h", "rulebots", "timing"], required=True)
    ap.add_argument("--bin", default=GEN_BIN); ap.add_argument("--env", action="append", default=[], help="K=V for the whole mcts_tables process")
    ap.add_argument("--record", choices=["auto", "on", "off"], default="auto",
                    help="auto: record only if every MCTS seat of the part searches (mcts_tables records ALL mcts seats; prior-only seats must not be recorded)")
    ap.add_argument("--root", default=ROOT)
    a = ap.parse_args()
    notes = {}
    cand, base = resolve(a.candidate, notes), resolve(a.baseline, notes)
    first, n = a.seeds
    parts = {}
    if a.mode == "h2h":
        rows = []
        for i in range(n):
            # factions are a function of seed % 24 (one of the 24 permutations), and the permutation parity alternates with the seed, so
            # p = i % 2 alone would always give the same place pair to the same deal (Jol-Nar 3x as often on one side). Flipping p every 24
            # seeds gives each deal both place pairs over every 48 seeds: places AND factions balanced.
            p = (i + i // 24) % 2; s = first + i
            seats = [base] * 4; roles = ["base"] * 4
            for q in (p, p + 2): seats[q] = cand; roles[q] = "cand"
            rows.append(row(a.arm, f"gi-{a.arm}-{s}", s, p, seats, roles, "h2h"))
        parts["h2h"] = rows
    elif a.mode == "rulebots":
        for part, key, tag in (("rb-cand", cand, ""), ("rb-base", base, "base-")):
            rows = []
            for i in range(n):
                p = (i // 24) % 4; s = first + i
                seats = ["rule"] * 4; roles = ["rule"] * 4; seats[p] = key; roles[p] = "cand" if part == "rb-cand" else "base"
                r = row(a.arm, f"gi-{a.arm}-{tag}{s}", s, p, seats, roles, part); r["mine"] = [p]
                rows.append(r)
            parts[part] = rows
    else:
        for part, key in (("time-cand", cand), ("time-base", base)):
            parts[part] = [row(a.arm, f"gi-{a.arm}-{part}-{first + i}", first + i, 0, [key] * 4, ["cand" if part == "time-cand" else "base"] * 4, part) for i in range(n)]
    adir = os.path.join(a.root, a.arm); os.makedirs(adir, exist_ok=True)
    mpath = os.path.join(adir, "arm.json")
    meta = json.load(open(mpath)) if os.path.exists(mpath) else {"arm": a.arm, "parts": {}}
    env = dict(kv.split("=", 1) for kv in a.env)
    for part, rows in parts.items():
        pdir = os.path.join(adir, part); os.makedirs(pdir, exist_ok=True)
        tp = os.path.join(pdir, "tables.jsonl")
        if os.path.exists(tp):
            old = [json.loads(l) for l in open(tp)]
            ids = {r["id"] for r in old}
            new = [r for r in rows if r["id"] not in ids]
            rows_all = old + new
        else:
            rows_all = rows
        open(tp, "w").writelines(json.dumps(r) + "\n" for r in rows_all)
        mc = [s for s in rows[0]["seats"] if s.startswith("mcts:")]
        rec = {"on": True, "off": False, "auto": all(searched(s) for s in mc)}[a.record] and part not in ("time-cand", "time-base")
        meta["parts"][part] = {"tables": tp, "games": len(rows_all), "record": rec, "candidate": cand, "baseline": base,
                               "seed_ranges": sorted(set(tuple(x) for x in meta["parts"].get(part, {}).get("seed_ranges", [])) | {(first, first + n - 1)})}
        print(f"{a.arm}/{part}: {len(rows_all)} tables, seeds {first}..{first + n - 1}, record={rec}", file=sys.stderr)
    meta.update({"candidate": cand, "baseline": base, "candidate_key": a.candidate, "baseline_key": a.baseline, "mode_last": a.mode, "bin": a.bin,
                 "env": {**meta.get("env", {}), **env}, **notes})
    json.dump(meta, open(mpath, "w"), indent=1)


if __name__ == "__main__":
    main()
