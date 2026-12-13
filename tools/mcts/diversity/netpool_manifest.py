#!/usr/bin/env python3
"""Resolve the net pool of the four-net table mode (docs/MCTS_GENERATOR_NETPOOL.md) into a manifest JSON and make stable weight copies.

usage: netpool_manifest.py [--out /root/deploytmp/diversity/nets/netpool.json] [--warm 4] [--scratch 2]
                           [--top NAME=PATH,NAME=PATH,...] [--dry-run]

* warm group: the latest --warm runs /root/deploytmp/scheduled-training/warm-start-YYYYMMDD-HHMM whose run.out ends with "ok in" (finished OK;
  a run that is still evaluating / benching is skipped) and that have net/weights.t4w.
* scratch group: the latest --scratch finished-OK runs scratch-YYYYMMDD (same test). A group with fewer finished runs just has fewer nets.
* top group: kept from the existing manifest (update_netpool.py rewrites it daily from the win probabilities of the generated pool tables); with no manifest the
  default = the three best nets of the 4-net bench ranking, docs/MCTS_NET_BENCH_LATEST.md: warm-start-20261120-1200, warm-start-20261120-1800 and W5f
  (reach/nets/reach-w5f, already stable). --top overrides.
* Every scheduled-training net is copied to /root/deploytmp/diversity/nets/<name>/weights.t4w (about 0.5 MB each; skipped when the md5 matches), so the
  tables never point into scheduled-training (which is cleaned up). Other paths (W5f) are used as they are.
Manifest: {"made": ts, "nets": {name: {"path", "groups": [...], "date", "md5"}}}. make_netpool.py draws uniformly from the SLOTS = one slot per
(net, group) membership, so a net in two groups (a top net that is also a latest warm) is drawn twice as often."""
import argparse, datetime, glob, hashlib, json, os, re, shutil, sys

ST = "/root/deploytmp/scheduled-training"; D = "/root/deploytmp/diversity"
ap = argparse.ArgumentParser()
ap.add_argument("--out", default=f"{D}/nets/netpool.json")
ap.add_argument("--warm", type=int, default=4); ap.add_argument("--scratch", type=int, default=2)
DEFAULT_TOP = "warm-start-20261120-1200,warm-start-20261120-1800,w5f=/root/deploytmp/reach/nets/reach-w5f/weights.t4w"
ap.add_argument("--top", default=None,
                help="NAME or NAME=PATH, comma separated; a bare NAME is a scheduled-training run name. Default: keep the top group of the existing manifest "
                     "(written daily by update_netpool.py), else the three best nets of the 4-net bench: " + DEFAULT_TOP)
ap.add_argument("--dry-run", action="store_true")
ap.add_argument("--print-json", action="store_true", help="print the resulting manifest as JSON on stdout (use with --dry-run: nothing is written or copied; netpool_tick.py compares it with the live one)")
a = ap.parse_args()
md5 = lambda p: hashlib.md5(open(p, "rb").read()).hexdigest()

def runs_ok():
    """Names of scheduler runs with status ok in runs.jsonl (the scheduler writes the line when the run has ended, after its benches)."""
    out = set()
    try:
        for l in open(f"{ST}/runs.jsonl"):
            try: r = json.loads(l)
            except Exception: continue
            if r.get("status") == "ok" and not r.get("smoke") and r.get("name"): out.add(r["name"])
    except Exception: pass
    return out
RUNS_OK = runs_ok()
def finished(run):
    """Finished OK = run.out ends with 'ok in N min' OR runs.jsonl has status ok for it, and the weights exist."""
    try: tail = open(f"{ST}/{run}/run.out").read().strip().splitlines()[-1]
    except Exception: tail = ""
    return (bool(re.search(r"\bok in [0-9.]+ min", tail)) or run in RUNS_OK) and os.path.exists(f"{ST}/{run}/net/weights.t4w")
def date_of(run):
    m = re.search(r"(\d{8})(?:-(\d{4}))?$", run); return m.group(1) + ("-" + m.group(2) if m.group(2) else "")
def runs(prefix, pat):
    return sorted((r for r in (os.path.basename(p) for p in glob.glob(f"{ST}/{prefix}-*")) if re.fullmatch(pat, r)), key=date_of)

try: oldman = json.load(open(a.out)); old = oldman["nets"]
except Exception: oldman = {}; old = {}
kicked = oldman.get("kicked", {})   # nets kicked by netpool_tick.py (catastrophic performance): never re-enter a group; weights stay on disk
if a.top is None:
    a.top = ",".join(f"{n}={e['path']}" for n, e in old.items() if "top" in e["groups"] and n not in kicked) or DEFAULT_TOP
nets = {}
def add(name, path, group, date):
    e = nets.setdefault(name, {"path": path, "groups": [], "date": date}); assert e["path"] == path, (name, e["path"], path)
    if group not in e["groups"]: e["groups"].append(group)
def stable(run):
    """Copy a scheduled run's weights to the stable place; return the stable path."""
    src = f"{ST}/{run}/net/weights.t4w"; dst = f"{D}/nets/{run}/weights.t4w"
    if os.path.exists(src) and (not os.path.exists(dst) or md5(src) != md5(dst)):
        if os.path.getsize(src) > 50 * 2**20: sys.exit(f"{src} is large; refusing to copy")
        print("copy", src, "->", dst)
        if not a.dry_run: os.makedirs(os.path.dirname(dst), exist_ok=True); shutil.copyfile(src, dst)
    elif not os.path.exists(src): assert os.path.exists(dst), f"{run}: no weights"
    return dst

warm = [r for r in runs("warm-start", r"warm-start-\d{8}-\d{4}") if finished(r)][-a.warm:]
warm = [r for r in warm if r not in kicked]   # a kicked net leaves a gap: no older net is back-filled into its place
scratch = [r for r in runs("scratch", r"scratch-\d{8}") if finished(r)][-a.scratch:]
scratch = [r for r in scratch if r not in kicked]
for r in warm: add(r, stable(r), "warm", date_of(r))
for r in scratch: add(r, stable(r), "scratch", date_of(r))
for t in a.top.split(","):
    if t.split("=")[0] in kicked: continue
    if "=" in t: name, p = t.split("=", 1); assert os.path.exists(p), p; add(name, p, "top", "")
    else: add(t, stable(t) if os.path.exists(f"{ST}/{t}/net/weights.t4w") else f"{D}/nets/{t}/weights.t4w", "top", date_of(t))
for n, e in old.items():   # nets that left every group stay in the manifest (no slots, so they are not drawn) so update_netpool.py can still rank them from their past games
    if n not in nets and os.path.exists(e["path"]): nets[n] = {"path": e["path"], "groups": [], "date": e.get("date", ""), "retired": True, **({"kicked": True} if n in kicked else {})}
for n, e in nets.items():
    if os.path.exists(e["path"]): e["md5"] = md5(e["path"])
    elif not a.dry_run: sys.exit("missing " + e["path"])
man = {"made": datetime.datetime.now().astimezone().isoformat(timespec="seconds"), "nets": nets}
for k in ("kicked", "updated_top"):   # keys written by netpool_tick.py / update_netpool.py survive a manifest refresh
    if k in oldman: man[k] = oldman[k]
slots = [n for n, e in nets.items() for _ in e["groups"]]
print(f"warm {warm}\nscratch {scratch}\nslots ({len(slots)}):", ", ".join(slots))
if a.print_json: print("MANIFEST_JSON " + json.dumps(man))
if not a.dry_run:
    tmp = a.out + ".tmp"; json.dump(man, open(tmp, "w"), indent=1); os.replace(tmp, a.out); print("wrote", a.out)
