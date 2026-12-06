//! The seed: the JSON file that gives the emulator its initial state (`Seed` in
//! `.fogon/contracts/multica-emulator.yaml`), with every rule checked and every problem reported.

use std::collections::{HashMap, HashSet};
use std::fmt;
use std::path::Path;

use serde_json::{Map, Value, json};

use crate::ids::is_uuid;

type Object = Map<String, Value>;

/// Every problem found in a seed, one line each, naming the JSON path (never a value).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SeedErrors(Vec<String>);

impl SeedErrors {
    /// One line per problem, like `seed: agents[2].id: not a UUID`.
    #[must_use]
    pub fn lines(&self) -> &[String] {
        &self.0
    }
}

impl fmt::Display for SeedErrors {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0.join("\n"))
    }
}

impl std::error::Error for SeedErrors {}

/// A validated seed.
#[derive(Debug, Clone)]
pub struct Seed {
    pub(crate) token: String,
    /// Everything but the token, with the defaults filled in, in the shape of the state dump.
    pub(crate) doc: Object,
}

impl Seed {
    /// Parses and validates a seed.
    ///
    /// # Errors
    ///
    /// Returns every problem found, not only the first.
    pub fn from_json(text: &str) -> Result<Self, SeedErrors> {
        let root: Value = serde_json::from_str(text)
            .map_err(|_| SeedErrors(vec!["seed: not valid JSON".to_owned()]))?;
        let Value::Object(root) = root else {
            return Err(SeedErrors(vec!["seed: not a JSON object".to_owned()]));
        };
        let mut check = Check::default();
        let token = check.token(&root);
        let doc = check.document(&root);
        if check.errors.is_empty() {
            Ok(Self { token, doc })
        } else {
            Err(SeedErrors(check.errors))
        }
    }

    /// Reads, parses and validates a seed file.
    ///
    /// # Errors
    ///
    /// Returns the problems found, or one line when the file cannot be read.
    pub fn from_file(path: &Path) -> Result<Self, SeedErrors> {
        let text = std::fs::read_to_string(path)
            .map_err(|_| SeedErrors(vec!["seed: cannot read the file".to_owned()]))?;
        Self::from_json(&text)
    }
}

const TOP_LEVEL: [&str; 11] = [
    "token",
    "server_version",
    "clock",
    "workspace",
    "other_workspaces",
    "statuses",
    "runtimes",
    "agents",
    "workflows",
    "projects",
    "resources",
];

#[derive(Default)]
struct Check {
    errors: Vec<String>,
    ids: HashSet<String>,
}

impl Check {
    fn bad(&mut self, path: &str, what: &str) {
        self.errors.push(format!("seed: {path}: {what}"));
    }

    fn token(&mut self, root: &Object) -> String {
        match root.get("token").and_then(Value::as_str) {
            Some(text)
                if (1..=256).contains(&text.len())
                    && text.bytes().all(|b| (0x21..=0x7e).contains(&b)) =>
            {
                text.to_owned()
            }
            _ => {
                self.bad("token", "must be 1 to 256 visible ASCII characters");
                String::new()
            }
        }
    }

    /// An `id` that is a UUID, unique across the whole seed.
    fn id(&mut self, path: &str, item: &Object) -> String {
        let at = format!("{path}.id");
        match item.get("id").and_then(Value::as_str) {
            Some(id) if is_uuid(id) => {
                if !self.ids.insert(id.to_owned()) {
                    self.bad(&at, "duplicate ID");
                }
                id.to_owned()
            }
            _ => {
                self.bad(&at, "not a UUID");
                String::new()
            }
        }
    }

    fn text(&mut self, path: &str, item: &Object, key: &str) {
        if !item.get(key).is_some_and(Value::is_string) {
            self.bad(&format!("{path}.{key}"), "must be a string");
        }
    }

    /// The objects of an array field (empty when absent), each with its path.
    fn objects<'a>(&mut self, root: &'a Object, key: &str) -> Vec<(String, &'a Object)> {
        let Some(value) = root.get(key) else {
            return Vec::new();
        };
        let Some(list) = value.as_array() else {
            self.bad(key, "not an array");
            return Vec::new();
        };
        let mut found = Vec::new();
        for (at, item) in list.iter().enumerate() {
            match item.as_object() {
                Some(object) => found.push((format!("{key}[{at}]"), object)),
                None => self.bad(&format!("{key}[{at}]"), "not an object"),
            }
        }
        found
    }

    fn document(&mut self, root: &Object) -> Object {
        for key in root.keys().filter(|key| !TOP_LEVEL.contains(&key.as_str())) {
            self.bad(&crate::ids::escape(key.as_bytes()), "unknown field");
        }
        let mut doc = Object::new();
        for key in ["server_version", "clock"] {
            if let Some(value) = root.get(key) {
                if !value.is_string() {
                    self.bad(key, "must be a string");
                }
                doc.insert(key.to_owned(), value.clone());
            }
        }
        doc.entry("clock").or_insert(json!("2026-01-01T00:00:00Z"));
        doc.insert("workspace".to_owned(), self.workspace(root));
        let others = self.objects(root, "other_workspaces");
        for (path, item) in &others {
            self.id(path, item);
            self.nonempty_slug(path, item);
        }
        let statuses = self.statuses(root);
        let runtimes = self.objects(root, "runtimes");
        let mut runtime_ids = HashSet::new();
        for (path, item) in &runtimes {
            runtime_ids.insert(self.id(path, item));
            for key in ["name", "provider", "runtime_mode", "status"] {
                self.text(path, item, key);
            }
        }
        let agents = self.objects(root, "agents");
        let mut agent_ids = HashSet::new();
        for (path, item) in &agents {
            agent_ids.insert(self.id(path, item));
            self.text(path, item, "name");
            if !item
                .get("runtime_id")
                .and_then(Value::as_str)
                .is_some_and(|id| runtime_ids.contains(id))
            {
                self.bad(&format!("{path}.runtime_id"), "not a seeded runtime");
            }
        }
        let (workflows, projects, project_ids) =
            self.workflows_and_projects(root, &statuses, &agent_ids);
        let resources = self.resources(root, &project_ids);
        doc.insert("other_workspaces".to_owned(), list(&others));
        doc.insert("statuses".to_owned(), Value::Array(statuses.1));
        doc.insert("runtimes".to_owned(), list(&runtimes));
        doc.insert("agents".to_owned(), list(&agents));
        doc.insert("workflows".to_owned(), workflows);
        doc.insert("projects".to_owned(), projects);
        doc.insert("resources".to_owned(), resources);
        doc
    }

    /// Workflows (without `project_ids`, which the emulator derives), projects and the project IDs.
    fn workflows_and_projects(
        &mut self,
        root: &Object,
        statuses: &(HashSet<String>, Vec<Value>),
        agents: &HashSet<String>,
    ) -> (Value, Value, HashSet<String>) {
        let workflows = self.objects(root, "workflows");
        let workflow_ids: HashSet<String> = workflows
            .iter()
            .map(|(path, item)| self.id(path, item))
            .collect();
        for (path, item) in &workflows {
            self.workflow(path, item, statuses, agents);
        }
        let projects = self.objects(root, "projects");
        let mut bound: HashMap<&str, HashSet<String>> = HashMap::new();
        let mut project_ids = HashSet::new();
        for (path, item) in &projects {
            let id = self.id(path, item);
            self.text(path, item, "title");
            match item.get("workflow_id") {
                None | Some(Value::Null) => {}
                Some(Value::String(flow)) if workflow_ids.contains(flow) => {
                    bound.entry(flow).or_default().insert(id.clone());
                }
                Some(_) => self.bad(&format!("{path}.workflow_id"), "not a seeded workflow"),
            }
            project_ids.insert(id);
        }
        for (path, item) in &workflows {
            self.project_ids(path, item, &bound);
        }
        let derived = workflows.iter().map(|(_, item)| {
            let mut flow = (*item).clone();
            flow.remove("project_ids");
            Value::Object(flow)
        });
        (
            Value::Array(derived.collect()),
            list(&projects),
            project_ids,
        )
    }

    fn nonempty_slug(&mut self, path: &str, item: &Object) {
        if item
            .get("slug")
            .and_then(Value::as_str)
            .is_none_or(str::is_empty)
        {
            self.bad(&format!("{path}.slug"), "must be a non-empty string");
        }
    }

    fn workspace(&mut self, root: &Object) -> Value {
        let Some(Value::Object(workspace)) = root.get("workspace") else {
            self.bad("workspace", "required object");
            return Value::Null;
        };
        self.id("workspace", workspace);
        self.nonempty_slug("workspace", workspace);
        let mut out = workspace.clone();
        match workspace.get("role") {
            None => {
                out.insert("role".to_owned(), json!("owner"));
            }
            Some(role) if ["owner", "admin", "member"].iter().any(|r| role == r) => {}
            Some(_) => self.bad("workspace.role", "must be owner, admin or member"),
        }
        match workspace.get("repos") {
            None => {
                out.insert("repos".to_owned(), json!([]));
            }
            Some(Value::Array(repos)) => {
                for (at, repo) in repos.iter().enumerate() {
                    if !repo.get("url").is_some_and(Value::is_string) {
                        self.bad(&format!("workspace.repos[{at}].url"), "must be a string");
                    }
                }
            }
            Some(_) => self.bad("workspace.repos", "not an array"),
        }
        Value::Object(out)
    }

    /// The catalog keys and the catalog itself.
    fn statuses(&mut self, root: &Object) -> (HashSet<String>, Vec<Value>) {
        if !root.contains_key("statuses") {
            self.bad("statuses", "required array");
        }
        let mut keys = HashSet::new();
        let items = self.objects(root, "statuses");
        for (path, item) in &items {
            match item.get("key").and_then(Value::as_str) {
                Some(key) if is_status_key(key) => {
                    if !keys.insert(key.to_owned()) {
                        self.bad(&format!("{path}.key"), "duplicate key");
                    }
                }
                _ => self.bad(&format!("{path}.key"), "not a valid status key"),
            }
        }
        for key in ["todo", "done", "cancelled"] {
            if !keys.contains(key) {
                self.bad("statuses", &format!("missing the {key} status"));
            }
        }
        let rows = items
            .iter()
            .map(|(_, item)| Value::Object((*item).clone()))
            .collect();
        (keys, rows)
    }

    fn workflow(
        &mut self,
        path: &str,
        item: &Object,
        statuses: &(HashSet<String>, Vec<Value>),
        agents: &HashSet<String>,
    ) {
        self.text(path, item, "name");
        if !item.get("is_default").is_some_and(Value::is_boolean) {
            self.bad(&format!("{path}.is_default"), "must be a boolean");
        }
        let Some(steps) = item.get("steps").and_then(Value::as_array) else {
            self.bad(&format!("{path}.steps"), "not an array");
            return;
        };
        for (at, step) in steps.iter().enumerate() {
            let at = format!("{path}.steps[{at}]");
            if !step
                .get("status_key")
                .and_then(Value::as_str)
                .is_some_and(|key| statuses.0.contains(key))
            {
                self.bad(&format!("{at}.status_key"), "not in the status catalog");
            }
            let handler = step.get("handler");
            let kind = handler.and_then(|h| h.get("type")).and_then(Value::as_str);
            if kind.is_none() {
                self.bad(&format!("{at}.handler.type"), "must be a string");
            }
            let agent = handler.and_then(|h| h.get("id")).and_then(Value::as_str);
            if kind == Some("agent") && !agent.is_some_and(|id| agents.contains(id)) {
                self.bad(&format!("{at}.handler.id"), "not a seeded agent");
            }
        }
    }

    /// `project_ids`, when seeded, must be the projects bound to the workflow.
    fn project_ids(&mut self, path: &str, item: &Object, bound: &HashMap<&str, HashSet<String>>) {
        let Some(listed) = item.get("project_ids") else {
            return;
        };
        let id = item.get("id").and_then(Value::as_str).unwrap_or_default();
        let want = bound.get(id).cloned().unwrap_or_default();
        let have: Option<HashSet<String>> = listed.as_array().map(|list| {
            list.iter()
                .filter_map(|v| v.as_str().map(str::to_owned))
                .collect()
        });
        if have.as_ref() != Some(&want) || listed.as_array().map(Vec::len) != Some(want.len()) {
            self.bad(
                &format!("{path}.project_ids"),
                "must list the projects bound to the workflow",
            );
        }
    }

    fn resources(&mut self, root: &Object, projects: &HashSet<String>) -> Value {
        let mut out = Object::new();
        match root.get("resources") {
            None => {}
            Some(Value::Object(map)) => {
                for (project, list) in map {
                    let path = format!("resources.{}", crate::ids::escape(project.as_bytes()));
                    if !projects.contains(project) {
                        self.bad(&path, "not a seeded project");
                    }
                    let Some(items) = list.as_array() else {
                        self.bad(&path, "not an array");
                        continue;
                    };
                    for (at, item) in items.iter().enumerate() {
                        let at = format!("{path}[{at}]");
                        let Some(item) = item.as_object() else {
                            self.bad(&at, "not an object");
                            continue;
                        };
                        self.id(&at, item);
                        self.text(&at, item, "resource_type");
                    }
                    out.insert(project.clone(), list.clone());
                }
            }
            Some(_) => self.bad("resources", "not an object"),
        }
        Value::Object(out)
    }
}

/// The objects of a checked array, as a JSON array.
fn list(items: &[(String, &Object)]) -> Value {
    Value::Array(
        items
            .iter()
            .map(|(_, item)| Value::Object((*item).clone()))
            .collect(),
    )
}

/// `^[a-z][a-z0-9_]*$`.
pub(crate) fn is_status_key(key: &str) -> bool {
    let mut chars = key.chars();
    chars.next().is_some_and(|c| c.is_ascii_lowercase())
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "00000000-0000-4000-8000-0000000000a1";

    fn minimal() -> Value {
        json!({
            "token": "mul_placeholder_token",
            "workspace": {"id": ID, "slug": "w"},
            "statuses": [{"key": "todo"}, {"key": "done"}, {"key": "cancelled"}]
        })
    }

    fn problems(seed: &Value) -> Vec<String> {
        Seed::from_json(&seed.to_string()).map_or_else(|e| e.lines().to_vec(), |_| Vec::new())
    }

    #[test]
    fn a_minimal_seed_gets_its_defaults() {
        let seed = Seed::from_json(&minimal().to_string()).unwrap();
        assert_eq!(seed.token, "mul_placeholder_token");
        assert_eq!(seed.doc["workspace"]["role"], "owner");
        assert_eq!(seed.doc["workspace"]["repos"], json!([]));
        assert_eq!(seed.doc["clock"], "2026-01-01T00:00:00Z");
        assert!(!seed.doc.contains_key("server_version"));
    }

    #[test]
    fn problems_are_all_reported_with_their_path_and_never_the_token() {
        let mut seed = minimal();
        seed["token"] = json!("has space");
        seed["agents"] = json!([{"id": "nope", "name": "a", "runtime_id": ID}]);
        seed["extra"] = json!(1);
        let found = problems(&seed);
        assert!(
            found.contains(&"seed: token: must be 1 to 256 visible ASCII characters".to_owned())
        );
        assert!(found.contains(&"seed: agents[0].id: not a UUID".to_owned()));
        assert!(found.contains(&"seed: agents[0].runtime_id: not a seeded runtime".to_owned()));
        assert!(found.contains(&"seed: extra: unknown field".to_owned()));
        assert!(found.iter().all(|line| !line.contains("has space")));
    }

    #[test]
    fn statuses_need_the_three_fixed_keys_and_unique_valid_keys() {
        let mut seed = minimal();
        seed["statuses"] = json!([{"key": "todo"}, {"key": "todo"}, {"key": "Bad"}]);
        let found = problems(&seed);
        assert!(found.contains(&"seed: statuses[1].key: duplicate key".to_owned()));
        assert!(found.contains(&"seed: statuses[2].key: not a valid status key".to_owned()));
        assert!(found.contains(&"seed: statuses: missing the done status".to_owned()));
        assert!(found.contains(&"seed: statuses: missing the cancelled status".to_owned()));
    }

    #[test]
    fn ids_are_unique_across_the_whole_seed() {
        let mut seed = minimal();
        seed["runtimes"] = json!([{"id": ID, "name": "r", "provider": "p", "runtime_mode": "local", "status": "online"}]);
        assert!(problems(&seed).contains(&"seed: runtimes[0].id: duplicate ID".to_owned()));
    }

    #[test]
    fn references_must_resolve() {
        let flow = "00000000-0000-4000-8000-0000000000b1";
        let project = "00000000-0000-4000-8000-0000000000c1";
        let mut seed = minimal();
        seed["workflows"] = json!([{
            "id": flow, "name": "f", "is_default": false, "project_ids": [],
            "steps": [{"status_key": "nope", "handler": {"type": "agent", "id": ID}}]
        }]);
        seed["projects"] = json!([{"id": project, "title": "p", "workflow_id": flow}]);
        seed["resources"] = json!({"00000000-0000-4000-8000-0000000000d1": []});
        let found = problems(&seed);
        assert!(found.contains(
            &"seed: workflows[0].steps[0].status_key: not in the status catalog".to_owned()
        ));
        assert!(
            found
                .contains(&"seed: workflows[0].steps[0].handler.id: not a seeded agent".to_owned())
        );
        assert!(
            found.contains(
                &"seed: workflows[0].project_ids: must list the projects bound to the workflow"
                    .to_owned()
            )
        );
        assert!(
            found.contains(
                &"seed: resources.00000000-0000-4000-8000-0000000000d1: not a seeded project"
                    .to_owned()
            )
        );
        seed["projects"] = json!([{"id": project, "title": "p", "workflow_id": ID}]);
        assert!(
            problems(&seed)
                .contains(&"seed: projects[0].workflow_id: not a seeded workflow".to_owned())
        );
    }

    #[test]
    fn shape_problems_are_reported() {
        let seed = json!({"token": "t", "workspace": {"id": ID, "slug": "", "role": "boss", "repos": [{"url": 1}]},
            "other_workspaces": [1, {"id": "x", "slug": "o"}], "statuses": 3, "runtimes": [{"id": "a"}],
            "agents": {}, "workflows": [{"id": "b", "steps": 1}], "projects": [{"id": "c"}], "resources": []});
        let found = problems(&seed);
        for want in [
            "seed: workspace.slug: must be a non-empty string",
            "seed: workspace.role: must be owner, admin or member",
            "seed: workspace.repos[0].url: must be a string",
            "seed: other_workspaces[0]: not an object",
            "seed: statuses: not an array",
            "seed: runtimes[0].name: must be a string",
            "seed: agents: not an array",
            "seed: workflows[0].is_default: must be a boolean",
            "seed: workflows[0].steps: not an array",
            "seed: projects[0].title: must be a string",
            "seed: resources: not an object",
        ] {
            assert!(found.contains(&want.to_owned()), "{want} in {found:?}");
        }
        let mut seed = minimal();
        seed["workspace"] = json!(1);
        seed["clock"] = json!(1);
        seed["resources"] = json!({"x": 1});
        assert!(problems(&seed).contains(&"seed: workspace: required object".to_owned()));
        assert!(problems(&json!([])).contains(&"seed: not a JSON object".to_owned()));
        assert_eq!(
            Seed::from_json("{").unwrap_err().to_string(),
            "seed: not valid JSON"
        );
    }

    #[test]
    fn files_are_read_or_refused() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("seed.json");
        std::fs::write(&path, minimal().to_string()).unwrap();
        assert!(Seed::from_file(&path).is_ok());
        let missing = Seed::from_file(&dir.path().join("none.json")).unwrap_err();
        assert_eq!(missing.lines(), ["seed: cannot read the file"]);
    }
}
