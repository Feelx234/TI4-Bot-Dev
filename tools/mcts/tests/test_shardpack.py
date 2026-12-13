"""Packed shards (docs/MCTS_PACKED_SHARDS.md): `VENV/bin/python -m unittest tools/mcts/tests/test_shardpack.py` from the repository root."""

from __future__ import annotations

import json
import os
import shutil
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "diversity"))
sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "schedtrain"))

import numpy as np  # noqa: E402

import pack_shards  # noqa: E402
from ti4mcts import data, shardpack, stream, synth, thexclude  # noqa: E402

NAMES = ["s00000100-w00", "s00000101-w01", "s00000102-w02"]


def make_game(root: Path, seed: int, n: int = 40) -> None:
    s = synth.default_schema()
    a = synth.synthetic(n, seed=seed, schema=s)
    a["meta"][:, list(s.meta).index("seed")] = seed
    synth.write_shard(root, a, s)


def arrays(shard) -> dict:
    return {k: np.asarray(v).copy() for k, v in shard.a.items() if v is not None}


class Packed(unittest.TestCase):
    def setUp(self):
        self._tmp = tempfile.TemporaryDirectory()
        self.tmp = Path(self._tmp.name)
        self.shards = self.tmp / "gen" / "shards"
        self.shards.mkdir(parents=True)
        for i, n in enumerate(NAMES):
            make_game(self.shards / n, 100 + i)
        self.sched = self.tmp / "sched"
        (self.sched / "pids").mkdir(parents=True)
        for k in ("TI4_SD_SELECT", "TI4_SD_EXCLUDE"):
            os.environ.pop(k, None)

    def tearDown(self):
        self._tmp.cleanup()

    def pack(self, *extra, procs=lambda: []):
        a = pack_shards.parser().parse_args(["run", "--shards", str(self.shards), "--sched-root", str(self.sched), "--held-groups",
                                             "--workers", "1", "--min-age-hours", "0", "--min-free-gb", "0", *extra])
        return pack_shards.run(a, procs=procs)

    def old_run(self, train, loader=None):
        """A fake alive scheduled run that lists `train` as its games."""
        run = self.sched / "scratch-x"
        run.mkdir(exist_ok=True)
        (self.sched / "pids" / "scratch-x.json").write_text(json.dumps({"runner": 4242, "name": "scratch-x", "lane": "scratch"}))
        (run / "snapshot.json").write_text(json.dumps({"dirs": {}, **({"loader": loader} if loader else {})}))
        (run / "games.json").write_text(json.dumps({"train": [[0, "id", str(self.shards / n)] for n in train], "held": []}))
        argv = ["/x/python", "/x/sched.py", "run", "scratch", "scratch-x"]
        return lambda: [(4242, 1, argv), (4243, 4242, ["/x/python", "-m", "ti4mcts.selfplay_train"])]

    def test_packed_loads_like_the_directory(self):
        paths = [self.shards / n for n in NAMES]
        want = [arrays(data.Shard(p)) for p in paths]
        mtimes = [shardpack.mtime(p) for p in paths]
        raw = shardpack.read_array(paths[0] / "z")
        self.assertEqual(self.pack(), {"packed": 3})
        self.assertEqual(sorted(os.listdir(self.shards)), [n + ".pack" for n in NAMES])
        self.assertEqual(stream.find_shards([self.shards]), paths)
        self.assertEqual([s.root for s in data.load_shards([self.shards])], paths)
        for p, w, t in zip(paths, want, mtimes):
            got = arrays(data.Shard(p))
            self.assertEqual(set(got), set(w))
            for k in w:
                self.assertEqual((got[k].dtype, got[k].shape), (w[k].dtype, w[k].shape), k)
                self.assertEqual(got[k].tobytes(), w[k].tobytes(), k)
            self.assertAlmostEqual(shardpack.mtime(p), t, places=5)
        self.assertEqual(shardpack.read_array(paths[0] / "z").tobytes(), raw.tobytes())
        self.assertEqual(len((self.tmp / "gen" / "packed-manifest.jsonl").read_text().splitlines()), 3)
        self.assertEqual(self.pack(), {})     # resumable

    def test_mixed_group_selection_and_exclusion(self):
        group = self.tmp / "groups" / "g1"
        group.mkdir(parents=True)
        (group / "group.json").write_text(json.dumps({"sources": [str(self.shards / n) for n in NAMES]}))
        ex = self.tmp / "ex.txt"
        ex.write_text("101 0\n")
        os.environ["TI4_SD_EXCLUDE"] = str(ex)
        thexclude._CACHE = None
        want = arrays(data.Shard(group))
        self.pack("--limit", "2")
        self.assertEqual(sorted(os.listdir(self.shards)), [NAMES[0] + ".pack", NAMES[1] + ".pack", NAMES[2]])
        got = arrays(data.Shard(group))
        self.assertEqual({k: v.tobytes() for k, v in got.items()}, {k: v.tobytes() for k, v in want.items()})
        self.assertEqual(stream.find_shards([self.shards]), [self.shards / n for n in NAMES])

    def test_symlink_to_a_packed_shard(self):
        links = self.tmp / "sel"
        links.mkdir()
        os.symlink(self.shards / NAMES[0], links / NAMES[0])
        self.pack()
        self.assertEqual(stream.find_shards([links]), [links / NAMES[0]])
        self.assertEqual(len(data.Shard(links / NAMES[0])), 40)

    def test_old_loader_run_protects_its_games(self):
        procs = self.old_run(NAMES[:2])
        self.assertEqual(self.pack(procs=procs), {"packed": 1})
        self.assertEqual(sorted(os.listdir(self.shards)), [NAMES[0], NAMES[1], NAMES[2] + ".pack"])
        self.assertEqual(self.pack(procs=lambda: []), {"packed": 2})     # the run ended

    def test_new_loader_run_protects_nothing(self):
        self.assertEqual(self.pack(procs=self.old_run(NAMES, loader="pack1")), {"packed": 3})

    def test_by_hand_trainer_protects_what_it_names(self):
        group = self.tmp / "data" / "g1"
        group.mkdir(parents=True)
        (group / "group.json").write_text(json.dumps({"sources": [str(self.shards / NAMES[0])]}))
        links = self.tmp / "sel"
        links.mkdir()
        os.symlink(self.shards / NAMES[1], links / NAMES[1])
        hand = lambda: [(99, 1, ["/x/python", "-m", "ti4mcts.selfplay_train", "--selfplay", str(self.tmp / "data"), str(links), "--lr", "1"])]
        self.assertEqual(self.pack(procs=hand), {"packed": 1})
        self.assertEqual(sorted(os.listdir(self.shards)), [NAMES[0], NAMES[1], NAMES[2] + ".pack"])

    def test_unknown_reader_or_missing_snapshot_blocks(self):
        stray = lambda: [(99, 1, ["/x/python", "-m", "ti4mcts.selfplay_train", "--selfplay", str(self.shards)])]
        self.assertEqual(self.pack(procs=stray), {})
        stray = lambda: [(99, 1, ["/x/python", "train_arm.py"])]
        self.assertEqual(self.pack(procs=stray), {})
        procs = self.old_run(NAMES[:1])
        os.unlink(self.sched / "scratch-x" / "snapshot.json")
        self.assertEqual(self.pack(procs=procs), {})
        self.assertEqual(sorted(os.listdir(self.shards)), NAMES)

    def test_nothing_is_removed_that_does_not_verify(self):
        (self.shards / NAMES[0] / "pi.npy.gz").write_bytes(b"broken")
        (self.shards / (NAMES[1] + ".pack")).write_bytes(shardpack.encode([("schema.json", b"{}")]))    # an older pack with other content
        os.unlink(self.shards / NAMES[2] / "opt.npy.gz")
        self.assertEqual(self.pack(), {"error": 1, "conflict": 1, "incomplete": 1})
        self.assertTrue(all((self.shards / n).is_dir() for n in NAMES))
        self.assertFalse((self.shards / (NAMES[0] + ".pack")).exists())

    def test_recover_and_unpack(self):
        want = arrays(data.Shard(self.shards / NAMES[0]))
        self.pack()
        shutil.copy(self.shards / (NAMES[1] + ".pack"), self.shards / f".{NAMES[1]}.pack.tmp")
        os.mkdir(self.shards / f".trash-{NAMES[0]}")
        self.assertEqual(stream.find_shards([self.shards]), [self.shards / n for n in NAMES])
        self.pack()
        self.assertEqual(sorted(os.listdir(self.shards)), [n + ".pack" for n in NAMES])
        a = pack_shards.parser().parse_args(["unpack", NAMES[0], "--shards", str(self.shards), "--min-free-gb", "0"])
        self.assertEqual(pack_shards.unpack(a), 1)
        self.assertTrue((self.shards / NAMES[0]).is_dir())
        self.assertFalse((self.shards / (NAMES[0] + ".pack")).exists())
        got = arrays(data.Shard(self.shards / NAMES[0]))
        self.assertEqual({k: v.tobytes() for k, v in got.items()}, {k: v.tobytes() for k, v in want.items()})

    def test_scheduler_lists_packed_games(self):
        import sched

        before = sched.shard_map(str(self.shards))
        self.pack("--limit", "1")
        self.assertEqual(sched.shard_map(str(self.shards)), before)
        self.assertEqual(shardpack.shard_dirs(self.shards), NAMES)


if __name__ == "__main__":
    unittest.main()
