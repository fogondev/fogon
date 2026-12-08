import unittest

import check_npm_pins as pins


class CheckNpmPinsTest(unittest.TestCase):
    def test_exact_and_workspace_pass(self):
        manifest = {"dependencies": {"react": "19.0.0", "ui": "workspace:*"}, "devDependencies": {"x": "1.2.3-rc.1"}}
        self.assertEqual(pins.bad_pins(manifest), [])

    def test_ranges_and_tags_fail(self):
        manifest = {"dependencies": {"a": "^1.0.0", "b": "~1.0.0", "c": "latest", "d": "*", "e": ">=1.0.0"}}
        self.assertEqual(len(pins.bad_pins(manifest)), 5)

    def test_dev_dependencies_are_checked(self):
        self.assertEqual(len(pins.bad_pins({"devDependencies": {"a": "^1.0.0"}})), 1)


if __name__ == "__main__":
    unittest.main()
