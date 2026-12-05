#!/usr/bin/env python3
"""Architecture fitness function: the hexagonal rules of the workspace, checked
against `cargo metadata` so a violation fails CI instead of relying on review.

Rules:
1. fogon-core depends on no other workspace crate, and only on the external
   crates in CORE_ALLOWED (no network, database or filesystem libraries).
2. An adapter crate depends on no workspace crate other than fogon-core.
3. No crate depends on an entry point (the binaries).
4. Every workspace crate is named fogon-*.

Dev-dependencies are not checked: tests may use anything.

Usage: python3 scripts/check_architecture.py   (runs cargo metadata itself)
"""
import json
import subprocess
import sys

CORE = "fogon-core"
CORE_ALLOWED = {"async-trait", "thiserror", "serde", "tracing"}
ENTRYPOINTS = {"fogon-cli", "fogon-daemon", "fogon-mcp"}


def violations(metadata):
    members = {p["name"]: p for p in metadata["packages"] if p["id"] in metadata["workspace_members"]}
    found = []
    for name, package in sorted(members.items()):
        if not name.startswith("fogon-"):
            found.append(f"{name}: workspace crates must be named fogon-*")
        deps = [d["name"] for d in package["dependencies"] if d.get("kind") != "dev"]
        internal = sorted(d for d in deps if d in members)
        external = sorted(d for d in deps if d not in members)
        for dep in internal:
            if dep in ENTRYPOINTS:
                found.append(f"{name}: depends on the entry point {dep}")
        if name == CORE:
            for dep in internal:
                found.append(f"{name}: the core cannot depend on {dep}")
            for dep in external:
                if dep not in CORE_ALLOWED:
                    found.append(f"{name}: the core cannot depend on {dep} (allowed: {', '.join(sorted(CORE_ALLOWED))})")
        elif name not in ENTRYPOINTS:
            for dep in internal:
                if dep != CORE and dep not in ENTRYPOINTS:
                    found.append(f"{name}: an adapter cannot depend on another adapter ({dep})")
    return found


def main():
    output = subprocess.run(["cargo", "metadata", "--format-version", "1", "--no-deps"],
                            check=True, capture_output=True, text=True).stdout
    found = violations(json.loads(output))
    for line in found:
        print(f"architecture: {line}", file=sys.stderr)
    if found:
        return 1
    print("architecture: ok")
    return 0


if __name__ == "__main__":
    sys.exit(main())
