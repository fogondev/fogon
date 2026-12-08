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

/// The user behind the token when a seed names none; no seeded runtime owns it.
pub(crate) const DEFAULT_USER: &str = "00000000-0000-4000-8000-000000000001";

const TOP_LEVEL: [&str; 21] = [
    "chat_scripts",
    "pull_requests",
    "chat_sessions",
    "current_user_id",
    "comments",
    "task_messages",
    "issues",
    "task_runs",
    "timelines",
    "wakeups",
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
        let (issues, issue_ids) = self.issues(root, &statuses.0, &project_ids);
        doc.insert("issues".to_owned(), issues);
        doc.insert("task_runs".to_owned(), self.task_runs(root, &issue_ids));
        doc.insert(
            "pull_requests".to_owned(),
            self.pull_requests(root, &issue_ids),
        );
        let messages = self.task_messages(root, &doc["task_runs"]);
        doc.insert("task_messages".to_owned(), messages);
        doc.insert("timelines".to_owned(), self.timelines(root, &issue_ids));
        doc.insert("wakeups".to_owned(), self.wakeups(root, &issue_ids));
        doc.insert("comments".to_owned(), self.comments(root, &issue_ids));
        doc.insert("other_workspaces".to_owned(), list(&others));
        doc.insert("statuses".to_owned(), Value::Array(statuses.1));
        doc.insert("runtimes".to_owned(), list(&runtimes));
        doc.insert("agents".to_owned(), list(&agents));
        doc.insert("workflows".to_owned(), workflows);
        doc.insert("projects".to_owned(), projects);
        doc.insert("resources".to_owned(), resources);
        let (user, sessions, scripts) = self.chat(root, &agent_ids, &project_ids);
        doc.insert("current_user_id".to_owned(), user);
        doc.insert("chat_sessions".to_owned(), sessions);
        doc.insert("chat_scripts".to_owned(), scripts);
        doc
    }

    /// An object whose keys are all in `allowed`.
    fn only_keys(&mut self, path: &str, item: &Object, allowed: &[&str]) {
        for key in item.keys().filter(|key| !allowed.contains(&key.as_str())) {
            self.bad(
                &format!("{path}.{}", crate::ids::escape(key.as_bytes())),
                "unknown field",
            );
        }
    }

    /// A list of `{label, prompt, primary?}` (absent is empty).
    fn chips(&mut self, path: &str, item: &Object, key: &str) {
        let at = format!("{path}.{key}");
        match item.get(key) {
            None => {}
            Some(Value::Array(list)) => {
                for (n, chip) in list.iter().enumerate() {
                    let here = format!("{at}[{n}]");
                    let Some(chip) = chip.as_object() else {
                        self.bad(&here, "not an object");
                        continue;
                    };
                    self.only_keys(&here, chip, &["label", "prompt", "primary"]);
                    self.text(&here, chip, "label");
                    self.text(&here, chip, "prompt");
                    if chip.get("primary").is_some_and(|p| !p.is_boolean()) {
                        self.bad(&format!("{here}.primary"), "must be a boolean");
                    }
                }
            }
            Some(_) => self.bad(&at, "not an array"),
        }
    }

    /// The messages of a seeded chat session, normalized.
    fn chat_messages(&mut self, path: &str, session: &Object) -> Vec<Value> {
        let mut normal = Vec::new();
        for (here, message) in self.objects(session, "messages") {
            let here = format!("{path}.{here}");
            self.id(&here, message);
            self.only_keys(
                &here,
                message,
                &[
                    "id",
                    "role",
                    "content",
                    "quick_actions",
                    "failure_reason",
                    "created_at",
                ],
            );
            self.text(&here, message, "role");
            self.text(&here, message, "content");
            self.time(&here, message, "created_at");
            self.chips(&here, message, "quick_actions");
            if message
                .get("failure_reason")
                .is_some_and(|f| !f.is_null() && !f.is_string())
            {
                self.bad(
                    &format!("{here}.failure_reason"),
                    "must be a string or null",
                );
            }
            let mut message = message.clone();
            message.entry("quick_actions").or_insert_with(|| json!([]));
            message.entry("failure_reason").or_insert(Value::Null);
            normal.push(Value::Object(message));
        }
        normal
    }

    /// `current_user_id`, `chat_sessions` and `chat_scripts` (since 1.4.0), normalized.
    fn chat(
        &mut self,
        root: &Object,
        agents: &HashSet<String>,
        projects: &HashSet<String>,
    ) -> (Value, Value, Value) {
        let user = match root.get("current_user_id") {
            None => json!(DEFAULT_USER),
            Some(Value::String(id)) if is_uuid(id) => json!(id),
            Some(_) => {
                self.bad("current_user_id", "not a UUID");
                json!(DEFAULT_USER)
            }
        };
        let mut sessions = Vec::new();
        for (path, item) in self.objects(root, "chat_sessions") {
            self.id(&path, item);
            self.only_keys(
                &path,
                item,
                &[
                    "id",
                    "agent_id",
                    "project_id",
                    "title",
                    "created_at",
                    "status",
                    "messages",
                ],
            );
            for (key, set) in [("agent_id", agents), ("project_id", projects)] {
                if !item
                    .get(key)
                    .and_then(Value::as_str)
                    .is_some_and(|id| set.contains(id))
                {
                    self.bad(&format!("{path}.{key}"), "not seeded");
                }
            }
            self.text(&path, item, "title");
            self.time(&path, item, "created_at");
            match item.get("status") {
                None => {}
                Some(Value::String(status)) if matches!(status.as_str(), "active" | "archived") => {
                }
                Some(_) => self.bad(&format!("{path}.status"), "must be active or archived"),
            }
            let mut session = item.clone();
            session.entry("status").or_insert_with(|| json!("active"));
            let messages = self.chat_messages(&path, item);
            session.insert("messages".to_owned(), Value::Array(messages));
            sessions.push(Value::Object(session));
        }
        let scripts = self.chat_scripts(root, agents);
        (user, Value::Array(sessions), scripts)
    }

    /// `chat_scripts`: seeded agent ID → its replies.
    fn chat_scripts(&mut self, root: &Object, agents: &HashSet<String>) -> Value {
        let mut scripts = Object::new();
        match root.get("chat_scripts") {
            None => {}
            Some(Value::Object(map)) => {
                for (agent, steps) in map {
                    let path = format!("chat_scripts.{}", crate::ids::escape(agent.as_bytes()));
                    if !agents.contains(agent) {
                        self.bad(&path, "not a seeded agent");
                    }
                    let Some(steps) = steps.as_array() else {
                        self.bad(&path, "not an array");
                        continue;
                    };
                    for (n, step) in steps.iter().enumerate() {
                        let here = format!("{path}[{n}]");
                        let Some(step) = step.as_object() else {
                            self.bad(&here, "not an object");
                            continue;
                        };
                        self.only_keys(
                            &here,
                            step,
                            &[
                                "content",
                                "quick_actions",
                                "quick_actions_after",
                                "failure_reason",
                            ],
                        );
                        self.text(&here, step, "content");
                        self.chips(&here, step, "quick_actions");
                        self.chips(&here, step, "quick_actions_after");
                    }
                    scripts.insert(agent.clone(), Value::Array(steps.clone()));
                }
            }
            Some(_) => self.bad("chat_scripts", "not an object"),
        }
        Value::Object(scripts)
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

    /// `null`, absent or a date-time.
    fn optional_time(&mut self, path: &str, item: &Object, key: &str) {
        match item.get(key) {
            None | Some(Value::Null) => {}
            Some(Value::String(text)) if is_date_time(text) => {}
            Some(_) => self.bad(&format!("{path}.{key}"), "not a date-time"),
        }
    }

    fn time(&mut self, path: &str, item: &Object, key: &str) {
        if !item
            .get(key)
            .and_then(Value::as_str)
            .is_some_and(is_date_time)
        {
            self.bad(&format!("{path}.{key}"), "not a date-time");
        }
    }

    /// The seeded issues (`SeedIssue`) and their IDs.
    fn issues(
        &mut self,
        root: &Object,
        statuses: &HashSet<String>,
        projects: &HashSet<String>,
    ) -> (Value, HashSet<String>) {
        let items = self.objects(root, "issues");
        let (mut ids, mut keys) = (HashSet::new(), HashSet::new());
        for (path, item) in &items {
            ids.insert(self.id(path, item));
            match item.get("identifier").and_then(Value::as_str) {
                Some(key) if is_issue_key(key) => {
                    if !keys.insert(key.to_owned()) {
                        self.bad(&format!("{path}.identifier"), "duplicate identifier");
                    }
                }
                _ => self.bad(&format!("{path}.identifier"), "not a valid issue key"),
            }
            match item.get("project_id") {
                Some(Value::Null) => {}
                Some(Value::String(id)) if projects.contains(id) => {}
                _ => self.bad(&format!("{path}.project_id"), "not a seeded project"),
            }
            if !item
                .get("status")
                .and_then(Value::as_str)
                .is_some_and(|key| statuses.contains(key))
            {
                self.bad(&format!("{path}.status"), "not in the status catalog");
            }
            self.time(path, item, "updated_at");
            if !matches!(
                item.get("title"),
                None | Some(Value::Null | Value::String(_))
            ) {
                self.bad(&format!("{path}.title"), "must be a string or null");
            }
            self.optional_time(path, item, "created_at");
            self.optional_time(path, item, "last_activity_at");
        }
        (list(&items), ids)
    }

    /// The seeded map of issue ID → items, each list checked by `each`; the map as it came.
    fn by_issue(
        &mut self,
        root: &Object,
        key: &str,
        issues: &HashSet<String>,
        mut each: impl FnMut(&mut Self, &str, &str, &Value),
    ) -> Value {
        let mut out = Object::new();
        match root.get(key) {
            None => {}
            Some(Value::Object(map)) => {
                for (issue, value) in map {
                    let path = format!("{key}.{}", crate::ids::escape(issue.as_bytes()));
                    if !issues.contains(issue) {
                        self.bad(&path, "not a seeded issue");
                    }
                    each(self, &path, issue, value);
                    out.insert(issue.clone(), value.clone());
                }
            }
            Some(_) => self.bad(key, "not an object"),
        }
        Value::Object(out)
    }

    /// `pull_requests` (since 1.6.0): linked pull requests by issue ID, every field kept as seeded.
    fn pull_requests(&mut self, root: &Object, issues: &HashSet<String>) -> Value {
        self.by_issue(root, "pull_requests", issues, |check, path, _, value| {
            let Some(rows) = value.as_array() else {
                check.bad(path, "not an array");
                return;
            };
            for (at, row) in rows.iter().enumerate() {
                if !row.is_object() {
                    check.bad(&format!("{path}[{at}]"), "not an object");
                }
            }
        })
    }

    /// `task_runs`: runs (`SeedTaskRun`) by issue ID.
    fn task_runs(&mut self, root: &Object, issues: &HashSet<String>) -> Value {
        self.by_issue(root, "task_runs", issues, |check, path, issue, value| {
            let Some(runs) = value.as_array() else {
                check.bad(path, "not an array");
                return;
            };
            for (at, run) in runs.iter().enumerate() {
                let at = format!("{path}[{at}]");
                let Some(run) = run.as_object() else {
                    check.bad(&at, "not an object");
                    continue;
                };
                check.id(&at, run);
                if run.get("issue_id").and_then(Value::as_str) != Some(issue) {
                    check.bad(&format!("{at}.issue_id"), "must equal the key of the list");
                }
                match run.get("agent_id") {
                    None | Some(Value::Null) => {}
                    Some(Value::String(id)) if is_uuid(id) => {}
                    Some(_) => check.bad(&format!("{at}.agent_id"), "not a UUID"),
                }
                if run
                    .get("status")
                    .and_then(Value::as_str)
                    .is_none_or(str::is_empty)
                {
                    check.bad(&format!("{at}.status"), "must be a non-empty string");
                }
                check.time(&at, run, "created_at");
                check.optional_time(&at, run, "started_at");
                check.optional_time(&at, run, "completed_at");
                check.usage(&at, run);
            }
        })
    }

    fn usage(&mut self, run_path: &str, run: &Object) {
        let path = format!("{run_path}.usage");
        let lines = match run.get("usage") {
            None | Some(Value::Null) => return,
            Some(Value::Array(lines)) => lines,
            Some(_) => return self.bad(&path, "not an array"),
        };
        for (at, line) in lines.iter().enumerate() {
            let at = format!("{path}[{at}]");
            let Some(line) = line.as_object() else {
                self.bad(&at, "not an object");
                continue;
            };
            for key in ["provider", "model"] {
                if line
                    .get(key)
                    .and_then(Value::as_str)
                    .is_none_or(str::is_empty)
                {
                    self.bad(&format!("{at}.{key}"), "must be a non-empty string");
                }
            }
            for key in [
                "input_tokens",
                "output_tokens",
                "cache_read_tokens",
                "cache_write_tokens",
            ] {
                if !line.get(key).is_some_and(Value::is_u64) {
                    self.bad(&format!("{at}.{key}"), "must be a non-negative integer");
                }
            }
        }
    }

    /// `task_messages`: the messages of a seeded run (`TaskMessage`, every field kept) by run ID.
    fn task_messages(&mut self, root: &Object, task_runs: &Value) -> Value {
        let runs: HashSet<&str> = task_runs
            .as_object()
            .into_iter()
            .flat_map(|by_issue| by_issue.values())
            .filter_map(Value::as_array)
            .flatten()
            .filter_map(|run| run["id"].as_str())
            .collect();
        let mut out = Object::new();
        match root.get("task_messages") {
            None => {}
            Some(Value::Object(map)) => {
                for (run, value) in map {
                    let path = format!("task_messages.{}", crate::ids::escape(run.as_bytes()));
                    if !runs.contains(run.as_str()) {
                        self.bad(&path, "not a seeded run");
                    }
                    self.messages(&path, value);
                    out.insert(run.clone(), value.clone());
                }
            }
            Some(_) => self.bad("task_messages", "not an object"),
        }
        Value::Object(out)
    }

    fn messages(&mut self, path: &str, value: &Value) {
        let Some(list) = value.as_array() else {
            return self.bad(path, "not an array");
        };
        let mut seen = HashSet::new();
        for (at, message) in list.iter().enumerate() {
            let at = format!("{path}[{at}]");
            let Some(message) = message.as_object() else {
                self.bad(&at, "not an object");
                continue;
            };
            match message.get("seq").and_then(Value::as_u64) {
                Some(seq) if !seen.insert(seq) => self.bad(&format!("{at}.seq"), "duplicate seq"),
                Some(_) => {}
                None => self.bad(&format!("{at}.seq"), "must be a non-negative integer"),
            }
            if message
                .get("type")
                .and_then(Value::as_str)
                .is_none_or(str::is_empty)
            {
                self.bad(&format!("{at}.type"), "must be a non-empty string");
            }
        }
    }

    /// `comments`: comment objects by issue ID.
    fn comments(&mut self, root: &Object, issues: &HashSet<String>) -> Value {
        self.by_issue(
            root,
            "comments",
            issues,
            |check, path, _, value| match value.as_array() {
                Some(list) if list.iter().all(Value::is_object) => {}
                _ => check.bad(path, "not an array of objects"),
            },
        )
    }

    /// `wakeups`: wakeups (`SeedWakeup`) by issue ID.
    fn wakeups(&mut self, root: &Object, issues: &HashSet<String>) -> Value {
        self.by_issue(root, "wakeups", issues, |check, path, _, value| {
            let Some(wakeups) = value.as_array() else {
                check.bad(path, "not an array");
                return;
            };
            for (at, wakeup) in wakeups.iter().enumerate() {
                let at = format!("{path}[{at}]");
                let Some(wakeup) = wakeup.as_object() else {
                    check.bad(&at, "not an object");
                    continue;
                };
                check.id(&at, wakeup);
                if !wakeup
                    .get("agent_id")
                    .and_then(Value::as_str)
                    .is_some_and(is_uuid)
                {
                    check.bad(&format!("{at}.agent_id"), "not a UUID");
                }
                if !wakeup.get("condition").is_some_and(Value::is_object) {
                    check.bad(&format!("{at}.condition"), "required object");
                }
                if !wakeup.get("enabled").is_some_and(Value::is_boolean) {
                    check.bad(&format!("{at}.enabled"), "required boolean");
                }
            }
        })
    }

    /// `timelines`: entries and the cut flag by issue ID.
    fn timelines(&mut self, root: &Object, issues: &HashSet<String>) -> Value {
        self.by_issue(root, "timelines", issues, |check, path, _, value| {
            let Some(timeline) = value.as_object() else {
                check.bad(path, "not an object");
                return;
            };
            for key in timeline
                .keys()
                .filter(|k| !["entries", "truncated"].contains(&k.as_str()))
            {
                check.bad(
                    &format!("{path}.{}", crate::ids::escape(key.as_bytes())),
                    "unknown field",
                );
            }
            match timeline.get("truncated") {
                None => {}
                Some(Value::String(cut))
                    if ["", "activity", "comment", "activity,comment"].contains(&cut.as_str()) => {}
                Some(_) => check.bad(
                    &format!("{path}.truncated"),
                    "must be empty, activity, comment or activity,comment",
                ),
            }
            let Some(entries) = timeline.get("entries").and_then(Value::as_array) else {
                check.bad(&format!("{path}.entries"), "required array");
                return;
            };
            for (at, entry) in entries.iter().enumerate() {
                let at = format!("{path}.entries[{at}]");
                match entry.as_object() {
                    Some(entry) => check.entry(&at, entry),
                    None => check.bad(&at, "not an object"),
                }
            }
        })
    }

    fn entry(&mut self, path: &str, entry: &Object) {
        self.id(path, entry);
        self.time(path, entry, "created_at");
        let kind = entry.get("type").and_then(Value::as_str);
        if !matches!(kind, Some("activity" | "comment")) {
            self.bad(&format!("{path}.type"), "must be activity or comment");
        }
        if kind != Some("activity") {
            return;
        }
        let action = entry.get("action").and_then(Value::as_str);
        if action.is_none() {
            self.bad(&format!("{path}.action"), "must be a string");
        }
        if action == Some("status_changed") {
            for key in ["from", "to"] {
                let named = entry
                    .get("details")
                    .and_then(|d| d.get(key))
                    .and_then(Value::as_str);
                if named.is_none_or(str::is_empty) {
                    self.bad(
                        &format!("{path}.details.{key}"),
                        "must be a non-empty string",
                    );
                }
            }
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

/// `^[A-Z][A-Z0-9]*-[0-9]+$`, at most 128 characters.
fn is_issue_key(key: &str) -> bool {
    key.len() <= 128
        && key.split_once('-').is_some_and(|(prefix, number)| {
            let mut letters = prefix.bytes();
            letters.next().is_some_and(|b| b.is_ascii_uppercase())
                && letters.all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
                && !number.is_empty()
                && number.bytes().all(|b| b.is_ascii_digit())
        })
}

/// The `DateTime` pattern of the emulator contract: RFC 3339 with an optional fraction of 1 to 9
/// digits and `Z` or a numeric offset. No calendar check.
fn is_date_time(text: &str) -> bool {
    let bytes = text.as_bytes();
    let digits = |from: usize, to: usize| {
        bytes
            .get(from..to)
            .is_some_and(|part| part.iter().all(u8::is_ascii_digit))
    };
    let head = bytes.len() >= 20
        && digits(0, 4)
        && digits(5, 7)
        && digits(8, 10)
        && digits(11, 13)
        && digits(14, 16)
        && digits(17, 19)
        && [(4, b'-'), (7, b'-'), (10, b'T'), (13, b':'), (16, b':')]
            .iter()
            .all(|&(at, sign)| bytes[at] == sign);
    if !head {
        return false;
    }
    let mut rest = &bytes[19..];
    if rest[0] == b'.' {
        let n = rest[1..].iter().take_while(|b| b.is_ascii_digit()).count();
        if !(1..=9).contains(&n) {
            return false;
        }
        rest = &rest[1 + n..];
    }
    rest == b"Z"
        || (rest.len() == 6
            && matches!(rest[0], b'+' | b'-')
            && rest[1..3].iter().all(u8::is_ascii_digit)
            && rest[3] == b':'
            && rest[4..].iter().all(u8::is_ascii_digit))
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
    fn issue_titles_and_creation_times_are_optional_but_typed() {
        let issue = |extra: Value| {
            let mut seed = minimal();
            let mut item = json!({"id": "00000000-0000-4000-8000-0000000000e1",
                "identifier": "A-1", "project_id": null,
                "status": "todo", "updated_at": "2026-01-01T00:00:00Z"});
            item.as_object_mut()
                .unwrap()
                .extend(extra.as_object().unwrap().clone());
            seed["issues"] = json!([item]);
            problems(&seed)
        };
        let none = Vec::<String>::new();
        assert_eq!(issue(json!({})), none);
        assert_eq!(
            issue(json!({"title": "t", "created_at": "2026-01-01T00:00:00Z"})),
            none
        );
        assert_eq!(issue(json!({"title": null, "created_at": null})), none);
        assert_eq!(
            issue(json!({"title": 3, "created_at": "yesterday"})),
            [
                "seed: issues[0].title: must be a string or null",
                "seed: issues[0].created_at: not a date-time"
            ]
        );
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
