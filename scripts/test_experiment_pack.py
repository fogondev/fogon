"""Tests of experiment_pack.sh: a candidate pack is `roles/` plus the overlay of an experiment's card."""

import subprocess
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
SCRIPT = ROOT / "scripts" / "experiment_pack.sh"


def pack(*args):
    return subprocess.run(["sh", str(SCRIPT), *args], capture_output=True, text=True)


# The roles D91 rewrote for the v1 brigade: the E-002 overlays are frozen (D92) and were written
# against their earlier text, so they are no longer compared with it.
REWRITTEN_FOR_V1 = {"chief-of-staff", "developer", "qa", "devops"}

class ExperimentPack(unittest.TestCase):
    def test_copies_roles_then_the_overlay(self):
        with tempfile.TemporaryDirectory() as tmp:
            out = Path(tmp) / "pack"
            result = pack("E-001", str(out))
            self.assertEqual(result.returncode, 0, result.stderr)
            overlay = ROOT / "docs/experiments/E-001/roles"
            for role in (ROOT / "roles").iterdir():
                made = out / role.name / "ROLE.md"
                self.assertTrue(made.is_file(), role.name)
                source = overlay / role.name / "ROLE.md"
                expected = source if source.is_file() else role / "ROLE.md"
                self.assertEqual(made.read_text(), expected.read_text(), role.name)

    def test_e002_turns_the_turn_meter_on_in_every_llm_role_and_touches_nothing_else(self):
        with tempfile.TemporaryDirectory() as tmp:
            out = Path(tmp) / "pack"
            result = pack("E-002", str(out))
            self.assertEqual(result.returncode, 0, result.stderr)
            for role in (ROOT / "roles").iterdir():
                made = (out / role.name / "ROLE.md").read_text()
                current = (role / "ROLE.md").read_text()
                if role.name == "ci-gate":
                    self.assertEqual(made, current)
                    continue
                if role.name in REWRITTEN_FOR_V1:
                    continue
                self.assertNotIn("turn_meter", current, role.name)
                expected = current.replace("\ndefaults:", "\ntoggles:\n  turn_meter: true\ndefaults:", 1)
                self.assertEqual(made, expected, role.name)

    def test_the_roles_directory_is_left_unchanged(self):
        before = (ROOT / "roles/qa/ROLE.md").read_text()
        with tempfile.TemporaryDirectory() as tmp:
            self.assertEqual(pack("E-001", str(Path(tmp) / "p")).returncode, 0)
        self.assertEqual((ROOT / "roles/qa/ROLE.md").read_text(), before)
        self.assertNotIn("fogon handoff", before)

    def test_refuses_an_existing_out(self):
        with tempfile.TemporaryDirectory() as tmp:
            result = pack("E-001", tmp)
            self.assertEqual(result.returncode, 2)
            self.assertTrue(result.stderr.startswith("error:"), result.stderr)
            self.assertEqual(list(Path(tmp).iterdir()), [])

    def test_refuses_an_experiment_without_an_overlay_or_a_bad_id(self):
        with tempfile.TemporaryDirectory() as tmp:
            for experiment in ("E-999", "../x", "E-1"):
                result = pack(experiment, str(Path(tmp) / "p"))
                self.assertEqual(result.returncode, 2, experiment)
                self.assertTrue(result.stderr.startswith("error:"), result.stderr)
            self.assertFalse((Path(tmp) / "p").exists())

    def test_usage(self):
        self.assertEqual(pack().returncode, 2)


if __name__ == "__main__":
    unittest.main()
