#!/usr/bin/env python3
"""Fails when a package.json of the pnpm workspace has a dependency that is not an exact version (ADR 0018).

Ranges (`^`, `~`, `>`, `*`, `latest`, tags) are rejected. `workspace:` links are allowed. Run from the repository root.
"""

import json
import re
import subprocess
import sys
from pathlib import Path

SECTIONS = ("dependencies", "devDependencies", "optionalDependencies")
EXACT = re.compile(r"^\d+\.\d+\.\d+(-[0-9A-Za-z.-]+)?$")


def bad_pins(manifest):
    found = []
    for section in SECTIONS:
        for name, spec in (manifest.get(section) or {}).items():
            if spec.startswith(("workspace:", "catalog:")) or EXACT.match(spec):
                continue
            found.append(f"{name}: {spec} ({section})")
    return found


def manifests():
    out = subprocess.run(
        ["git", "ls-files", "package.json", "**/package.json"], capture_output=True, text=True, check=True
    ).stdout.split()
    return [Path(p) for p in out if "node_modules" not in p]


def main():
    failed = False
    for path in manifests():
        for line in bad_pins(json.loads(path.read_text())):
            print(f"error: {path}: not an exact version: {line}", file=sys.stderr)
            failed = True
    if not failed:
        print("npm pins: all exact")
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
