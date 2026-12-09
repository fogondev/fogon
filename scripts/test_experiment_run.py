"""Tests of experiment_run.sh: one command builds an experiment's candidate pack and starts its eval run."""

import os
import stat
import subprocess
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
SCRIPT = ROOT / "scripts" / "experiment_run.sh"


class ExperimentRun(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.home = Path(self.tmp.name)
        # A stand-in for `fogon` that records its arguments instead of spending tokens.
        self.fake = self.home / "fogon"
        self.fake.write_text('#!/bin/sh\nprintf "%s\\n" "$@" > "$HOME/args.txt"\n')
        self.fake.chmod(self.fake.stat().st_mode | stat.S_IXUSR)

    def tearDown(self):
        self.tmp.cleanup()

    def run_script(self, *args):
        env = {"PATH": os.environ["PATH"], "HOME": str(self.home), "FOGON": str(self.fake)}
        return subprocess.run(
            ["sh", str(SCRIPT), *args], capture_output=True, text=True, cwd=ROOT, env=env
        )

    def test_builds_the_pack_and_runs_the_eval_against_roles(self):
        result = self.run_script("E-001")
        self.assertEqual(result.returncode, 0, result.stderr)
        args = (self.home / "args.txt").read_text().split("\n")
        self.assertEqual(args[:5], ["eval", "run", "--baseline", "roles", "--candidate"])
        pack = Path(args[5])
        self.assertTrue(pack.is_relative_to(self.home / ".fogon" / "experiments"), pack)
        self.assertIn("fogon handoff", (pack / "developer" / "ROLE.md").read_text())
        self.assertEqual(args[6:8], ["--repeat", "3"])

    def test_the_repeat_can_be_given(self):
        result = self.run_script("E-001", "1")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("--repeat\n1\n", (self.home / "args.txt").read_text())

    def test_refuses_an_unknown_experiment_and_starts_nothing(self):
        for args in (["E-999"], ["E-1"], [], ["E-001", "x"]):
            result = self.run_script(*args)
            self.assertEqual(result.returncode, 2, args)
            self.assertTrue(result.stderr.startswith("error: "), result.stderr)
            self.assertFalse((self.home / "args.txt").exists(), args)


if __name__ == "__main__":
    unittest.main()
