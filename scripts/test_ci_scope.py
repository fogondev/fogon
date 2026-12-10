"""Tests of ci_scope.py: the heavy CI jobs are skipped only when every changed file is documentation no check reads."""

import unittest
from pathlib import Path

import ci_scope as cs

ROOT = Path(__file__).resolve().parent.parent


class Scope(unittest.TestCase):
    def setUp(self):
        self.patterns = cs.load_patterns(ROOT / ".github" / "docs-only-paths.txt")

    def code(self, files):
        return cs.needs_code_checks(files, self.patterns)

    def test_a_usage_guide_alone_skips_the_heavy_jobs(self):
        self.assertFalse(self.code(["docs/usage/turn-meter.md"]))

    def test_an_experiment_card_with_its_evidence_skips_the_heavy_jobs(self):
        self.assertFalse(
            self.code(
                [
                    "docs/experiments/E-005-qa-header-fence.md",
                    "docs/experiments/E-005/runs/89f42a3e36df7d3c/report.txt",
                    "docs/experiments/E-005/runs/89f42a3e36df7d3c/baseline/qa.baseline.1.json",
                ]
            )
        )

    def test_one_rust_file_among_docs_runs_everything(self):
        self.assertTrue(self.code(["docs/usage/turn-meter.md", "crates/fogon-cli/src/main.rs"]))

    def test_the_design_runs_everything_because_a_test_reads_its_decisions(self):
        self.assertTrue(self.code(["docs/DESIGN.md"]))

    def test_an_experiment_overlay_runs_everything_because_tests_read_it(self):
        self.assertTrue(self.code(["docs/experiments/E-005/roles/qa/ROLE.md"]))

    def test_a_role_runs_everything(self):
        self.assertTrue(self.code(["roles/qa/ROLE.md"]))

    def test_the_brigade_inputs_list_runs_everything(self):
        self.assertTrue(self.code(["docs/experiments/brigade-inputs.txt"]))

    def test_a_markdown_file_outside_the_list_runs_everything(self):
        self.assertTrue(self.code(["evals/README.md"]))
        self.assertTrue(self.code(["CLAUDE.md"]))

    def test_the_list_itself_and_the_workflows_run_everything(self):
        self.assertTrue(self.code([".github/docs-only-paths.txt"]))
        self.assertTrue(self.code([".github/workflows/ci.yml"]))

    def test_no_changed_file_runs_everything(self):
        self.assertTrue(self.code([]))
        self.assertTrue(self.code(["", "  "]))


if __name__ == "__main__":
    unittest.main()
