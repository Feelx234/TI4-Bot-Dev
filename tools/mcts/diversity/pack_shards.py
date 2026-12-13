#!/root/mcts-venv/bin/python
"""Pack recorded game shards, one file per game (docs/MCTS_PACKED_SHARDS.md; format and reader: ti4mcts/shardpack.py).

    pack_shards.py run [--shards DIR] [--workers N] [--limit N] [--dry-run]     pack every finished game that nothing old-loader may read
    pack_shards.py unpack (NAME... | --all) [--shards DIR]                      restore directories (rollback to a loader without packs)
    pack_shards.py status [--shards DIR]                                        directories / packs / protected games

Per game: read the directory, write `<dir>.pack` (temporary file, fsync, rename), re-read it from disk and compare every member byte for byte
with the files of the directory, append a manifest line, and only then remove the directory (rename to `.trash-<name>`, delete). Anything that
does not verify keeps its directory. Resumable; one instance per shard root (lock); nice 10; stops below --min-free-gb.

Protected (never packed): the games of an alive scheduled run whose snapshot.json has no `"loader": "pack1"` (its train / bench lists and group
dirs, plus the held-eval groups). A trainer started by hand (its code version is unknown) protects the games its data arguments name (and the
held-eval groups); so does a by-hand held_eval. Nothing at all is packed while a scheduled run has no snapshot yet, or while another process
that may read shards runs (--ignore-pid overrides after checking by hand).
"""
import argparse, datetime as dt, fcntl, glob, gzip, hashlib, io, json, multiprocessing as mp, os, shutil, sys, time
from pathlib import Path
from zoneinfo import ZoneInfo

import numpy as np

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from ti4mcts import shardpack

SHARDS = "/root/deploytmp/diversity/v5d/shards"
SCHED_ROOT = "/root/deploytmp/scheduled-training"
HELD_GROUPS = ["/root/deploytmp/strongdata-target/data/v5dnew-held"]      # strongdata/held_eval.py reads these game dirs at the end of every run
LOADER = "pack1"
BERLIN = ZoneInfo("Europe/Berlin")
REQUIRED = ("sys", "sys_id", "adj", "seat", "seat_fac", "obj", "obj_id", "glob", "ask_kind", "opt", "opt_kind", "opt_ptr", "opt_mask", "opt_off",
            "pi", "z", "vp", "meta")
BATCH = 200


class Blocked(Exception):
    pass


def free_gb(path):
    st = os.statvfs(path)
    return st.f_bavail * st.f_frsize / 1e9


def cmdline(pid):
    try:
        return [a.decode(errors="replace") for a in open(f"/proc/{pid}/cmdline", "rb").read().split(b"\0") if a]
    except OSError:
        return []


def processes():
    """(pid, ppid, argv) of every python process."""
    out = []
    for p in os.listdir("/proc"):
        if not p.isdigit():
            continue
        argv = cmdline(p)
        if not argv or "python" not in os.path.basename(argv[0]):
            continue
        try:
            ppid = int(open(f"/proc/{p}/stat").read().rsplit(")", 1)[1].split()[1])
        except (OSError, IndexError, ValueError):
            continue
        out.append((int(p), ppid, argv))
    return out


def reads_shards(argv):
    s = " ".join(argv)
    return any(k in s for k in ("ti4mcts.", "selfplay_train", "held_eval.py", "train_arm.py", "count_subsets.py"))


_SETS = {}


def _names_of(files):
    """Shard names (basenames) referenced by games.json / group.json files, cached by mtime."""
    out = set()
    for f in files:
        key = (str(f), os.stat(f).st_mtime_ns)
        if key not in _SETS:
            d = json.load(open(f))
            if "sources" in d:
                _SETS[key] = frozenset(os.path.basename(s) for s in d["sources"])
            else:   # games.json: train and bench_train are read; `held` is only listed (held_eval has its own fixed sets)
                _SETS[key] = frozenset(os.path.basename(g[2]) for k in ("train", "bench_train") for g in d.get(k, []))
        out |= _SETS[key]
    return out


DATA_ARGS = ("--selfplay", "--held-selfplay", "--imitation", "--held-imitation")


def trainer_reads(pid, argv, shards):
    """Shard names a by-hand trainer's data arguments name. Raises Blocked when they name the whole shard root or cannot be listed."""
    out, on = set(), False
    real = os.path.realpath(shards)
    for x in argv:
        if x.startswith("--"):
            on = x.split("=")[0] in DATA_ARGS
            if on and "=" in x:
                raise Blocked(f"pid {pid}: cannot parse {x}")
            continue
        if not on:
            continue
        p = x if os.path.isabs(x) else f"/proc/{pid}/cwd/{x}"
        if os.path.realpath(p) == real:
            raise Blocked(f"pid {pid} trains on the whole shard root")
        try:
            items = [p] if os.path.exists(f"{p}/schema.json") or os.path.exists(f"{p}/group.json") else [f"{p}/{n}" for n in os.listdir(p)]
            for q in items:
                if os.path.exists(f"{q}/group.json"):
                    out |= _names_of([f"{q}/group.json"])
                elif os.path.dirname(os.path.realpath(q)) == real:
                    out.add(os.path.basename(os.path.realpath(q)))
        except OSError as e:
            raise Blocked(f"pid {pid}: cannot list {x}: {e}")
    return out


def protected(sched_root, held_groups, ignore=(), procs=None, shards=SHARDS):
    """-> (set of shard names that must stay directories, list of the old-loader run names). Raises Blocked when it cannot be decided."""
    procs = processes() if procs is None else procs
    argvs = {p: a for p, _, a in procs}
    runners, old = {}, []
    for f in glob.glob(f"{sched_root}/pids/*.json"):
        try:
            d = json.load(open(f))
        except (OSError, ValueError):
            continue
        a = argvs.get(d.get("runner"), [])
        if any(x.endswith("sched.py") for x in a) and "run" in a and d.get("name") in a:
            runners[d["runner"]] = d["name"]
    names, by_hand = set(), False
    for pid, ppid, argv in procs:
        if pid == os.getpid() or pid in ignore or pid in runners or ppid in runners or not reads_shards(argv):
            continue
        if "ti4mcts.selfplay_train" in argv:
            names |= trainer_reads(pid, argv, shards)
        elif not any(x.endswith("held_eval.py") for x in argv):
            raise Blocked(f"pid {pid} may read shards and is not a child of a scheduled run: {' '.join(argv)[:160]}")
        by_hand = True
    if by_hand:
        for d in held_groups:
            names |= _names_of(glob.glob(f"{d}/*/group.json"))
    for name in runners.values():
        run = Path(sched_root) / name
        try:
            snap = json.load(open(run / "snapshot.json"))
        except (OSError, ValueError):
            raise Blocked(f"run {name} has no snapshot yet")
        if snap.get("loader") == LOADER:
            continue
        old.append(name)
        files = [run / "games.json"] if (run / "games.json").exists() else []
        if not files:
            raise Blocked(f"run {name}: no games.json")
        for d in list(snap.get("dirs", {}).values()) + list(held_groups):
            files += glob.glob(f"{d}/*/group.json")
        names |= _names_of(files)
    return names, old


def _read_dir(d):
    """{file name: content} of a shard directory; None if it holds anything that is not a regular file."""
    out = {}
    with os.scandir(d) as it:
        for e in sorted(it, key=lambda e: e.name):
            if not e.is_file(follow_symlinks=False):
                return None
            with open(e.path, "rb") as f:
                out[e.name] = f.read()
    return out


def _members(files):
    out = {}
    for n, b in files.items():
        if n.endswith(".npy.gz"):
            n, b = n[:-3], gzip.decompress(b)
        if n in out:
            raise ValueError(f"both {n} and {n}.gz")
        out[n] = b
    return out


def _fsync_dir(d):
    fd = os.open(d, os.O_RDONLY)
    try:
        os.fsync(fd)
    finally:
        os.close(fd)


def _read_back(path):
    """The pack's bytes as stored: evicted from the page cache first (it was fsynced, so this reads the disk)."""
    with open(path, "rb") as f:
        os.posix_fadvise(f.fileno(), 0, 0, os.POSIX_FADV_DONTNEED)
        return f.read()


def pack_one(job):
    """-> (name, status, packed bytes). status: packed | incomplete | young | conflict | verify-failed | error: ..."""
    d, manifest, min_age_s, level = job
    name = os.path.basename(d)
    parent = os.path.dirname(d)
    try:
        st = os.stat(d)
        files = _read_dir(d)
        if files is None or "schema.json" not in files or any(f"{a}.npy.gz" not in files and f"{a}.npy" not in files for a in REQUIRED):
            return name, "incomplete", 0
        newest = max([st.st_mtime] + [os.stat(f"{d}/{n}").st_mtime for n in files])
        if time.time() - newest < min_age_s:
            return name, "young", 0
        mem = _members(files)
        for n, b in mem.items():
            if n.endswith(".npy"):
                np.lib.format.read_array(io.BytesIO(b))
        dst = d + shardpack.SUFFIX
        wrote = False
        if not os.path.exists(dst):
            blob = shardpack.encode(list(mem.items()), level=level)
            tmp = f"{parent}/.{name}{shardpack.SUFFIX}.tmp"
            with open(tmp, "wb") as f:
                f.write(blob)
                f.flush()
                os.fsync(f.fileno())
            os.utime(tmp, ns=(st.st_mtime_ns, st.st_mtime_ns))
            os.rename(tmp, dst)
            wrote = True
        _fsync_dir(parent)
        blob = _read_back(dst)
        try:
            back = shardpack.decode(blob)
            again = _members(_read_dir(d))
            same = set(back) == set(again) and all(bytes(back[n]) == again[n] for n in again)
        except Exception:
            same = False
        if not same:
            if wrote:
                os.unlink(dst)
                return name, "verify-failed", 0
            return name, "conflict", 0      # an older pack of this name with other content: both are kept
        line = json.dumps({"name": name, "bytes": len(blob), "sha256": hashlib.sha256(blob).hexdigest(), "members": {n: len(b) for n, b in again.items()},
                           "mtime_ns": st.st_mtime_ns, "at": dt.datetime.now(BERLIN).isoformat(timespec="seconds")}) + "\n"
        fd = os.open(manifest, os.O_WRONLY | os.O_APPEND | os.O_CREAT, 0o644)
        try:
            os.write(fd, line.encode())
        finally:
            os.close(fd)
        trash = f"{parent}/.trash-{name}"
        os.rename(d, trash)
        shutil.rmtree(trash)
        return name, "packed", len(blob)
    except Exception as e:
        return name, f"error: {type(e).__name__}: {e}", 0


def recover(shards):
    """Leftovers of a killed run. A `.trash-X` directory exists only after X.pack verified."""
    for e in os.listdir(shards):
        p = f"{shards}/{e}"
        if e.startswith(".trash-"):
            d = f"{shards}/{e[len('.trash-'):]}"
            if os.path.exists(d + shardpack.SUFFIX):
                shutil.rmtree(p)
            elif not os.path.exists(d):
                os.rename(p, d)
        elif e.startswith(".") and e.endswith(shardpack.SUFFIX + ".tmp"):
            os.unlink(p)
        elif e.startswith(".unpack-"):
            shutil.rmtree(p)


def _lock(shards):
    f = open(f"{os.path.dirname(os.path.abspath(shards))}/packer.lock", "w")
    try:
        fcntl.flock(f, fcntl.LOCK_EX | fcntl.LOCK_NB)
    except OSError:
        return None
    return f


def say(msg):
    print(f"{dt.datetime.now(BERLIN):%Y-%m-%d %H:%M:%S %Z} {msg}", flush=True)


def manifest_path(shards):
    return f"{os.path.dirname(os.path.abspath(shards))}/packed-manifest.jsonl"


def dir_names(shards):
    with os.scandir(shards) as it:
        return sorted(e.name for e in it if e.name.startswith("s") and e.is_dir(follow_symlinks=False))


def run(a, procs=None):
    shards = os.path.abspath(a.shards)
    lock = _lock(shards)
    if lock is None:
        say("another packer holds the lock: nothing done")
        return {}
    if os.nice(0) < 10:
        os.nice(10 - os.nice(0))
    if not a.dry_run:
        recover(shards)
    names = dir_names(shards)
    count, size, done, tried, t0, reported = {}, 0, 0, set(), time.time(), 0.0
    manifest = manifest_path(shards)
    pool = mp.get_context("spawn").Pool(a.workers) if a.workers > 1 and not a.dry_run else None
    try:
        while done < (a.limit or len(names)):
            if free_gb(shards) < a.min_free_gb:
                say(f"STOP: {free_gb(shards):.2f} GB free < {a.min_free_gb}")
                break
            try:
                keep, old = protected(a.sched_root, a.held_groups, a.ignore_pid, None if procs is None else procs(), shards)
            except Blocked as e:
                say(f"STOP: {e}")
                break
            todo = [n for n in names if n not in keep and n not in tried]
            if a.dry_run:
                say(f"dry run: {len(names)} game directories, {len(keep)} protected (old-loader runs: {old or 'none'}), {len(todo)} packable")
                return {"packable": len(todo), "protected": len(keep)}
            batch = todo[:min(BATCH, (a.limit - done) if a.limit else BATCH)]
            if not batch:
                break
            tried.update(batch)
            jobs = [(f"{shards}/{n}", manifest, a.min_age_hours * 3600, a.level) for n in batch]
            for name, status, n in (pool.imap_unordered(pack_one, jobs) if pool else map(pack_one, jobs)):
                key = status.split(":")[0]
                count[key] = count.get(key, 0) + 1
                size += n
                if key in ("verify-failed", "conflict", "error"):
                    say(f"{name}: {status}")
            done += len(batch)
            if time.time() - reported > 300:
                reported = time.time()
                say(f"{done}/{len(todo) + done - len(batch)} tried: {count}, {size / 1e9:.2f} GB written, {free_gb(shards):.2f} GB free, {done / (time.time() - t0):.1f} games/s")
    finally:
        if pool:
            pool.close()
            pool.join()
    if count or a.verbose:
        say(f"end: {count}, {size / 1e9:.2f} GB written, {free_gb(shards):.2f} GB free, {time.time() - t0:.0f} s")
    return count


def unpack_one(shards, name):
    d = f"{shards}/{name}"
    src = d + shardpack.SUFFIX
    if os.path.exists(d):
        return "exists"
    st = os.stat(src)
    mem = shardpack.decode(Path(src).read_bytes())
    tmp = f"{shards}/.unpack-{name}"
    os.mkdir(tmp)
    for n, b in mem.items():
        with open(f"{tmp}/{n}" + (".gz" if n.endswith(".npy") else ""), "wb") as f:
            f.write(gzip.compress(bytes(b), 6, mtime=0) if n.endswith(".npy") else bytes(b))
            f.flush()
            os.fsync(f.fileno())
    back = _members(_read_dir(tmp))
    if set(back) != set(mem) or any(back[n] != bytes(mem[n]) for n in back):
        raise ValueError(f"{name}: the restored directory differs")
    os.utime(tmp, ns=(st.st_mtime_ns, st.st_mtime_ns))
    os.rename(tmp, d)
    _fsync_dir(shards)
    os.unlink(src)
    return "unpacked"


def unpack(a):
    shards = os.path.abspath(a.shards)
    lock = _lock(shards)
    if lock is None:
        sys.exit("another packer holds the lock")
    names = a.names or ([n[:-len(shardpack.SUFFIX)] for n in sorted(os.listdir(shards)) if n.endswith(shardpack.SUFFIX) and not n.startswith(".")] if a.all else [])
    n = 0
    for name in names:
        if free_gb(shards) < a.min_free_gb:
            say(f"STOP: {free_gb(shards):.2f} GB free < {a.min_free_gb}")
            break
        n += unpack_one(shards, os.path.basename(name)) == "unpacked"
    say(f"unpacked {n} games")
    return n


def status(a):
    es = os.listdir(a.shards)
    say(f"{sum(e.startswith('s') and not e.endswith(shardpack.SUFFIX) for e in es)} game directories, "
        f"{sum(e.endswith(shardpack.SUFFIX) and not e.startswith('.') for e in es)} packed, {free_gb(a.shards):.2f} GB free")
    try:
        keep, old = protected(a.sched_root, a.held_groups, a.ignore_pid, shards=a.shards)
        say(f"protected: {len(keep)} games (old-loader runs: {old or 'none'})")
    except Blocked as e:
        say(f"blocked: {e}")


def parser():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("cmd", choices=["run", "unpack", "status"])
    ap.add_argument("names", nargs="*")
    ap.add_argument("--all", action="store_true")
    ap.add_argument("--shards", default=SHARDS)
    ap.add_argument("--sched-root", default=SCHED_ROOT)
    ap.add_argument("--held-groups", nargs="*", default=HELD_GROUPS)
    ap.add_argument("--workers", type=int, default=4)
    ap.add_argument("--limit", type=int, default=0)
    ap.add_argument("--level", type=int, default=shardpack.LEVEL)
    ap.add_argument("--min-age-hours", type=float, default=2.0, help="leave games whose files changed more recently (still being written)")
    ap.add_argument("--min-free-gb", type=float, default=8.0)
    ap.add_argument("--ignore-pid", type=int, nargs="*", default=[])
    ap.add_argument("--dry-run", action="store_true")
    ap.add_argument("--verbose", action="store_true")
    return ap


def main(argv=None):
    a = parser().parse_args(argv)
    {"run": run, "unpack": unpack, "status": status}[a.cmd](a)


if __name__ == "__main__":
    main()
