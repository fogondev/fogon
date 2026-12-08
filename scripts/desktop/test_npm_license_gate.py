import json
import unittest

import npm_license_gate as gate

POLICY = json.loads(gate.DEFAULT_POLICY.read_text())


def report(license_name, name, version):
    return {license_name: [{"name": name, "versions": [version]}]}


class NpmLicenseGateTest(unittest.TestCase):
    def test_base_licenses_pass_in_both_scopes(self):
        for scope in ("prod", "dev"):
            self.assertEqual(gate.violations(report("MIT", "react", "19.0.0"), scope, POLICY), [])

    def test_runtime_exception_is_per_package_and_version(self):
        ok = report("OFL-1.1", "@fontsource-variable/inter", "5.3.0")
        self.assertEqual(gate.violations(ok, "prod", POLICY), [])
        other_version = report("OFL-1.1", "@fontsource-variable/inter", "5.4.0")
        self.assertEqual(len(gate.violations(other_version, "prod", POLICY)), 1)
        other_package = report("OFL-1.1", "some-font", "1.0.0")
        self.assertEqual(len(gate.violations(other_package, "prod", POLICY)), 1)

    def test_dev_only_license_in_the_production_tree_fails(self):
        found = report("MPL-2.0", "lightningcss", "1.33.0")
        self.assertEqual(gate.violations(found, "dev", POLICY), [])
        self.assertEqual(len(gate.violations(found, "prod", POLICY)), 1)

    def test_lightningcss_platform_package_is_covered_in_dev(self):
        found = report("MPL-2.0", "lightningcss-darwin-arm64", "1.33.0")
        self.assertEqual(gate.violations(found, "dev", POLICY), [])

    def test_unlisted_license_fails_in_either_tree(self):
        for scope in ("prod", "dev"):
            self.assertEqual(len(gate.violations(report("GPL-3.0", "x", "1.0.0"), scope, POLICY)), 1)

    def test_or_needs_one_allowed_side(self):
        self.assertEqual(gate.violations(report("(MIT OR GPL-3.0)", "x", "1.0.0"), "prod", POLICY), [])
        self.assertEqual(len(gate.violations(report("(GPL-3.0 OR AGPL-3.0)", "x", "1.0.0"), "prod", POLICY)), 1)

    def test_and_needs_every_side(self):
        self.assertEqual(len(gate.violations(report("(MIT AND GPL-3.0)", "x", "1.0.0"), "prod", POLICY)), 1)

    def test_and_inside_a_parenthesised_or_still_applies(self):
        # B5: a copyleft AND clause must not pass because the other OR side is allowed.
        expr = "(MIT OR Apache-2.0) AND GPL-3.0"
        self.assertEqual(len(gate.violations(report(expr, "x", "1.0.0"), "prod", POLICY)), 1)

    def test_and_binds_tighter_than_or(self):
        self.assertEqual(gate.violations(report("MIT OR GPL-3.0 AND AGPL-3.0", "x", "1.0.0"), "prod", POLICY), [])
        self.assertEqual(len(gate.violations(report("GPL-3.0 OR MIT AND AGPL-3.0", "x", "1.0.0"), "prod", POLICY)), 1)

    def test_nested_expressions(self):
        self.assertEqual(gate.violations(report("(MIT AND (ISC OR GPL-3.0))", "x", "1.0.0"), "prod", POLICY), [])
        self.assertEqual(len(gate.violations(report("(MIT AND (GPL-3.0 OR AGPL-3.0))", "x", "1.0.0"), "prod", POLICY)), 1)

    def test_malformed_and_unknown_expressions_fail_closed(self):
        for expr in ("", "(MIT", "MIT OR", "MIT AND AND ISC", "SEE LICENSE IN LICENSE.md", "UNLICENSED", "Unknown"):
            self.assertEqual(len(gate.violations(report(expr, "x", "1.0.0"), "prod", POLICY)), 1, expr)

    def test_with_exception_is_a_distinct_license(self):
        self.assertEqual(len(gate.violations(report("Apache-2.0 WITH LLVM-exception", "x", "1.0.0"), "prod", POLICY)), 1)


if __name__ == "__main__":
    unittest.main()
