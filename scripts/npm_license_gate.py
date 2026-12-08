#!/usr/bin/env python3
"""npm license gate (FOGO-171, ADR 0018): two scopes, per-package exceptions, nothing else allowed.

Reads the output of `pnpm licenses list --json` (a map of license name -> list of packages) and fails when a
package carries a license outside the allow-list of its scope. Exceptions are per package and per version, listed in
`scripts/npm-license-policy.json`; there is no global allow beyond the base list.

Usage: npm_license_gate.py <prod|dev> <licenses.json> [policy.json]
"""

import json
import re
import sys
from pathlib import Path

DEFAULT_POLICY = Path(__file__).with_name("npm-license-policy.json")


def split_expression(expr):
    """Split an SPDX-like expression into license ids. `(A OR B)` is satisfied by either; AND needs both."""
    cleaned = expr.strip().strip("()")
    if " OR " in cleaned:
        return "or", [p.strip("() ") for p in cleaned.split(" OR ")]
    if " AND " in cleaned:
        return "and", [p.strip("() ") for p in cleaned.split(" AND ")]
    return "and", [cleaned]


def license_ok(expr, allowed):
    mode, parts = split_expression(expr)
    results = [p in allowed for p in parts]
    return any(results) if mode == "or" else all(results)


def violations(report, scope, policy):
    base = set(policy["allow"])
    exceptions = policy["exceptions"][scope]
    found = []
    for license_name, packages in report.items():
        for package in packages:
            name = package["name"]
            versions = package.get("versions") or [package.get("version", "")]
            for version in versions:
                if license_ok(license_name, base):
                    continue
                if any(
                    re.fullmatch(e["package"], name) and e["license"] == license_name and re.fullmatch(e["version"], version)
                    for e in exceptions
                ):
                    continue
                found.append(f"{name}@{version}: {license_name}")
    return sorted(set(found))


def main(argv):
    if len(argv) < 3 or argv[1] not in ("prod", "dev"):
        print(__doc__, file=sys.stderr)
        return 2
    scope = argv[1]
    report = json.loads(Path(argv[2]).read_text())
    policy = json.loads(Path(argv[3] if len(argv) > 3 else DEFAULT_POLICY).read_text())
    found = violations(report, scope, policy)
    if found:
        print(f"error: licenses outside the allow-list ({scope} tree):", file=sys.stderr)
        for line in found:
            print(f"  {line}", file=sys.stderr)
        print("Per-package exceptions need the human (D39) or the CISO: see scripts/npm-license-policy.json.", file=sys.stderr)
        return 1
    print(f"npm license gate ({scope}): ok")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
