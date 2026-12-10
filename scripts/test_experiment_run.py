"""Tests of experiment_run.sh: one command builds an experiment's candidate pack and starts its eval run."""

import os
import shutil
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
        # A stand-in for `fogon` that records its arguments instead of spending tokens; `eval run`
        # writes one record per side under `$RUNS/<RUN_ID>` when RUN_ID is set, and exits $RUN_EXIT.
        self.fake = self.home / "fogon"
        self.fake.write_text(
            "#!/bin/sh\n"
            'if [ "$2" = compare ]; then echo "compared $3 $4 $5 $6"; exit 0; fi\n'
            'printf "%s\\n" "$@" > "$HOME/args.txt"\n'
            'if [ -n "${RUN_ID:-}" ]; then\n'
            '  mkdir -p "$RUNS/$RUN_ID"\n'
            '  echo "{}" > "$RUNS/$RUN_ID/c.baseline.1.json"\n'
            '  echo "{}" > "$RUNS/$RUN_ID/c.candidate.1.json"\n'
            "fi\n"
            'exit "${RUN_EXIT:-0}"\n'
        )
        self.fake.chmod(self.fake.stat().st_mode | stat.S_IXUSR)

    def tearDown(self):
        self.tmp.cleanup()

    def run_script(self, *args, **extra):
        env = {"PATH": os.environ["PATH"], "HOME": str(self.home), "FOGON": str(self.fake)}
        env.update(extra)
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
        self.assertEqual(args[8:10], ["--jobs", "4"])

    def test_the_repeat_can_be_given(self):
        result = self.run_script("E-001", "1")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("--repeat\n1\n", (self.home / "args.txt").read_text())

    def test_the_jobs_can_be_given(self):
        result = self.run_script("E-001", "2", "8")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("--repeat\n2\n--jobs\n8\n", (self.home / "args.txt").read_text())

    def test_copies_the_new_run_into_the_experiment_with_its_report(self):
        run_id = "test-evidence-" + Path(self.tmp.name).name
        runs = ROOT / "evals" / "runs"
        out = ROOT / "docs" / "experiments" / "E-001" / "runs" / run_id
        try:
            result = self.run_script("E-001", RUN_ID=run_id, RUNS=str(runs), RUN_EXIT="1")
            self.assertEqual(result.returncode, 1, result.stderr)
            self.assertTrue((out / "baseline" / "c.baseline.1.json").is_file())
            self.assertTrue((out / "candidate" / "c.candidate.1.json").is_file())
            self.assertEqual(sorted(p.name for p in (out / "baseline").iterdir()), ["c.baseline.1.json"])
            report = (out / "report.txt").read_text()
            card = "docs/experiments/E-001-fogon-handoff.md"
            expected = f"compared {out.relative_to(ROOT)}/baseline {out.relative_to(ROOT)}/candidate --card {card}\n"
            self.assertEqual(report, expected)
            # the same report ends the terminal output
            self.assertIn(expected, result.stdout)
            self.assertIn(f"evidence of E-001 written to {out.relative_to(ROOT)}", result.stdout)
        finally:
            shutil.rmtree(out, ignore_errors=True)
            shutil.rmtree(runs / run_id, ignore_errors=True)

    def test_a_run_that_wrote_no_records_leaves_no_evidence(self):
        result = self.run_script("E-001", RUN_EXIT="2")
        self.assertEqual(result.returncode, 2, result.stderr)
        self.assertNotIn("evidence of", result.stdout)

    def test_refuses_an_unknown_experiment_and_starts_nothing(self):
        for args in (
            ["E-999"],
            ["E-1"],
            [],
            ["E-001", "x"],
            ["E-001", "3", "0"],
            ["E-001", "3", "9"],
            ["E-001", "3", "x"],
            ["E-001", "3", "2", "1"],
        ):
            result = self.run_script(*args)
            self.assertEqual(result.returncode, 2, args)
            self.assertTrue(result.stderr.startswith("error: "), result.stderr)
            self.assertFalse((self.home / "args.txt").exists(), args)


if __name__ == "__main__":
    unittest.main()
