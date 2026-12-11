"""Tests for check_architecture.violations with small fake workspaces.

Run: python3 -m unittest discover -s scripts
"""
import unittest

from check_architecture import unlisted, violations


def workspace(**crates):
    """crates: name -> list of (dependency, kind) pairs; kind None is a normal dependency."""
    packages = [
        {"id": name, "name": name, "dependencies": [{"name": d, "kind": k} for d, k in deps]}
        for name, deps in crates.items()
    ]
    return {"packages": packages, "workspace_members": list(crates)}


class ViolationsTest(unittest.TestCase):
    def test_the_intended_layout_passes(self):
        ws = workspace(**{
            "fogon-core": [("async-trait", None), ("thiserror", None), ("tokio", "dev")],
            "fogon-multica": [("fogon-core", None), ("reqwest", None)],
            "fogon-cli": [("fogon-core", None), ("fogon-multica", None), ("clap", None)],
        })
        self.assertEqual(violations(ws), [])

    def test_core_cannot_use_infrastructure_libraries(self):
        ws = workspace(**{"fogon-core": [("sqlx", None)]})
        self.assertEqual(len(violations(ws)), 1)
        self.assertIn("the core cannot depend on sqlx", violations(ws)[0])

    def test_core_cannot_depend_on_an_adapter(self):
        ws = workspace(**{"fogon-core": [("fogon-multica", None)], "fogon-multica": []})
        self.assertIn("fogon-core: the core cannot depend on fogon-multica", violations(ws))

    def test_adapters_cannot_depend_on_each_other(self):
        ws = workspace(**{"fogon-core": [], "fogon-sqlite": [], "fogon-multica": [("fogon-sqlite", None)]})
        self.assertEqual(violations(ws), ["fogon-multica: an adapter cannot depend on another adapter (fogon-sqlite)"])

    def test_nobody_depends_on_an_entry_point(self):
        ws = workspace(**{"fogon-core": [], "fogon-cli": [], "fogon-multica": [("fogon-cli", None)]})
        self.assertEqual(violations(ws), ["fogon-multica: depends on the entry point fogon-cli"])

    def test_workspace_crates_are_named_fogon(self):
        ws = workspace(**{"fogon-core": [], "helpers": []})
        self.assertEqual(violations(ws), ["helpers: workspace crates must be named fogon-* or brasa-*"])

    def test_dev_dependencies_are_not_checked(self):
        ws = workspace(**{"fogon-core": [("sqlx", "dev")]})
        self.assertEqual(violations(ws), [])


class CompositionTest(unittest.TestCase):
    def test_the_composition_crate_wires_the_core_to_adapters_for_the_entry_points(self):
        ws = workspace(**{
            "fogon-core": [("async-trait", None)],
            "fogon-sqlite": [("fogon-core", None), ("sqlx", None)],
            "fogon-app": [("fogon-core", None), ("fogon-sqlite", None), ("uuid", None)],
            "fogon-cli": [("fogon-core", None), ("fogon-app", None)],
            "fogon-daemon": [("fogon-core", None), ("fogon-app", None)],
        })
        self.assertEqual(violations(ws), [])

    def test_only_entry_points_depend_on_the_composition_crate(self):
        ws = workspace(**{"fogon-core": [], "fogon-app": [], "fogon-sqlite": [("fogon-app", None)]})
        self.assertEqual(violations(ws), ["fogon-sqlite: only an entry point may depend on the composition crate fogon-app"])
        ws = workspace(**{"fogon-core": [("fogon-app", None)], "fogon-app": []})
        self.assertIn("fogon-core: only an entry point may depend on the composition crate fogon-app", violations(ws))

    def test_the_composition_crate_never_depends_on_an_entry_point(self):
        ws = workspace(**{"fogon-core": [], "fogon-cli": [], "fogon-app": [("fogon-cli", None)]})
        self.assertEqual(violations(ws), ["fogon-app: depends on the entry point fogon-cli"])

    def test_adapters_still_never_depend_on_each_other_next_to_the_composition_crate(self):
        ws = workspace(**{"fogon-core": [], "fogon-sqlite": [], "fogon-multica": [("fogon-sqlite", None)], "fogon-app": [("fogon-sqlite", None), ("fogon-multica", None)]})
        self.assertEqual(violations(ws), ["fogon-multica: an adapter cannot depend on another adapter (fogon-sqlite)"])

    def test_the_launcher_is_an_adapter_that_the_composition_crate_may_wire(self):
        ws = workspace(**{
            "fogon-core": [("async-trait", None)],
            "fogon-launcher": [("fogon-core", None), ("tokio", None)],
            "fogon-claude-code": [("fogon-core", None)],
            "fogon-app": [("fogon-core", None), ("fogon-launcher", None), ("fogon-claude-code", None)],
            "fogon-cli": [("fogon-core", None), ("fogon-app", None), ("fogon-launcher", None)],
        })
        self.assertEqual(violations(ws), [])
        ws = workspace(**{"fogon-core": [], "fogon-claude-code": [], "fogon-launcher": [("fogon-claude-code", None)]})
        self.assertEqual(violations(ws), ["fogon-launcher: an adapter cannot depend on another adapter (fogon-claude-code)"])

    def test_the_core_still_adds_no_external_dependency(self):
        ws = workspace(**{"fogon-core": [("tokio", None)], "fogon-app": [("fogon-core", None)]})
        self.assertIn("the core cannot depend on tokio", violations(ws)[0])


class BrasaTest(unittest.TestCase):
    def test_the_intended_layout_passes(self):
        ws = workspace(**{
            "fogon-core": [],
            "brasa-core": [("async-trait", None), ("serde", None), ("thiserror", None), ("tokio", "dev")],
            "brasa-sqlite": [("brasa-core", None), ("sqlx", None)],
            "brasa-cli": [("brasa-core", None), ("brasa-sqlite", None)],
            "fogon-brasa": [("fogon-core", None), ("brasa-core", None), ("brasa-sqlite", None)],
        })
        self.assertEqual(violations(ws), [])

    def test_brasa_never_depends_on_fogon(self):
        ws = workspace(**{"fogon-core": [], "brasa-core": [], "brasa-sqlite": [("brasa-core", None), ("fogon-core", None)]})
        self.assertEqual(violations(ws), ["brasa-sqlite: Brasa cannot depend on Fogón (fogon-core)"])

    def test_brasa_core_stays_pure(self):
        ws = workspace(**{"brasa-core": [("sqlx", None)], "brasa-sqlite": []})
        self.assertIn("the core cannot depend on sqlx", violations(ws)[0])
        ws = workspace(**{"brasa-core": [("brasa-sqlite", None)], "brasa-sqlite": []})
        self.assertEqual(violations(ws), ["brasa-core: the core cannot depend on brasa-sqlite"])

    def test_brasa_adapters_cannot_depend_on_each_other(self):
        ws = workspace(**{"brasa-core": [], "brasa-sqlite": [], "brasa-mcp": [("brasa-sqlite", None)]})
        self.assertEqual(violations(ws), ["brasa-mcp: an adapter cannot depend on another adapter (brasa-sqlite)"])

    def test_fogon_core_cannot_use_brasa(self):
        ws = workspace(**{"fogon-core": [("brasa-core", None)], "brasa-core": []})
        self.assertEqual(violations(ws), ["fogon-core: the core cannot depend on brasa-core"])


    def test_only_a_fogon_entry_point_wraps_brasa_cli(self):
        ws = workspace(**{"fogon-core": [], "brasa-cli": [], "fogon-cli": [("brasa-cli", None)]})
        self.assertEqual(violations(ws), [])
        ws = workspace(**{"fogon-core": [], "brasa-cli": [], "fogon-brasa": [("brasa-cli", None)]})
        self.assertEqual(violations(ws), ["fogon-brasa: only an entry point may wrap brasa-cli"])


class UnlistedTest(unittest.TestCase):
    def test_a_crate_outside_the_members_is_reported(self):
        metadata = {"packages": [{"id": "a", "manifest_path": "/w/crates/fogon-core/Cargo.toml"}], "workspace_members": ["a"]}
        manifests = ["/w/crates/fogon-core/Cargo.toml", "/w/crates/helpers/Cargo.toml"]
        self.assertEqual(unlisted(metadata, manifests), ["/w/crates/helpers/Cargo.toml: a crate outside the workspace members"])


if __name__ == "__main__":
    unittest.main()
