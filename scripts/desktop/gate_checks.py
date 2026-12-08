#!/usr/bin/env python3
"""Gate checks (a) to (e) of the desktop app (FOGO-171; spec FOGO-151 "Gate ownership").

They read files only, independent of `biome.json` and of the app's own tests, and are run as one required check on
every pull request. Check (f), the npm license gate, is `npm_license_gate.py` (it needs `pnpm licenses`).
Before `apps/desktop/` exists they print "no app yet" and pass; afterwards every assertion applies and a missing
file is a failure.

Usage: gate_checks.py [repo-root]
"""

import json
import re
import sys
from pathlib import Path

POLICY_PATH = Path(__file__).with_name("gate-policy.json")
SEMVER = re.compile(r"^\d+\.\d+\.\d+(-[0-9A-Za-z.-]+)?(\+[0-9A-Za-z.-]+)?$")
DEP_SECTIONS = ("dependencies", "devDependencies", "optionalDependencies", "peerDependencies")
SKIP_DIRS = {"node_modules", "target", "dist", ".git"}


def load_policy():
    return json.loads(POLICY_PATH.read_text())


def walk(root, name):
    """Files called `name` under root, skipping dependency and build directories."""
    found = []
    for path in sorted(root.rglob(name)):
        if not SKIP_DIRS.intersection(path.relative_to(root).parts):
            found.append(path)
    return found


def read_json(path, errors, rule):
    try:
        return json.loads(path.read_text())
    except (OSError, ValueError) as exc:
        errors.append(f"[{rule}] {path}: cannot read as JSON ({exc})")
        return None


def top_level(text, key):
    """Value of a top-level `key: value` line of a simple YAML file, or None."""
    match = re.search(rf"^{re.escape(key)}:[ \t]*([^#\n]*?)[ \t]*(?:#.*)?$", text, re.MULTILINE)
    return match.group(1) if match else None


# (a) pnpm settings -----------------------------------------------------------------------------------------------

def check_pnpm_settings(root, policy):
    path = root / "pnpm-workspace.yaml"
    if not path.is_file():
        return ["[pnpm-settings] pnpm-workspace.yaml is missing"]
    text = path.read_text()
    errors = []
    if top_level(text, "onlyBuiltDependencies") != "[]":
        errors.append("[pnpm-settings] onlyBuiltDependencies must be exactly `[]` (install scripts stay blocked)")
    if top_level(text, "strictDepBuilds") != "true":
        errors.append("[pnpm-settings] strictDepBuilds must be `true`")
    if top_level(text, "blockExoticSubdeps") != "true":
        errors.append("[pnpm-settings] blockExoticSubdeps must be `true`")
    if top_level(text, "trustPolicy") != "no-downgrade":
        errors.append("[pnpm-settings] trustPolicy must be `no-downgrade`")
    age = top_level(text, "minimumReleaseAge")
    if age is None or not age.isdigit() or int(age) < policy["min_release_age"]:
        errors.append(f"[pnpm-settings] minimumReleaseAge must be at least {policy['min_release_age']}, found {age!r}")
    for glob in policy["workspace_globs"]:
        if not re.search(rf"^\s*-\s*['\"]?{re.escape(glob)}['\"]?\s*$", text, re.MULTILINE):
            errors.append(f"[pnpm-settings] workspace globs must include {glob}")
    for key in ("catalog", "catalogs", "overrides", "packageExtensions", "patchedDependencies", "onlyBuiltDependenciesFile",
                "neverBuiltDependencies", "dangerouslyAllowAllBuilds", "ignoredBuiltDependencies"):
        if top_level(text, key) is not None or re.search(rf"^{key}:", text, re.MULTILINE):
            errors.append(f"[pnpm-settings] `{key}` is not allowed in pnpm-workspace.yaml (ask DevOps)")
    return errors


# (b) exact versions ----------------------------------------------------------------------------------------------

def check_exact_versions(root, policy):
    manifests = walk(root, "package.json")
    errors = []
    loaded = {}
    for path in manifests:
        manifest = read_json(path, errors, "exact-versions")
        if manifest is not None:
            loaded[path] = manifest
    own = {m.get("name") for m in loaded.values() if m.get("name")}
    for path, manifest in loaded.items():
        rel = path.relative_to(root)
        for section in DEP_SECTIONS:
            for name, spec in (manifest.get(section) or {}).items():
                if SEMVER.match(spec):
                    continue
                if spec == "workspace:*" and name in own:
                    continue
                errors.append(f"[exact-versions] {rel}: {name}: {spec!r} is not an exact version ({section})")
        for key in ("overrides", "resolutions"):
            if manifest.get(key):
                errors.append(f"[exact-versions] {rel}: `{key}` is not allowed (ask DevOps)")
        pnpm = manifest.get("pnpm") or {}
        for key in pnpm:
            errors.append(f"[exact-versions] {rel}: `pnpm.{key}` is not allowed; pnpm settings live in pnpm-workspace.yaml")
        if rel == Path("package.json"):
            if manifest.get("private") is not True:
                errors.append("[exact-versions] package.json: the root must be `private: true`")
            if not re.search(r"\+sha\d+\.[0-9a-f]+$", manifest.get("packageManager", "")):
                errors.append("[exact-versions] package.json: packageManager must be pinned with its hash (pnpm@x.y.z+sha512.…)")
    return errors


# (c) Tauri configuration -----------------------------------------------------------------------------------------

def normalize_permission(entry):
    if isinstance(entry, str):
        return json.dumps(entry)
    return json.dumps(entry, sort_keys=True)


def check_tauri_config(root, policy):
    tauri_dir = root / "apps/desktop/src-tauri"
    errors = []
    conf_path = tauri_dir / "tauri.conf.json"
    conf = read_json(conf_path, errors, "tauri-config") if conf_path.is_file() else None
    if conf_path.is_file() is False:
        errors.append("[tauri-config] apps/desktop/src-tauri/tauri.conf.json is missing")
    if conf is not None:
        app = conf.get("app") or {}
        csp = (app.get("security") or {}).get("csp")
        if not isinstance(csp, str) or " ".join(csp.split()) != policy["csp"]:
            errors.append(f"[tauri-config] the CSP must equal the expected string exactly, found {csp!r}")
        if app.get("withGlobalTauri") is not False and "withGlobalTauri" in app:
            errors.append("[tauri-config] withGlobalTauri must be false")
        if "dangerousDisableAssetCspModification" in json.dumps(conf):
            errors.append("[tauri-config] dangerousDisableAssetCspModification must be absent")
        if re.search(r'"devtools"\s*:\s*true', json.dumps(conf)):
            errors.append("[tauri-config] devtools must not be enabled")
    cargo = tauri_dir / "Cargo.toml"
    if cargo.is_file() and re.search(r"\bdevtools\b", cargo.read_text()):
        errors.append("[tauri-config] the tauri `devtools` feature must not be enabled in release builds")
    cap_dir = tauri_dir / "capabilities"
    files = sorted(cap_dir.glob("*.json")) if cap_dir.is_dir() else []
    if not files:
        errors.append("[tauri-capabilities] no capability file in apps/desktop/src-tauri/capabilities")
    granted = set()
    for file in files:
        cap = read_json(file, errors, "tauri-capabilities")
        if cap is None:
            continue
        if cap.get("windows") != [policy["capability_window"]]:
            errors.append(f"[tauri-capabilities] {file.name}: windows must be exactly {[policy['capability_window']]}")
        if "remote" in cap:
            errors.append(f"[tauri-capabilities] {file.name}: `remote` capabilities are not allowed")
        granted.update(normalize_permission(p) for p in cap.get("permissions", []))
    expected = {normalize_permission(p) for p in policy["capabilities"]}
    for extra in sorted(granted - expected):
        errors.append(f"[tauri-capabilities] unexpected permission {extra}")
    for missing in sorted(expected - granted):
        errors.append(f"[tauri-capabilities] expected permission missing {missing}")
    return errors


# (d) banned plugins ----------------------------------------------------------------------------------------------

def check_banned_plugins(root, policy):
    names = "|".join(re.escape(p) for p in policy["banned_plugins"])
    errors = []
    cargo = root / "apps/desktop/src-tauri/Cargo.toml"
    if cargo.is_file():
        for match in re.finditer(rf"^\s*(?:\"?)tauri-plugin-({names})(?:\"?)\s*[=\.]", cargo.read_text(), re.MULTILINE):
            errors.append(f"[banned-plugins] Cargo.toml: tauri-plugin-{match.group(1)} is not allowed")
        for match in re.finditer(rf"^\s*\[[\w.\-]*tauri-plugin-({names})\]", cargo.read_text(), re.MULTILINE):
            errors.append(f"[banned-plugins] Cargo.toml: tauri-plugin-{match.group(1)} is not allowed")
    for path in walk(root, "package.json"):
        manifest = read_json(path, errors, "banned-plugins") or {}
        for section in DEP_SECTIONS:
            for name in manifest.get(section) or {}:
                if re.fullmatch(rf"@tauri-apps/plugin-({names})", name):
                    errors.append(f"[banned-plugins] {path.relative_to(root)}: {name} is not allowed")
    return errors


# (e) raw HTML ----------------------------------------------------------------------------------------------------

def check_raw_html(root, policy):
    errors = []
    for path in walk(root, "package.json"):
        manifest = read_json(path, errors, "raw-html") or {}
        for section in DEP_SECTIONS:
            for name in manifest.get(section) or {}:
                if name in policy["banned_packages"]:
                    errors.append(f"[raw-html] {path.relative_to(root)}: {name} is not allowed")
    sinks = re.compile("|".join(re.escape(s) for s in policy["html_sinks"]))
    exempt = tuple(policy["html_sink_exempt"])
    dirs = []
    for pattern in policy["source_dirs"]:
        dirs.extend(sorted(root.glob(pattern)))
    for directory in dirs:
        for file in sorted(directory.rglob("*")):
            rel = file.relative_to(root).as_posix()
            if not file.is_file() or file.suffix not in policy["source_suffixes"]:
                continue
            if SKIP_DIRS.intersection(file.relative_to(root).parts) or rel.startswith(exempt):
                continue
            for number, line in enumerate(file.read_text(errors="replace").splitlines(), 1):
                found = sinks.search(line)
                if found:
                    errors.append(f"[raw-html] {rel}:{number}: {found.group(0)} outside packages/brand")
    return errors


# (g) the gate files themselves ---------------------------------------------------------------------------------------

def check_gate_files(root, policy):
    errors = []
    for name in ("biome.json", "pnpm-workspace.yaml", "package.json"):
        if not (root / name).is_file():
            errors.append(f"[gate-files] {name} is missing (DevOps-owned gate file)")
    deny = root / "apps/desktop/src-tauri/deny.toml"
    if not deny.is_file():
        errors.append("[gate-files] apps/desktop/src-tauri/deny.toml is missing")
        return errors
    text = deny.read_text()
    found = sorted(
        (m.group(1), m.group(2))
        for m in re.finditer(r'\{\s*allow\s*=\s*\["([^"]+)"\],\s*crate\s*=\s*"([^"]+)"\s*\}', text)
    )
    expected = sorted((e["license"], e["crate"]) for e in policy["cargo_exceptions"])
    if found != expected:
        errors.append(f"[gate-files] deny.toml exceptions must be exactly the approved ones, found {found}")
    allow = re.search(r"^allow\s*=\s*\[([^\]]*)\]", text, re.MULTILINE)
    licenses = sorted(re.findall(r'"([^"]+)"', allow.group(1))) if allow else None
    if licenses != sorted(policy["cargo_allow"]):
        errors.append(f"[gate-files] deny.toml allow-list must be exactly {sorted(policy['cargo_allow'])}, found {licenses}")
    return errors


CHECKS = (
    check_gate_files,
    check_pnpm_settings,
    check_exact_versions,
    check_tauri_config,
    check_banned_plugins,
    check_raw_html,
)


def app_exists(root):
    """True once anything of the app is in the tree. The gate file apps/desktop/src-tauri/deny.toml does not count,
    and removing a single file (package.json, tauri.conf.json) cannot make the app disappear."""
    gate_files = {Path("apps/desktop/src-tauri/deny.toml")}
    for directory in (root / "apps", root / "packages"):
        if not directory.is_dir():
            continue
        for file in directory.rglob("*"):
            rel = file.relative_to(root)
            if file.is_file() and rel not in gate_files and not SKIP_DIRS.intersection(rel.parts):
                return True
    return False


def run(root, policy=None):
    """Returns the list of failures; empty when the app is absent or every assertion holds."""
    policy = policy or load_policy()
    if not app_exists(root):
        return None
    errors = []
    for check in CHECKS:
        errors.extend(check(root, policy))
    return errors


def main(argv):
    root = Path(argv[1]) if len(argv) > 1 else Path.cwd()
    errors = run(root)
    if errors is None:
        print("desktop gate checks: no app yet")
        return 0
    if errors:
        for line in errors:
            print(f"error: {line}", file=sys.stderr)
        print(f"desktop gate checks: {len(errors)} failure(s)", file=sys.stderr)
        return 1
    print("desktop gate checks (a)-(e): ok")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
