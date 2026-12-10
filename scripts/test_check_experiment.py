"""Tests of check_experiment.py: a pull request that changes a brigade input names its experiment card (D85)."""

import tempfile
import unittest
from pathlib import Path

import check_experiment as ce

INPUTS = """# comment
roles/**
templates/workflow/**
crates/fogon-sandbox/src/**
sandbox/Dockerfile
"""


class Matching(unittest.TestCase):
    def setUp(self):
        self.patterns = ce.parse_patterns(INPUTS)

    def test_double_star_matches_at_any_depth(self):
        self.assertTrue(ce.matches("roles/developer/ROLE.md", self.patterns))
        self.assertTrue(ce.matches("crates/fogon-sandbox/src/shim/run.rs", self.patterns))

    def test_a_plain_path_matches_only_itself(self):
        self.assertTrue(ce.matches("sandbox/Dockerfile", self.patterns))
        self.assertFalse(ce.matches("sandbox/sandbox.example.yaml", self.patterns))

    def test_a_prefix_without_its_slash_does_not_match(self):
        self.assertFalse(ce.matches("roles.md", self.patterns))
        self.assertFalse(ce.matches("crates/fogon-sandbox/tests/sandbox.rs", self.patterns))

    def test_comments_and_blank_lines_are_ignored(self):
        self.assertEqual(len(self.patterns), 4)


class Declaration(unittest.TestCase):
    def test_reads_the_experiment_line(self):
        self.assertEqual(ce.declared("Some text\n\nExperiment: E-001\n"), "E-001")
        self.assertEqual(ce.declared("experiment:   fix: guard bug\r\n"), "fix: guard bug")

    def test_no_line_is_none(self):
        self.assertIsNone(ce.declared("Fixes the guard.\nNo experiment here."))
        self.assertIsNone(ce.declared(""))


class Verdict(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.root = Path(self.tmp.name)
        (self.root / "docs/experiments").mkdir(parents=True)
        (self.root / "docs/experiments/E-001-fogon-handoff.md").write_text("# E-001\n")
        self.patterns = ce.parse_patterns(INPUTS)

    def tearDown(self):
        self.tmp.cleanup()

    def check(self, changed, body):
        return ce.check(changed, body, self.patterns, self.root)

    def test_no_brigade_input_changed_passes_without_a_line(self):
        ok, message = self.check(["docs/DESIGN.md", "apps/desktop/src/main.tsx"], "")
        self.assertTrue(ok)
        self.assertIn("no brigade input", message)

    def test_a_brigade_input_without_a_line_fails_and_names_the_paths(self):
        ok, message = self.check(["roles/ciso/ROLE.md", "README.md"], "Trim the CISO role.")
        self.assertFalse(ok)
        self.assertIn("roles/ciso/ROLE.md", message)
        self.assertIn("  roles/ciso/ROLE.md\n", message)
        self.assertNotIn("  README.md\n", message)
        self.assertIn("Experiment: E-NNN", message)

    def test_an_existing_card_passes(self):
        ok, message = self.check(["roles/ciso/ROLE.md"], "Experiment: E-001")
        self.assertTrue(ok)
        self.assertIn("E-001-fogon-handoff.md", message)

    def test_a_missing_card_fails(self):
        ok, message = self.check(["roles/ciso/ROLE.md"], "Experiment: E-002")
        self.assertFalse(ok)
        self.assertIn("E-002", message)

    def test_a_fix_passes_only_with_a_reason(self):
        ok, _ = self.check(["crates/fogon-sandbox/src/shim.rs"], "Experiment: fix: token off argv")
        self.assertTrue(ok)
        ok, message = self.check(["crates/fogon-sandbox/src/shim.rs"], "Experiment: fix")
        self.assertFalse(ok)
        self.assertIn("reason", message)

    def test_a_frozen_change_under_d92_passes_only_with_a_reason(self):
        ok, message = self.check(["roles/qa/ROLE.md"], "Experiment: frozen: v1 brigade (D91)")
        self.assertTrue(ok)
        self.assertIn("D92", message)
        ok, message = self.check(["roles/qa/ROLE.md"], "Experiment: frozen")
        self.assertFalse(ok)
        self.assertIn("reason", message)

    def test_a_word_that_only_starts_with_fix_is_not_a_fix(self):
        for value in ("fixate", "fixture: x", "fixes: y"):
            ok, _ = self.check(["crates/fogon-sandbox/src/shim.rs"], f"Experiment: {value}")
            self.assertFalse(ok, value)

    def test_a_card_must_be_a_regular_file(self):
        cards = self.root / "docs/experiments"
        (cards / "E-002-dir.md").mkdir()
        (cards / "E-003-link.md").symlink_to(cards / "E-001-fogon-handoff.md")
        for card in ("E-002", "E-003"):
            ok, _ = self.check(["roles/ciso/ROLE.md"], f"Experiment: {card}")
            self.assertFalse(ok, card)

    def test_the_brasa_crates_are_brigade_inputs(self):
        real = ce.parse_patterns(Path(__file__).resolve().parent.parent.joinpath(ce.INPUTS).read_text())
        self.assertTrue(ce.matches("crates/brasa/brasa-core/src/store.rs", real))
        self.assertTrue(ce.matches("crates/fogon-brasa/src/lib.rs", real))

    def test_anything_else_fails(self):
        ok, _ = self.check(["roles/ciso/ROLE.md"], "Experiment: later")
        self.assertFalse(ok)
        ok, _ = self.check(["roles/ciso/ROLE.md"], "Experiment: E-1")
        self.assertFalse(ok)


if __name__ == "__main__":
    unittest.main()
