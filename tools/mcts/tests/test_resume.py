"""Checkpoint and resume (docs/MCTS_SCHEDULED_TRAINING.md): `VENV/bin/python -m unittest tools/mcts/tests/test_resume.py` from the repository root."""

from __future__ import annotations

import json
import os
import signal
import subprocess
import sys
import tempfile
import time
import unittest
from pathlib import Path

HERE = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(HERE))
sys.path.insert(0, str(HERE / "schedtrain"))

import torch  # noqa: E402

import sched  # noqa: E402
from ti4mcts import synth  # noqa: E402
from ti4mcts.model import Config  # noqa: E402

SAMPLES = 24_000


class TrainerKillAndResume(unittest.TestCase):
    def test_killed_and_resumed_gives_the_same_net(self):
        with tempfile.TemporaryDirectory() as tmp:
            tmp = Path(tmp)
            for i in range(24):
                synth.write_synthetic(tmp / "data" / f"s{i:03d}", 200, seed=i)
            small = Config(d=16, heads=2, ff=32, sys_blocks=1, joint_blocks=1)
            (tmp / "cfg.json").write_text(json.dumps(small.to_dict()))
            cmd = [sys.executable, "-m", "ti4mcts.selfplay_train", "--init", f"scratch-cfg:{tmp}/cfg.json", "--selfplay", str(tmp / "data"),
                   "--samples", str(SAMPLES), "--ratio", "1000000000", "--batch", "64", "--pool", "2", "--threads", "1", "--resume"]
            env = dict(os.environ, OMP_NUM_THREADS="1", MKL_NUM_THREADS="1", PYTHONDONTWRITEBYTECODE="1", PYTHONUNBUFFERED="1")
            run = lambda out, minutes: subprocess.Popen(cmd + ["--out", str(tmp / out), "--ckpt-minutes", str(minutes)], cwd=HERE, env=env,
                                                        stdout=subprocess.DEVNULL, stderr=subprocess.STDOUT)
            self.assertEqual(run("whole", 0).wait(600), 0)
            p = run("cut", 1e-6)
            deadline = time.time() + 600
            while time.time() < deadline and len(list((tmp / "cut").glob("ckpt-*.pt"))) < 2 and p.poll() is None:
                time.sleep(0.01)
            p.send_signal(signal.SIGKILL)
            p.wait()
            cks = sorted((tmp / "cut").glob("ckpt-*.pt"), key=lambda q: int(q.stem.split("-")[1]))
            self.assertFalse((tmp / "cut" / "weights.t4w").exists(), "the run finished before it was killed")
            self.assertTrue(cks)
            if len(cks) > 1:
                cks[-1].write_bytes(b"damaged")    # the newest is unreadable: the one before is used
            self.assertEqual(run("cut", 1e-6).wait(600), 0)
            a, b = (torch.load(tmp / d / "model.pt", weights_only=False)["state"] for d in ("whole", "cut"))
            self.assertTrue(all(torch.equal(a[k], b[k]) for k in a))
            self.assertEqual(list((tmp / "cut").glob("ckpt-*")), [], "checkpoints are deleted once the net is written")


class SchedulerResume(unittest.TestCase):
    def setUp(self):
        self._tmp = tempfile.TemporaryDirectory()
        self.old = sched.ROOT, sched.BENCHDATA, sched.spawn, sched.free_gb
        sched.ROOT = Path(self._tmp.name)
        sched.BENCHDATA = sched.ROOT / "benchdata"
        sched.free_gb = lambda: 100.0
        self.spawned = []
        sched.spawn = lambda lane, name, argv: self.spawned.append(argv) or type("P", (), {"pid": 1})()
        (sched.ROOT / "scratch-x" / "net").mkdir(parents=True)
        (sched.ROOT / "inflight").mkdir()
        sched.write_json(sched.inflight_path("scratch-x"), {"lane": "scratch", "name": "scratch-x", "args": {"sources": "v5family", "samples": 5},
                                                            "failures": 0, "resumes": 0, "progress": None})

    def tearDown(self):
        sched.ROOT, sched.BENCHDATA, sched.spawn, sched.free_gb = self.old
        self._tmp.cleanup()

    def marker(self):
        return sched.read_json(sched.inflight_path("scratch-x"))

    def test_a_run_that_is_held_is_left_alone(self):
        fd = sched.lock_run("scratch-x")
        # a child that inherited the lock keeps the run "alive" after the runner is gone
        child = subprocess.Popen([sys.executable, "-c", "import time; time.sleep(30)"], pass_fds=(fd,))
        os.close(fd)
        try:
            sched.resume_interrupted()
            self.assertEqual(self.spawned, [])
        finally:
            child.kill()
            child.wait()
        sched.resume_interrupted()
        self.assertEqual(len(self.spawned), 1)
        self.assertEqual(self.spawned[0][2:], ["run", "scratch", "scratch-x", "--sources", "v5family", "--samples", "5", "--resume-run"])

    def test_retries_are_bounded_and_progress_resets_them(self):
        for _ in range(sched.MAX_RESUMES):
            sched.resume_interrupted()
        (sched.ROOT / "scratch-x" / "net" / "ckpt-100.pt").write_bytes(b"x")
        for _ in range(sched.MAX_RESUMES + 2):
            sched.resume_interrupted()
        self.assertEqual(len(self.spawned), 2 * sched.MAX_RESUMES)
        self.assertIsNone(self.marker())
        self.assertTrue(sched.inflight_path("scratch-x", "gave-up").exists())

    def test_abandoned_is_not_resumed(self):
        sched.abandon("scratch-x")
        sched.resume_interrupted()
        self.assertEqual(self.spawned, [])


if __name__ == "__main__":
    unittest.main()
