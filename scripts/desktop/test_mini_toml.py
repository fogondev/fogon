import unittest
from pathlib import Path

import mini_toml

DENY = Path(__file__).resolve().parents[2] / "apps/desktop/src-tauri/deny.toml"


class MiniTomlTest(unittest.TestCase):
    def test_reads_the_real_deny_toml(self):
        data = mini_toml.loads(DENY.read_text())
        self.assertEqual(data["licenses"]["allow"], ["MIT", "Apache-2.0", "Unicode-3.0", "ISC"])
        self.assertIn({"allow": ["MPL-2.0"], "crate": "option-ext"}, data["licenses"]["exceptions"])
        self.assertEqual(data["advisories"]["ignore"], [])
        self.assertEqual(data["bans"]["allow-wildcard-paths"], True)
        self.assertEqual(data["licenses"]["confidence-threshold"], 0.9)

    def test_comments_strings_and_nested_tables(self):
        data = mini_toml.loads('# c\n[a.b]\nk = "x # not a comment" # real\nn = 3\n')
        self.assertEqual(data, {"a": {"b": {"k": "x # not a comment", "n": 3}}})

    def test_multiline_array_with_trailing_comma(self):
        data = mini_toml.loads('xs = [\n  "a",\n  "b",\n]\n')
        self.assertEqual(data["xs"], ["a", "b"])

    def test_unsupported_or_malformed_input_fails_closed(self):
        for text in ("[[arr]]\n", "k = '''x'''\n", "k = 1979-05-27\n", "a.b = 1\n", "k = [1, 2\n", 'k = "x\n', "k = 1\nk = 2\n", "k 1\n", "[a\n"):
            with self.assertRaises(ValueError, msg=text):
                mini_toml.loads(text)


if __name__ == "__main__":
    unittest.main()
