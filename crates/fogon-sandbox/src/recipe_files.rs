//! Reads the recipe files the shim wrote on the host (D85): `<home>/.fogon/run/recipes/<run id>.json`.
//! The files are outside every sandbox, but this reader trusts nothing: a file that is missing,
//! not a plain file, a link, bigger than 64 KiB, not JSON, not `fogon.recipe/v1`, for another run
//! or with an invalid field is no recipe (the run stays unknown). It never fails a collection and
//! never prints what it read.

use std::fs::{self, File};
use std::io::Read;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

use fogon_core::factory::domain::RemoteId;
use fogon_core::metrics::application::RecipeSource;
use fogon_core::metrics::domain::Recipe;
use serde_json::Value;

/// The schema this reader accepts.
const SCHEMA: &str = "fogon.recipe/v1";
/// The biggest recipe file it reads.
const MAX_BYTES: u64 = 64 * 1024;

/// The recipes under `<home>/.fogon/run/recipes`; with no home there are none.
pub struct RecipeFiles {
    dir: Option<PathBuf>,
}

impl RecipeFiles {
    /// The recipes of the host whose home is `home`.
    #[must_use]
    pub fn of_home(home: Option<&Path>) -> Self {
        Self {
            dir: home.map(|home| home.join(".fogon").join("run").join("recipes")),
        }
    }
}

impl RecipeSource for RecipeFiles {
    fn recipe(&self, run: &RemoteId) -> Option<Recipe> {
        let id = run.as_str();
        // The file is named after the run: only what the shim names a file after is looked up.
        let named_ok = !id.is_empty()
            && id.len() <= 64
            && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
        if !named_ok {
            return None;
        }
        let path = self.dir.as_ref()?.join(format!("{id}.json"));
        let bytes = read_plain_file(&path)?;
        parse(id, &bytes)
    }
}

/// The bytes of a regular file of at most 64 KiB, never through a link: the path is checked
/// without following links, then the opened file must be the same one.
fn read_plain_file(path: &Path) -> Option<Vec<u8>> {
    let before = fs::symlink_metadata(path).ok()?;
    if !before.file_type().is_file() || before.len() > MAX_BYTES {
        return None;
    }
    let file = File::open(path).ok()?;
    let opened = file.metadata().ok()?;
    if !opened.is_file() || (opened.dev(), opened.ino()) != (before.dev(), before.ino()) {
        return None;
    }
    let mut bytes = Vec::new();
    file.take(MAX_BYTES + 1).read_to_end(&mut bytes).ok()?;
    (bytes.len() as u64 <= MAX_BYTES).then_some(bytes)
}

fn text<'a>(value: &'a Value, field: &str) -> Option<&'a str> {
    value.get(field)?.as_str()
}

/// A field that is a string or null; a field that is missing or anything else is an error.
fn optional<'a>(value: &'a Value, field: &str) -> Result<Option<&'a str>, ()> {
    match value.get(field) {
        Some(Value::Null) => Ok(None),
        Some(Value::String(text)) => Ok(Some(text)),
        _ => Err(()),
    }
}

/// The recipe a file says, when it is the recipe of run `id`.
fn parse(id: &str, bytes: &[u8]) -> Option<Recipe> {
    let value: Value = serde_json::from_slice(bytes).ok()?;
    if text(&value, "schema")? != SCHEMA || text(&value, "run_id")? != id {
        return None;
    }
    // `serde_json` keeps object keys sorted, so this text is canonical.
    let toggles = value.get("toggles").filter(|t| t.is_object())?.to_string();
    Recipe::new(
        text(&value, "role")?,
        text(&value, "fogon_commit")?,
        (
            optional(&value, "role_md_sha256").ok()?,
            optional(&value, "policy_sha256").ok()?,
        ),
        optional(&value, "model").ok()?,
        &toggles,
    )
    .ok()
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::symlink;

    use serde_json::json;

    use super::*;

    const HASH: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

    fn body(run: &str) -> Value {
        json!({
            "schema": "fogon.recipe/v1", "run_id": run, "role": "developer",
            "started_at": "2026-12-09T12:00:00Z", "fogon_commit": "56a35f5",
            "fogon_version": "0.1.0", "role_md_sha256": HASH, "policy_sha256": null,
            "model": "sonnet", "toggles": {"b": 1, "a": {"y": true, "x": false}},
        })
    }

    struct Home {
        dir: tempfile::TempDir,
    }

    impl Home {
        fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            fs::create_dir_all(dir.path().join(".fogon/run/recipes")).unwrap();
            Self { dir }
        }

        fn file(&self, name: &str) -> PathBuf {
            self.dir.path().join(".fogon/run/recipes").join(name)
        }

        fn put(&self, run: &str, text: &str) {
            fs::write(self.file(&format!("{run}.json")), text).unwrap();
        }

        fn read(&self, run: &str) -> Option<Recipe> {
            RecipeFiles::of_home(Some(self.dir.path())).recipe(&RemoteId::new(run).unwrap())
        }
    }

    #[test]
    fn a_valid_recipe_is_read_with_its_toggles_in_canonical_form() {
        let home = Home::new();
        home.put("run-1", &body("run-1").to_string());
        let recipe = home.read("run-1").expect("recipe");
        assert_eq!(recipe.role, "developer");
        assert_eq!(recipe.fogon_commit, "56a35f5");
        assert_eq!(recipe.role_md_sha256.as_deref(), Some(HASH));
        assert_eq!(
            (recipe.policy_sha256, recipe.model.as_deref()),
            (None, Some("sonnet"))
        );
        assert_eq!(recipe.toggles, r#"{"a":{"x":false,"y":true},"b":1}"#);
    }

    #[test]
    fn a_missing_file_is_no_recipe() {
        assert_eq!(Home::new().read("run-1"), None);
        assert_eq!(
            RecipeFiles::of_home(Some(Path::new("/nonexistent")))
                .recipe(&RemoteId::new("r").unwrap()),
            None
        );
        assert_eq!(
            RecipeFiles::of_home(None).recipe(&RemoteId::new("r").unwrap()),
            None
        );
    }

    #[test]
    fn malformed_content_is_no_recipe() {
        let home = Home::new();
        let mut cases: Vec<(&str, String)> = vec![
            ("not json", "{{{".into()),
            ("a list", "[]".into()),
            ("empty", String::new()),
        ];
        let mut other = body("run-1");
        other["schema"] = json!("fogon.recipe/v2");
        cases.push(("another schema", other.to_string()));
        let mut stranger = body("run-1");
        stranger["run_id"] = json!("run-2");
        cases.push(("another run", stranger.to_string()));
        for (field, value) in [
            ("role", json!("Developer")),
            ("role", json!(7)),
            ("fogon_commit", json!("a b")),
            ("role_md_sha256", json!("short")),
            ("model", json!(["x"])),
            ("toggles", json!([1])),
            ("toggles", json!("{}")),
        ] {
            let mut wrong = body("run-1");
            wrong[field] = value;
            cases.push((field, wrong.to_string()));
        }
        let mut missing = body("run-1");
        missing.as_object_mut().unwrap().remove("fogon_commit");
        cases.push(("a missing field", missing.to_string()));
        for (what, text) in cases {
            home.put("run-1", &text);
            assert_eq!(home.read("run-1"), None, "{what}");
        }
    }

    #[test]
    fn a_file_over_64_kib_is_no_recipe() {
        let home = Home::new();
        let mut big = body("run-1");
        big["toggles"] = json!({"x": "y".repeat(70_000)});
        home.put("run-1", &big.to_string());
        assert_eq!(home.read("run-1"), None);
    }

    #[test]
    fn a_link_or_a_directory_is_no_recipe() {
        let home = Home::new();
        let elsewhere = home.dir.path().join("elsewhere.json");
        fs::write(&elsewhere, body("run-1").to_string()).unwrap();
        symlink(&elsewhere, home.file("run-1.json")).unwrap();
        assert_eq!(home.read("run-1"), None);
        fs::create_dir(home.file("run-2.json")).unwrap();
        assert_eq!(home.read("run-2"), None);
    }

    #[test]
    fn a_run_id_that_is_not_a_file_name_is_not_looked_up() {
        let home = Home::new();
        fs::write(
            home.dir.path().join(".fogon/run/escaped.json"),
            body("../escaped").to_string(),
        )
        .unwrap();
        assert_eq!(home.read("../escaped"), None);
        assert_eq!(home.read("a/b"), None);
    }
}
