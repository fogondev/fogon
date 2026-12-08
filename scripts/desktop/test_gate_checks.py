import json
import tempfile
import unittest
from pathlib import Path

import gate_checks as gate

POLICY = gate.load_policy()

WORKSPACE = """packages:
  - 'apps/*'
  - 'packages/*'
onlyBuiltDependencies: []
strictDepBuilds: true
minimumReleaseAge: 10080
blockExoticSubdeps: true
trustPolicy: no-downgrade
"""


REPO = Path(__file__).resolve().parents[2]
DENY = (REPO / "apps/desktop/src-tauri/deny.toml").read_text()


def good_files():
    return {
        "biome.json": "{}",
        "apps/desktop/src-tauri/deny.toml": DENY,
        "pnpm-workspace.yaml": WORKSPACE,
        "package.json": json.dumps({"name": "fogon-app", "private": True, "packageManager": "pnpm@10.1.0+sha512.abc123"}),
        "apps/desktop/package.json": json.dumps(
            {"name": "desktop", "dependencies": {"react": "19.0.0", "ui": "workspace:*"}, "devDependencies": {"vite": "8.4.2"}}
        ),
        "packages/ui/package.json": json.dumps({"name": "ui", "dependencies": {"clsx": "2.1.1"}}),
        "apps/desktop/src-tauri/tauri.conf.json": json.dumps(
            {"app": {"withGlobalTauri": False, "security": {"csp": POLICY["csp"]}}}
        ),
        "apps/desktop/src-tauri/capabilities/main.json": json.dumps(
            {"identifier": "main", "windows": ["main"], "permissions": POLICY["capabilities"]}
        ),
        "apps/desktop/src-tauri/Cargo.toml": '[dependencies]\ntauri = "2"\ntauri-plugin-notification = "2"\n',
        "apps/desktop/src/main.tsx": "export const a = 1;\n",
        "packages/chat-ui/src/view.tsx": "export const b = 2;\n",
        "packages/brand/src/mark.tsx": "export const c = <svg dangerouslySetInnerHTML={{ __html: s }} />;\n",
    }


class GateChecksTest(unittest.TestCase):
    def run_files(self, files, drop=()):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            for rel, content in files.items():
                if rel in drop:
                    continue
                path = root / rel
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_text(content)
            return gate.run(root, POLICY)

    def assertFails(self, files, rule, drop=()):
        errors = self.run_files(files, drop)
        self.assertTrue(any(rule in e for e in errors), f"expected a failure mentioning {rule!r}, got {errors}")

    def test_good_app_passes(self):
        self.assertEqual(self.run_files(good_files()), [])

    def test_no_app_yet_passes(self):
        with tempfile.TemporaryDirectory() as tmp:
            self.assertIsNone(gate.run(Path(tmp), POLICY))

    def test_the_real_gate_files_satisfy_the_checks(self):
        files = good_files()
        for name in ("pnpm-workspace.yaml", "package.json", "biome.json"):
            files[name] = (REPO / name).read_text()
        self.assertEqual(self.run_files(files), [])

    def test_only_the_gate_files_is_still_no_app_yet(self):
        files = {k: v for k, v in good_files().items() if k in ("biome.json", "pnpm-workspace.yaml", "package.json", "apps/desktop/src-tauri/deny.toml")}
        self.assertIsNone(self.run_files(files))

    def test_deleting_package_json_does_not_hide_the_app(self):
        files = good_files()
        errors = self.run_files(files, drop=("apps/desktop/package.json", "pnpm-workspace.yaml"))
        self.assertTrue(errors and any("pnpm-workspace.yaml is missing" in e for e in errors), errors)

    def test_missing_gate_files(self):
        self.assertFails(good_files(), "biome.json is missing", drop=("biome.json",))
        self.assertFails(good_files(), "deny.toml is missing", drop=("apps/desktop/src-tauri/deny.toml",))

    def test_deny_toml_extra_exception_or_license(self):
        files = good_files()
        files["apps/desktop/src-tauri/deny.toml"] = DENY.replace(
            "exceptions = [", 'exceptions = [\n    { allow = ["GPL-3.0"], crate = "evil" },'
        )
        self.assertFails(files, "exceptions must be exactly")
        files["apps/desktop/src-tauri/deny.toml"] = DENY.replace('allow = ["MIT",', 'allow = ["GPL-3.0", "MIT",', 1)
        self.assertFails(files, "allow-list must be exactly")

    def test_loosened_minimum_release_age(self):
        files = good_files()
        files["pnpm-workspace.yaml"] = WORKSPACE.replace("10080", "60")
        self.assertFails(files, "minimumReleaseAge")
        # The previous one-day value (D79 before the amendment) is now a failure too.
        files["pnpm-workspace.yaml"] = WORKSPACE.replace("10080", "1440")
        self.assertFails(files, "minimumReleaseAge")
        files["pnpm-workspace.yaml"] = WORKSPACE.replace("10080", "20160")
        self.assertEqual(self.run_files({**good_files(), "pnpm-workspace.yaml": files["pnpm-workspace.yaml"]}), [])

    def test_missing_minimum_release_age(self):
        files = good_files()
        files["pnpm-workspace.yaml"] = WORKSPACE.replace("minimumReleaseAge: 10080\n", "")
        self.assertFails(files, "minimumReleaseAge")

    def test_non_empty_only_built_dependencies(self):
        for value in ("onlyBuiltDependencies:\n  - esbuild", "onlyBuiltDependencies: [esbuild]"):
            files = good_files()
            files["pnpm-workspace.yaml"] = WORKSPACE.replace("onlyBuiltDependencies: []", value)
            self.assertFails(files, "onlyBuiltDependencies")

    def test_strict_dep_builds_off(self):
        files = good_files()
        files["pnpm-workspace.yaml"] = WORKSPACE.replace("strictDepBuilds: true", "strictDepBuilds: false")
        self.assertFails(files, "strictDepBuilds")

    def test_exotic_subdeps_and_trust_policy_cannot_be_dropped(self):
        for line, rule in (
            ("blockExoticSubdeps: true\n", "blockExoticSubdeps"),
            ("trustPolicy: no-downgrade\n", "trustPolicy"),
        ):
            files = good_files()
            files["pnpm-workspace.yaml"] = WORKSPACE.replace(line, "")
            self.assertFails(files, rule)
        files = good_files()
        files["pnpm-workspace.yaml"] = WORKSPACE.replace("blockExoticSubdeps: true", "blockExoticSubdeps: false")
        self.assertFails(files, "blockExoticSubdeps")
        files["pnpm-workspace.yaml"] = WORKSPACE.replace("no-downgrade", "off")
        self.assertFails(files, "trustPolicy")

    def test_missing_workspace_file(self):
        self.assertFails(good_files(), "pnpm-workspace.yaml is missing", drop=("pnpm-workspace.yaml",))

    def test_catalog_and_overrides_are_refused(self):
        for extra in ("catalog:\n  react: ^19.0.0\n", "overrides:\n  foo: ^1.0.0\n"):
            files = good_files()
            files["pnpm-workspace.yaml"] = WORKSPACE + extra
            self.assertFails(files, "not allowed in pnpm-workspace.yaml")

    def test_caret_range(self):
        files = good_files()
        files["packages/ui/package.json"] = json.dumps({"name": "ui", "dependencies": {"clsx": "^1.0.0"}})
        self.assertFails(files, "not an exact version")

    def test_tilde_star_latest_git_file_catalog_npm_alias(self):
        for spec in ("~1.0.0", "*", "latest", "git+https://x/y.git", "file:../x", "catalog:", "npm:other@1.0.0", ">=1.0.0"):
            files = good_files()
            files["packages/ui/package.json"] = json.dumps({"name": "ui", "devDependencies": {"clsx": spec}})
            self.assertFails(files, "not an exact version")

    def test_workspace_link_to_an_outside_package_is_refused(self):
        files = good_files()
        files["packages/ui/package.json"] = json.dumps({"name": "ui", "dependencies": {"left-pad": "workspace:*"}})
        self.assertFails(files, "not an exact version")

    def test_package_json_overrides(self):
        files = good_files()
        files["package.json"] = json.dumps(
            {"name": "r", "private": True, "packageManager": "pnpm@10.1.0+sha512.abc", "pnpm": {"overrides": {"a": "^1"}}}
        )
        self.assertFails(files, "pnpm.overrides")

    def test_root_must_be_private_and_pin_the_package_manager_hash(self):
        files = good_files()
        files["package.json"] = json.dumps({"name": "r", "packageManager": "pnpm@10.1.0"})
        errors = self.run_files(files)
        self.assertTrue(any("private" in e for e in errors) and any("hash" in e for e in errors), errors)

    def test_csp_with_one_more_source(self):
        files = good_files()
        csp = POLICY["csp"].replace("img-src 'self' data:", "img-src 'self' data: https://cdn.example.com")
        files["apps/desktop/src-tauri/tauri.conf.json"] = json.dumps({"app": {"security": {"csp": csp}}})
        self.assertFails(files, "CSP")

    def test_missing_csp(self):
        files = good_files()
        files["apps/desktop/src-tauri/tauri.conf.json"] = json.dumps({"app": {}})
        self.assertFails(files, "CSP")

    def test_with_global_tauri_true(self):
        files = good_files()
        files["apps/desktop/src-tauri/tauri.conf.json"] = json.dumps(
            {"app": {"withGlobalTauri": True, "security": {"csp": POLICY["csp"]}}}
        )
        self.assertFails(files, "withGlobalTauri")

    def test_dangerous_csp_modification_and_devtools(self):
        conf = {"app": {"security": {"csp": POLICY["csp"], "dangerousDisableAssetCspModification": True}}}
        files = good_files()
        files["apps/desktop/src-tauri/tauri.conf.json"] = json.dumps(conf)
        self.assertFails(files, "dangerousDisableAssetCspModification")
        conf = {"app": {"security": {"csp": POLICY["csp"]}, "windows": [{"devtools": True}]}}
        files["apps/desktop/src-tauri/tauri.conf.json"] = json.dumps(conf)
        self.assertFails(files, "devtools")
        files = good_files()
        files["apps/desktop/src-tauri/Cargo.toml"] = 'tauri = { version = "2", features = ["devtools"] }\n'
        self.assertFails(files, "devtools")

    def test_extra_capability(self):
        files = good_files()
        extra = POLICY["capabilities"] + ["core:default"]
        files["apps/desktop/src-tauri/capabilities/main.json"] = json.dumps(
            {"identifier": "main", "windows": ["main"], "permissions": extra}
        )
        self.assertFails(files, "unexpected permission")

    def test_widened_opener_scope_and_missing_capability(self):
        files = good_files()
        widened = [p for p in POLICY["capabilities"] if isinstance(p, str)] + [
            {"identifier": "opener:allow-open-url", "allow": [{"url": "https://*"}, {"url": "http://*"}]}
        ]
        files["apps/desktop/src-tauri/capabilities/main.json"] = json.dumps(
            {"identifier": "main", "windows": ["main"], "permissions": widened}
        )
        errors = self.run_files(files)
        self.assertTrue(any("unexpected permission" in e for e in errors) and any("missing" in e for e in errors), errors)

    def test_second_capability_file_and_other_window(self):
        files = good_files()
        files["apps/desktop/src-tauri/capabilities/extra.json"] = json.dumps(
            {"identifier": "extra", "windows": ["*"], "permissions": ["core:default"]}
        )
        errors = self.run_files(files)
        self.assertTrue(any("windows must be" in e for e in errors), errors)

    def test_banned_tauri_plugins(self):
        for plugin in ("shell", "log", "fs", "http", "process", "updater"):
            files = good_files()
            files["apps/desktop/src-tauri/Cargo.toml"] = f'[dependencies]\ntauri-plugin-{plugin} = "2"\n'
            self.assertFails(files, f"tauri-plugin-{plugin}")
        files = good_files()
        files["apps/desktop/src-tauri/Cargo.toml"] = '[dependencies.tauri-plugin-shell]\nversion = "2"\n'
        self.assertFails(files, "tauri-plugin-shell")
        files = good_files()
        files["apps/desktop/package.json"] = json.dumps({"name": "desktop", "dependencies": {"@tauri-apps/plugin-shell": "2.0.0"}})
        self.assertFails(files, "@tauri-apps/plugin-shell")

    # B6: files Tauri merges or loads besides tauri.conf.json and capabilities/*.json
    def test_platform_and_alternate_config_files_are_refused(self):
        for name in ("tauri.linux.conf.json", "tauri.macos.conf.json", "tauri.windows.conf.json", "tauri.conf.json5", "Tauri.toml", "tauri.android.conf.json"):
            files = good_files()
            files[f"apps/desktop/src-tauri/{name}"] = "{}"
            self.assertFails(files, "alternate or platform Tauri config")

    def test_capability_files_other_than_top_level_json_are_refused(self):
        for name in ("extra.toml", "extra.json5", "nested/extra.json", "extra"):
            files = good_files()
            files[f"apps/desktop/src-tauri/capabilities/{name}"] = "x"
            self.assertFails(files, "only capabilities/*.json files are allowed")

    def test_inline_capabilities_are_refused(self):
        files = good_files()
        conf = {"app": {"security": {"csp": POLICY["csp"], "capabilities": [{"identifier": "x", "windows": ["main"], "permissions": ["core:default"]}]}}}
        files["apps/desktop/src-tauri/tauri.conf.json"] = json.dumps(conf)
        self.assertFails(files, "inline app.security.capabilities")

    def test_empty_inline_capabilities_are_fine(self):
        files = good_files()
        files["apps/desktop/src-tauri/tauri.conf.json"] = json.dumps({"app": {"security": {"csp": POLICY["csp"], "capabilities": []}}})
        self.assertEqual(self.run_files(files), [])

    def test_custom_capabilities_path_in_rust_is_refused(self):
        files = good_files()
        files["apps/desktop/src-tauri/build.rs"] = 'fn main() { Attributes::new().capabilities_path_pattern("x/*"); }\n'
        self.assertFails(files, "custom capabilities path")

    # B7: renamed dependency, lockfile, brand lookalike
    def test_renamed_banned_plugin_dependency(self):
        files = good_files()
        files["apps/desktop/src-tauri/Cargo.toml"] = '[dependencies]\nfiles = { package = "tauri-plugin-fs", version = "2" }\n'
        self.assertFails(files, "tauri-plugin-fs")

    def test_banned_plugin_in_cargo_lock_and_pnpm_lock(self):
        files = good_files()
        files["apps/desktop/src-tauri/Cargo.lock"] = '[[package]]\nname = "tauri-plugin-shell"\nversion = "2.0.0"\n'
        self.assertFails(files, "tauri-plugin-shell")
        files = good_files()
        files["pnpm-lock.yaml"] = "packages:\n  '@tauri-apps/plugin-http@2.0.0':\n    resolution: {}\n"
        self.assertFails(files, "@tauri-apps/plugin-http")

    def test_similarly_named_crate_is_not_a_banned_plugin(self):
        files = good_files()
        files["apps/desktop/src-tauri/Cargo.toml"] = '[dependencies]\ntauri-plugin-notification = "2"\ntauri-plugin-fsx = "1"\n'
        self.assertEqual(self.run_files(files), [])

    def test_brand_lookalike_directory_is_not_exempt(self):
        files = good_files()
        files["packages/brand-kit/src/x.tsx"] = "el.innerHTML = x;\n"
        self.assertFails(files, "packages/brand-kit/src/x.tsx:1")

    # B8: install-time code and settings
    def test_pnpmfile_and_npmrc_are_refused(self):
        for name in (".pnpmfile.cjs", ".pnpmfile.mjs", "apps/desktop/.pnpmfile.cjs", ".npmrc", "packages/ui/.npmrc"):
            files = good_files()
            files[name] = "module.exports = {};\n"
            self.assertFails(files, "is not allowed (install hooks")

    def test_pnpmfile_settings_and_unknown_keys_are_refused(self):
        for extra in ("pnpmfile: .pnpmfile.cjs\n", "globalPnpmfile: x.cjs\n", "patchedDependencies:\n  a: p.patch\n", "registry: https://evil.example\n"):
            files = good_files()
            files["pnpm-workspace.yaml"] = WORKSPACE + extra
            self.assertFails(files, "is not allowed in pnpm-workspace.yaml")

    def test_duplicate_setting_is_refused(self):
        files = good_files()
        files["pnpm-workspace.yaml"] = WORKSPACE + "minimumReleaseAge: 1\n"
        self.assertFails(files, "appears more than once")

    def test_nested_pnpm_workspace_file_is_refused(self):
        files = good_files()
        files["apps/desktop/pnpm-workspace.yaml"] = WORKSPACE
        self.assertFails(files, "apps/desktop/pnpm-workspace.yaml is not allowed")

    # N5: deny.toml is parsed as TOML and closed against extra keys
    def test_deny_toml_clarify_skip_ignore_are_refused(self):
        for extra, rule in (
            ('\n[licenses.clarify]\n', "clarify"),
            ('\n[bans]\nskip = ["x"]\nwildcards = "deny"\n', "skip"),
        ):
            files = good_files()
            files["apps/desktop/src-tauri/deny.toml"] = DENY + extra
            errors = self.run_files(files)
            self.assertTrue(errors, rule)
        files = good_files()
        files["apps/desktop/src-tauri/deny.toml"] = DENY.replace("ignore = []", 'ignore = ["RUSTSEC-2020-0001"]')
        self.assertFails(files, "ignore must be")
        files["apps/desktop/src-tauri/deny.toml"] = DENY.replace('unknown-git = "deny"', 'unknown-git = "allow"')
        self.assertFails(files, "unknown-git must be")

    def test_deny_toml_exception_order_and_spacing_do_not_matter(self):
        files = good_files()
        files["apps/desktop/src-tauri/deny.toml"] = DENY.replace("{ allow", "{allow").replace("]  }", "] }")
        self.assertEqual(self.run_files(files), [])
        # The exception list in another order is the same set.
        start = DENY.index("exceptions = [")
        end = DENY.index("]\n", DENY.index("target-lexicon")) + 2
        block = DENY[start:end].splitlines()
        reordered = "\n".join([block[0], *reversed(block[1:-1]), block[-1]]) + "\n"
        files["apps/desktop/src-tauri/deny.toml"] = DENY[:start] + reordered + DENY[end:]
        self.assertEqual(self.run_files(files), [])

    def test_notification_plugin_is_allowed(self):
        self.assertEqual(self.run_files(good_files()), [])

    def test_rehype_raw(self):
        files = good_files()
        files["packages/chat-ui/package.json"] = json.dumps({"name": "chat-ui", "dependencies": {"rehype-raw": "7.0.0"}})
        self.assertFails(files, "rehype-raw")

    def test_inner_html_assignment_in_chat_ui(self):
        for sink in ("el.innerHTML = x;", "el.outerHTML = x;", "el.insertAdjacentHTML('beforeend', x);", "<div dangerouslySetInnerHTML={{ __html: x }} />"):
            files = good_files()
            files["packages/chat-ui/src/view.tsx"] = sink + "\n"
            self.assertFails(files, "outside packages/brand")

    def test_sink_in_the_app_itself(self):
        files = good_files()
        files["apps/desktop/src/main.tsx"] = "document.body.innerHTML = '';\n"
        self.assertFails(files, "apps/desktop/src/main.tsx:1")

    def test_brand_may_use_the_sink(self):
        # packages/brand/src/mark.tsx in the good app uses dangerouslySetInnerHTML.
        self.assertEqual(self.run_files(good_files()), [])


if __name__ == "__main__":
    unittest.main()
