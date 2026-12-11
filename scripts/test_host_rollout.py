"""The root rollout helper never runs the `.env` and passes only allow-listed keys (CISO U1)."""

import os
import subprocess
import tempfile
import unittest
from pathlib import Path

HELPER = Path(__file__).parent / "host" / "fogon-rollout"


def pairs(dotenv: str) -> list[str]:
    with tempfile.TemporaryDirectory() as scratch:
        marker = Path(scratch) / "ran"
        out = subprocess.run(
            ["sh", "-c", f'. "{HELPER}"; env_pairs'],
            input=dotenv.replace("MARKER", str(marker)),
            capture_output=True,
            text=True,
            env={"PATH": os.environ["PATH"], "FOGON_ROLLOUT_LIBRARY": "1"},
            check=True,
        )
        assert not marker.exists(), "the .env ran a command"
    return out.stdout.splitlines()


class EnvPairs(unittest.TestCase):
    def test_only_allowed_keys_pass_with_literal_values(self) -> None:
        got = pairs(
            "# comment\n"
            "export MULTICA_URL=https://multica.example\n"
            'MULTICA_API_TOKEN="mul_$(touch MARKER)"\n'
            "MULTICA_WORKSPACE='fogondev'\n"
            "PATH=/tmp/evil\n"
            "BASH_ENV=$(touch MARKER)\n"
            "`touch MARKER`\n"
            "MULTICA_URL_X=nope"
        )
        self.assertEqual(len(got), 3, got)
        self.assertEqual(got[0], "MULTICA_URL=https://multica.example")
        self.assertTrue(got[1].startswith("MULTICA_API_TOKEN=mul_$(touch "), got[1])
        self.assertEqual(got[2], "MULTICA_WORKSPACE=fogondev")

    def test_permissions_install_runs_as_the_fogon_user_with_a_clean_environment(self) -> None:
        text = HELPER.read_text(encoding="utf-8")
        call = text.index("/usr/local/bin/fogon permissions install")
        install = text[call - 200 : call]
        self.assertIn('env -i HOME="$home" PATH=/usr/bin:/bin:/usr/sbin:/sbin "$@"', install)
        # The agents' state database is the fogon user's own: nothing of the caller's is copied.
        self.assertNotIn("state.db", text)
        self.assertEqual(text.count("    set --\n"), 1)

    def test_sourcing_the_helper_as_a_library_runs_nothing(self) -> None:
        out = subprocess.run(
            ["sh", "-c", f'. "{HELPER}"; echo loaded'],
            capture_output=True,
            text=True,
            env={"PATH": os.environ["PATH"], "FOGON_ROLLOUT_LIBRARY": "1"},
            check=True,
        )
        self.assertEqual(out.stdout, "loaded\n")


if __name__ == "__main__":
    unittest.main()
