#!/usr/bin/env python3
"""Tables of the v5e stream (docs/MCTS_TURNHORIZON_GENERATION.md): the v5d recipe (make_v5d.py with the u256 budget of branch
core-mcts-v5d-u256-1: make_tables.py plan, teacher ck10k22, adaptive kind schedule on even seeds, every plain net seat at sims=256/64)
plus two independent options, each on a fixed share of the tables:

  * turn-horizon opponent (--th-share, default 0.15): one NON-RECORDED opponent seat (a bare rule-bot seat or a greedy net seat,
    picked at random among the table's candidates) becomes the turn-horizon seat of docs/MCTS_TURN_HORIZON_FIRMING.md
    (arm turn-horizon-plain-budget-128-32: W5f, sims=128/32, fakeopp=1,fakeopp_horizon=turn,fakeopp_blend=0). The generator binary
    never records a fakeopp seat unless the seat key fakeopp_record=1 is given (--th-record 1, default 0).
  * alternative recorded net (--alt-share, default 0.40; --alt-net PATH, --alt-tag NAME): in that share OF THE TABLES THAT HAVE A
    RECORDED TEACHER SEAT (about 32 % of all tables; the teacher is about 17 % of the recorded seats, the rest are the older nets of the
    recipe), every recorded seat on the teacher net plays the alternative net instead (same seat keys). The turn-horizon share is a
    share of ALL tables.

usage: make_v5e.py OUT.jsonl N FIRST_SEED [--teacher-name ck10k22] [--teacher-path /root/deploytmp/tokensplit/ck10-k22.t4w]
                   [--th-share 0.15] [--th-net W5F] [--th-sims 128/32] [--th-record 0]
                   [--alt-share 0.40] [--alt-net PATH] [--alt-tag strong-weighted-v5-only] [--id-prefix dve]
With both shares 0 and --id-prefix dvu the rows equal make_v5d.py's (u256) for the same seeds (checked in the doc).
Every line carries: teacher, layout, sched, budget, net_tag (alt tag or the teacher name), alt_seats (seats switched to the alt net),
th_seat (index of the turn-horizon seat or null), th_record, th_recorded (a turn-horizon seat that writes records: exclude it with
tools/mcts/diversity/th_exclude.py, docs/MCTS_TURNHORIZON_RECORD.md), recorded (per seat: whether the generator writes training records).
"""
import argparse, collections, json, os, random, re, subprocess, sys

ap = argparse.ArgumentParser()
ap.add_argument("out"); ap.add_argument("n", type=int); ap.add_argument("first", type=int)
ap.add_argument("--teacher-name", default="ck10k22"); ap.add_argument("--teacher-path", default="/root/deploytmp/tokensplit/ck10-k22.t4w")
ap.add_argument("--th-share", type=float, default=0.15)
ap.add_argument("--th-net", default="/root/deploytmp/reach/nets/reach-w5f/weights.t4w")
ap.add_argument("--th-sims", default="128/32")
ap.add_argument("--th-record", type=int, default=0, choices=[0, 1])
ap.add_argument("--alt-share", type=float, default=0.40)
ap.add_argument("--alt-net", default="/root/deploytmp/nextcp-target/nets/strong-weighted-v5-only/weights.t4w")
ap.add_argument("--alt-tag", default="strong-weighted-v5-only")
ap.add_argument("--id-prefix", default="dve")
a = ap.parse_args()
for p in (a.teacher_path, a.th_net) + ((a.alt_net,) if a.alt_share > 0 else ()):
    assert os.path.exists(p), p

D = "/root/deploytmp/diversity"; T = os.path.dirname(os.path.abspath(__file__))
st = json.load(open(f"{D}/loop5/state.json")); nets = [x for x in st["nets"] if x["name"] != "te"]
tj = a.out + ".teachers.json"
json.dump([{"name": x["name"], "path": x["path"], "scale": 0.5} for x in nets] + [{"name": a.teacher_name, "path": a.teacher_path, "scale": 1.0}], open(tj, "w"))
tmp = a.out + ".plain"
subprocess.run(["python3", f"{T}/make_tables.py", tmp, str(a.n), str(a.first), f"{D}/loop/goals.json"], check=True, stderr=open(a.out + ".plan.txt", "a"),
               env=dict(os.environ, DIV_TEACHERS=tj, DIV_LATEST=f"{a.teacher_name}:{a.teacher_path}", DIV_WASTE="1", DIV_HGATE="1", DIV_FB="1"))

# ---- the v5d (u256) transform, as make_v5d.py on core-mcts-v5d-u256-1 ----
MINOR = "secondary+score+imperial+peace+agent_planet+agent_infantry+research+construct+target+window+legendary_use"
KB = f",kb=menu+activate+jolnar_hero@256/64,kb={MINOR}@16/4"
def u256(seat):
    net = (seat.startswith("mcts:net") or (seat.startswith("goal(") and ":mcts:net" in seat))
    return seat.replace("sims=64/16", "sims=256/64") if net else seat

# ---- which seats the generator records (crates/ti4-mcts/src/seats.rs build_seat): the base of the goal wrappers is an MCTS seat,
# no greedy key, no goal value bonus (gw > 0) on any wrapper, and not a fake-opponent seat unless fakeopp_record=1 ----
def split_goal(s):
    """goal(...):INNER -> (wrapper text, inner); else (None, s)."""
    if not s.startswith("goal("):
        return None, s
    depth = 0
    for i, c in enumerate(s):
        depth += c == "("; depth -= c == ")"
        if depth == 0 and c == ")":
            return s[:i + 1], s[i + 2:]
    raise ValueError(s)
def recorded(s):
    bonus = False
    while True:
        w, s = split_goal(s)
        if w is None: break
        m = re.search(r"[,(]gw=([0-9.]+)", w)
        bonus |= bool(m and float(m.group(1)) > 0)
    if not s.startswith("mcts"):
        return False
    keys = dict(kv.split("=", 1) for kv in s.split(":", 1)[1].split(",") if "=" in kv) if ":" in s else {}
    if "greedy" in keys or bonus:
        return False
    if keys.get("fakeopp") in ("1", "on") and keys.get("fakeopp_record") != "1":
        return False
    return True

TH_SPEC = (f"mcts:net={a.th_net},sims={a.th_sims},m=8,gumbel=0,lead=product,hgate=1,reach=1,fakeopp=1,fakeopp_horizon=turn,fakeopp_blend=0"
           + (",fakeopp_record=1" if a.th_record else ""))
TH_COST = 8.0  # worker-s, ~ the 128/32 seat with ~15 % less search time (docs/MCTS_TURN_HORIZON_RACE.md)
def th_candidate(s):
    return s == "rule" or (s.startswith("mcts:") and "greedy=" in s)
TEACHER_KEY = f"mcts:net={a.teacher_path},"

rows = []
for l in open(tmp):
    t = json.loads(l); t["teacher"] = a.teacher_name; t["layout"] = "k22"
    if t["seed"] % 2 == 0:
        t["sched"] = "adaptive"
        t["seats"] = [(s + KB) if ((s.startswith("mcts:net") and "sims=64/16" in s and "greedy=" not in s) or (s.startswith("goal(") and ":mcts:net" in s and "sims=64/16" in s and "greedy=" not in s.split("):", 1)[1])) else s for s in t["seats"]]
    else:
        t["sched"] = "base"
    t["budget"] = "u256"
    t["seats"] = [u256(x) for x in t["seats"]]; t["est"] = round(t.get("est", 0) * 1.5, 1); t["id"] = f"{a.id_prefix}-" + t["id"].split("-", 1)[1]
    rows.append(t)
os.remove(tmp)

# ---- the options: exact shares (turn horizon: of all tables; alt net: of the eligible tables), drawn among the eligible tables by a generator seeded with FIRST_SEED ----
rng = random.Random(a.first * 31 + 7)
def pick_tables(eligible, share, what, of_eligible=False):
    k = round(share * (len(eligible) if of_eligible else len(rows)))
    if k > len(eligible):
        print(f"{what}: wanted {k} tables, only {len(eligible)} eligible: all taken", file=sys.stderr); k = len(eligible)
    return set(rng.sample(eligible, k))
alt_ok = [i for i, t in enumerate(rows) if any(s.startswith(TEACHER_KEY) or (s.startswith("goal(") and ":" + TEACHER_KEY in s) for s in t["seats"] if recorded(s))]
th_ok = [i for i, t in enumerate(rows) if any(th_candidate(s) for s in t["seats"])]
alt = pick_tables(alt_ok, a.alt_share, "alt net", of_eligible=True) if a.alt_share > 0 else set()
th = pick_tables(th_ok, a.th_share, "turn horizon") if a.th_share > 0 else set()
for i, t in enumerate(rows):
    t["net_tag"], t["alt_seats"] = a.teacher_name, 0
    if i in alt:
        new = []
        for s in t["seats"]:
            if recorded(s) and TEACHER_KEY in s:
                s = s.replace(TEACHER_KEY, f"mcts:net={a.alt_net},"); t["alt_seats"] += 1
            new.append(s)
        t["seats"], t["net_tag"] = new, a.alt_tag
        t["cells"] = [c.replace(a.teacher_name + ":", a.alt_tag + ":", 1) if c.startswith(a.teacher_name + ":") else c for c in t["cells"]]
    t["th_seat"], t["th_record"] = None, bool(a.th_record)
    if i in th:
        p = rng.choice([j for j, s in enumerate(t["seats"]) if th_candidate(s)])
        t["th_replaced"] = t["cells"][p]
        t["seats"][p] = TH_SPEC; t["cells"][p] = f"turnhorizon:w5f:{a.th_sims}"; t["xprof"][p] = "off"
        t["xp"][p] = {"tally": True, "knobs": "leadership_multi=true"}
        t["waste"][p] = False; t["hgate"][p] = True; t["th_seat"] = p; t["est"] = round(t["est"] + TH_COST, 1)
    t["recorded"] = [recorded(s) for s in t["seats"]]
    t["th_recorded"] = t["th_seat"] is not None and bool(a.th_record)  # docs/MCTS_TURNHORIZON_RECORD.md: the exclusion marker
    assert t["th_seat"] is None or t["recorded"][t["th_seat"]] == bool(a.th_record)

open(a.out, "w").writelines(json.dumps(t) + "\n" for t in rows)
by = collections.Counter((t["type"], t["sub"], t["th_seat"] is not None, t["net_tag"]) for t in rows)
for k, v in sorted(by.items(), key=lambda kv: (kv[0][0], kv[0][1], kv[0][2], kv[0][3])):
    print("%-8s %-7s th=%-5s net=%-24s %6d (%5.1f %%)" % (k[0], k[1], k[2], k[3], v, 100 * v / len(rows)), file=sys.stderr)
print("tables %d: turn-horizon %d (%.1f %%; replaced %s), alt net %d (%.1f %%; eligible %d), mean recorded seats %.2f" % (
    len(rows), len(th), 100 * len(th) / len(rows), dict(collections.Counter(t["th_replaced"].split(":")[0] for t in rows if t["th_seat"] is not None)),
    len(alt), 100 * len(alt) / len(rows), len(alt_ok), sum(sum(t["recorded"]) for t in rows) / len(rows)), file=sys.stderr)
