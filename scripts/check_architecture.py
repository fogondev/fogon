#!/usr/bin/env python3
"""Architecture fitness function: the hexagonal rules of the workspace, checked
against `cargo metadata` so a violation fails CI instead of relying on review.

Rules:
1. fogon-core depends on no other workspace crate, and only on the external
   crates in CORE_ALLOWED (no network, database or filesystem libraries).
2. An adapter crate depends on no workspace crate other than fogon-core.
3. No crate depends on an entry point (the binaries).
4. Every workspace crate is named fogon-* or brasa-*.
10. A composition crate (COMPOSITION, `fogon-app`) may depend on fogon-core and on adapters; only an
    entry point may depend on it. Adapters still never depend on each other.

Brasa (crates/brasa/, D62) is a separate family that must stay extractable:
5. A brasa-* crate never depends on a fogon-* crate.
6. brasa-core depends on no other workspace crate, and only on BRASA_CORE_ALLOWED.
7. A brasa adapter depends on no workspace crate other than brasa-core.
8. For Fogón's crates, brasa-* crates are libraries: an adapter such as fogon-brasa may use
   them, but fogon-core may not.
   brasa-cli's library (the commands people run) is for Fogón's entry points only: `fogon memory`
   wraps it (ADR-001).
9. Every crate under crates/ (crates/*/ and crates/brasa/*/) is a workspace member, so a crate
   outside the member globs fails here instead of escaping every check.

Dev-dependencies are not checked: tests may use anything.

Usage: python3 scripts/check_architecture.py   (runs cargo metadata itself)
"""
import json
import pathlib
import subprocess
import sys

CORE = "fogon-core"
CORE_ALLOWED = {"async-trait", "thiserror", "serde", "tracing"}
ENTRYPOINTS = {"fogon-cli", "fogon-daemon", "fogon-mcp"}
# The composition tier (D125): libraries that wire the core to its adapters for the entry points.
COMPOSITION = {"fogon-app"}
BRASA_CORE = "brasa-core"
BRASA_CORE_ALLOWED = {"async-trait", "thiserror", "serde"}
BRASA_ENTRYPOINTS = {"brasa-cli"}


def violations(metadata):
    members = {p["name"]: p for p in metadata["packages"] if p["id"] in metadata["workspace_members"]}
    found = []
    for name, package in sorted(members.items()):
        deps = [d["name"] for d in package["dependencies"] if d.get("kind") != "dev"]
        internal = sorted(d for d in deps if d in members)
        external = sorted(d for d in deps if d not in members)
        if name.startswith("brasa-"):
            found.extend(brasa_violations(name, internal, external))
        elif name.startswith("fogon-"):
            found.extend(fogon_violations(name, internal, external))
        else:
            found.append(f"{name}: workspace crates must be named fogon-* or brasa-*")
    return found


def fogon_violations(name, internal, external):
    found = []
    for dep in internal:
        if dep in ENTRYPOINTS:
            found.append(f"{name}: depends on the entry point {dep}")
        elif dep in COMPOSITION and name not in ENTRYPOINTS:
            found.append(f"{name}: only an entry point may depend on the composition crate {dep}")
        elif dep in BRASA_ENTRYPOINTS and name not in ENTRYPOINTS:
            found.append(f"{name}: only an entry point may wrap {dep}")
    if name == CORE:
        for dep in internal:
            found.append(f"{name}: the core cannot depend on {dep}")
        for dep in external:
            if dep not in CORE_ALLOWED:
                found.append(f"{name}: the core cannot depend on {dep} (allowed: {', '.join(sorted(CORE_ALLOWED))})")
    elif name not in ENTRYPOINTS and name not in COMPOSITION:
        for dep in internal:
            if dep != CORE and dep not in ENTRYPOINTS and dep not in COMPOSITION and not dep.startswith("brasa-"):
                found.append(f"{name}: an adapter cannot depend on another adapter ({dep})")
    return found


def brasa_violations(name, internal, external):
    found = []
    for dep in internal:
        if dep.startswith("fogon-"):
            found.append(f"{name}: Brasa cannot depend on Fogón ({dep})")
        elif dep in BRASA_ENTRYPOINTS:
            found.append(f"{name}: depends on the entry point {dep}")
    if name == BRASA_CORE:
        for dep in internal:
            if not dep.startswith("fogon-"):
                found.append(f"{name}: the core cannot depend on {dep}")
        for dep in external:
            if dep not in BRASA_CORE_ALLOWED:
                found.append(f"{name}: the core cannot depend on {dep} (allowed: {', '.join(sorted(BRASA_CORE_ALLOWED))})")
    elif name not in BRASA_ENTRYPOINTS:
        for dep in internal:
            if dep.startswith("brasa-") and dep != BRASA_CORE and dep not in BRASA_ENTRYPOINTS:
                found.append(f"{name}: an adapter cannot depend on another adapter ({dep})")
    return found


def unlisted(metadata, manifests):
    """Manifests under crates/ that are not workspace members."""
    members = {p["manifest_path"] for p in metadata["packages"] if p["id"] in metadata["workspace_members"]}
    return [f"{m}: a crate outside the workspace members" for m in sorted(manifests) if m not in members]


def main():
    output = subprocess.run(["cargo", "metadata", "--format-version", "1", "--no-deps"],
                            check=True, capture_output=True, text=True).stdout
    metadata = json.loads(output)
    root = pathlib.Path(metadata["workspace_root"])
    manifests = [str(p) for pattern in ("crates/*/Cargo.toml", "crates/brasa/*/Cargo.toml")
                 for p in root.glob(pattern)]
    found = violations(metadata) + unlisted(metadata, manifests)
    for line in found:
        print(f"architecture: {line}", file=sys.stderr)
    if found:
        return 1
    print("architecture: ok")
    return 0


if __name__ == "__main__":
    sys.exit(main())
