#!/usr/bin/env python3
"""npm license gate (FOGO-171, ADR 0018, check (f)): two scopes, per-package exceptions, nothing else allowed.

Reads the output of `pnpm licenses list --json` (a map of license expression -> list of packages) and fails when a
package carries a license outside the allow-list of its scope. Exceptions are per package and per version, listed in
`license-policy.json`; there is no global allow beyond the base list.

License expressions are parsed as SPDX (`AND` binds tighter than `OR`, parentheses nest, `WITH` joins a license and
an exception). Anything that does not parse fails closed.

Usage: npm_license_gate.py <prod|dev> <licenses.json> [policy.json]
"""

import json
import re
import sys
from pathlib import Path

DEFAULT_POLICY = Path(__file__).with_name("license-policy.json")
TOKEN = re.compile(r"\s*(\(|\)|[^\s()]+)")


class ParseError(ValueError):
    pass


def tokenize(expr):
    tokens, pos = [], 0
    expr = expr.strip()
    while pos < len(expr):
        match = TOKEN.match(expr, pos)
        if not match:
            raise ParseError(expr)
        tokens.append(match.group(1))
        pos = match.end()
    if not tokens:
        raise ParseError("empty license")
    return tokens


def evaluate(expr, allowed):
    """True when the expression is satisfiable using only `allowed` licenses. Raises ParseError when malformed."""
    tokens = tokenize(expr)
    pos = 0

    def peek():
        return tokens[pos] if pos < len(tokens) else None

    def take():
        nonlocal pos
        token = peek()
        if token is None:
            raise ParseError(expr)
        pos += 1
        return token

    def parse_or():
        result = parse_and()
        while peek() == "OR":
            take()
            right = parse_and()
            result = result or right
        return result

    def parse_and():
        result = parse_atom()
        while peek() == "AND":
            take()
            right = parse_atom()
            result = result and right
        return result

    def parse_atom():
        token = take()
        if token == "(":
            result = parse_or()
            if take() != ")":
                raise ParseError(expr)
            return result
        if token in (")", "AND", "OR", "WITH"):
            raise ParseError(expr)
        name = token
        if peek() == "WITH":
            take()
            exception = take()
            if exception in ("(", ")", "AND", "OR", "WITH"):
                raise ParseError(expr)
            name = f"{token} WITH {exception}"
        return name in allowed

    result = parse_or()
    if pos != len(tokens):
        raise ParseError(expr)
    return result


def license_ok(expr, allowed):
    try:
        return evaluate(expr, allowed)
    except ParseError:
        return False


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
                    re.fullmatch(e["package"], name)
                    and e["license"] == license_name
                    and re.fullmatch(e["version"], version)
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
        print(f"error: [npm-license-{scope}] licenses outside the allow-list ({scope} tree):", file=sys.stderr)
        for line in found:
            print(f"  {line}", file=sys.stderr)
        print("Per-package exceptions need the human (D39) or the CISO: see scripts/desktop/license-policy.json.", file=sys.stderr)
        return 1
    print(f"npm license gate ({scope}): ok")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
