"""DX-AC2: each Biome rule of biome.json bites on a fixture, and the allowed cases stay clean.

Needs the Biome binary: set BIOME_BIN (CI does). Without it the tests are skipped locally, unless REQUIRE_BIOME=1,
which turns "no binary" into a failure (CI sets it). The fixtures are written into a temporary directory next to a
copy of biome.json at the paths the rules are scoped to, so they never touch the repository tree.
"""

import os
import shutil
import subprocess
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
BIOME_BIN = os.environ.get("BIOME_BIN")
REQUIRED = os.environ.get("REQUIRE_BIOME") == "1"

DANGEROUS = "export const A = ({ h }: { h: string }) => <div dangerouslySetInnerHTML={{ __html: h }} />;\n"
CONSOLE = 'export const log = () => {\n  console.log("x");\n};\n'
ICON_BUTTON = (
    "export const B = () => (\n"
    '  <button type="button">\n'
    '    <svg viewBox="0 0 1 1">\n'
    '      <path d="M0 0" />\n'
    "    </svg>\n"
    "  </button>\n"
    ");\n"
)
CLEAN_BUTTON = (
    "export const B = () => (\n"
    '  <button type="button" aria-label="Close">\n'
    '    <svg viewBox="0 0 1 1" role="img" aria-label="Close">\n'
    "      <title>Close</title>\n"
    '      <path d="M0 0" />\n'
    "    </svg>\n"
    "  </button>\n"
    ");\n"
)
UPWARD = 'import { thing } from "@fogon/ui";\n\nexport const t = thing;\n'
UPWARD_SUBPATH = 'import { thing } from "@fogon/chat-ui/internal";\n\nexport const t = thing;\n'
CLIENT_TO_UI = 'import { thing } from "@fogon/ui-tokens";\n\nexport const t = thing;\n'
SIBLING = 'import { thing } from "@fogon/chat-ui";\n\nexport const t = thing;\n'
DOWNWARD = 'import { thing } from "@fogon/ui-tokens";\n\nexport const t = thing;\n'


def run_biome(files):
    """Lint `files` (path -> content) in a scratch copy of the repo config; returns the diagnostics text."""
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        shutil.copy(ROOT / "biome.json", root / "biome.json")
        for rel, content in files.items():
            path = root / rel
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text(content)
        result = subprocess.run(
            [BIOME_BIN, "lint", "--colors=off", "--max-diagnostics=200", *files],
            cwd=root,
            capture_output=True,
            text=True,
        )
        return result.stdout + result.stderr


@unittest.skipUnless(BIOME_BIN or REQUIRED, "BIOME_BIN not set")
class BiomeRulesTest(unittest.TestCase):
    def setUp(self):
        self.assertTrue(BIOME_BIN, "REQUIRE_BIOME=1 but BIOME_BIN is not set")

    def assertBites(self, files, rule, path):
        out = run_biome(files)
        self.assertIn(rule, out, out)
        self.assertIn(path, out, out)

    def assertClean(self, files, rule):
        out = run_biome(files)
        self.assertNotIn(rule, out, out)

    def test_dangerously_set_inner_html_outside_brand(self):
        rule = "noDangerouslySetInnerHtml"
        self.assertBites({"packages/chat-ui/src/bad.tsx": DANGEROUS}, rule, "packages/chat-ui/src/bad.tsx")
        self.assertBites({"apps/desktop/src/bad.tsx": DANGEROUS}, rule, "apps/desktop/src/bad.tsx")

    def test_dangerously_set_inner_html_allowed_in_brand(self):
        self.assertClean({"packages/brand/src/ok.tsx": DANGEROUS}, "noDangerouslySetInnerHtml")

    def test_console_outside_tests(self):
        self.assertBites({"packages/chat-ui/src/log.ts": CONSOLE}, "noConsole", "packages/chat-ui/src/log.ts")

    def test_console_allowed_in_tests(self):
        self.assertClean({"packages/chat-ui/src/log.test.ts": CONSOLE}, "noConsole")

    def test_icon_only_button_without_a_label(self):
        self.assertBites({"packages/ui/src/icon.tsx": ICON_BUTTON}, "a11y", "packages/ui/src/icon.tsx")

    def test_labelled_icon_button_is_clean(self):
        self.assertClean({"packages/ui/src/icon.tsx": CLEAN_BUTTON}, "lint/a11y")

    def test_upward_package_import(self):
        rule = "noRestrictedImports"
        self.assertBites({"packages/ui-tokens/src/bad.ts": UPWARD}, rule, "packages/ui-tokens/src/bad.ts")
        self.assertBites({"packages/ui/src/bad.ts": UPWARD_SUBPATH}, rule, "packages/ui/src/bad.ts")
        self.assertBites({"packages/fogond-client/src/bad.ts": CLIENT_TO_UI}, rule, "packages/fogond-client/src/bad.ts")
        self.assertBites({"packages/brand/src/bad.ts": SIBLING}, rule, "packages/brand/src/bad.ts")

    def test_downward_import_is_allowed(self):
        self.assertClean({"packages/ui/src/ok.ts": DOWNWARD}, "noRestrictedImports")


if __name__ == "__main__":
    unittest.main()
