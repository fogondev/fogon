//! The emulated Multica: routing, authentication, strictness and the read operations of
//! `.fogon/contracts/multica.yaml` 1.1.0, plus the `/_emulator/` inspection endpoints.

use std::collections::HashSet;
use std::io::Write;

use serde_json::{Map, Value, json};

use crate::schema::{ObjectSchema, Schema, validate};
use crate::seed::{Seed, is_status_key};

/// A request, already parsed. Method and path are escaped (see [`crate::ids::escape`]).
pub(crate) struct Request {
    pub(crate) method: String,
    pub(crate) path: String,
    /// Header names in lowercase.
    pub(crate) headers: Vec<(String, String)>,
    pub(crate) body: Vec<u8>,
}

impl Request {
    fn header(&self, name: &str) -> Option<&str> {
        let found = self.headers.iter().find(|(key, _)| key == name);
        found.map(|(_, value)| value.as_str())
    }
}

/// Prints one `emulator: ...` line to stderr.
pub(crate) fn warn(line: &str) {
    let _ = writeln!(std::io::stderr(), "emulator: {line}");
}

/// The line that describes an error response, in stderr and in `unexpected`.
pub(crate) fn describe(status: u16, method: &str, path: &str, reason: &str) -> String {
    format!("{status} {method} {path}: {reason}")
}

/// Why a request was refused.
struct Failure {
    status: u16,
    reason: String,
    /// Whether `fogon` should never have sent it (listed in `unexpected`).
    unexpected: bool,
}

fn refuse(status: u16, reason: &str) -> Failure {
    Failure {
        status,
        reason: reason.to_owned(),
        unexpected: false,
    }
}

fn unexpected(status: u16, reason: String) -> Failure {
    Failure {
        status,
        reason,
        unexpected: true,
    }
}

type Outcome = Result<Value, Failure>;

struct Logged {
    method: String,
    path: String,
    status: u16,
    body: String,
}

/// Method, path pattern (`{}` captures an ID) and operation ID of every route.
const ROUTES: &[(&str, &str, &str)] = &[
    ("GET", "/_emulator/state", "getEmulatorState"),
    ("GET", "/_emulator/log", "getEmulatorLog"),
    ("GET", "/api/config", "getConfig"),
    ("GET", "/api/workspaces", "listWorkspaces"),
    ("PATCH", "/api/workspaces/{}", "updateWorkspaceRepos"),
    ("GET", "/api/issue-statuses", "listIssueStatuses"),
    ("POST", "/api/issue-statuses", "createIssueStatus"),
    ("GET", "/api/runtimes", "listRuntimes"),
    ("GET", "/api/agents", "listAgents"),
    ("POST", "/api/agents", "createAgent"),
    ("PUT", "/api/agents/{}", "updateAgent"),
    ("POST", "/api/agents/{}/archive", "archiveAgent"),
    ("GET", "/api/issue-workflows", "listWorkflows"),
    ("POST", "/api/issue-workflows", "createWorkflow"),
    ("PATCH", "/api/issue-workflows/{}", "updateWorkflow"),
    ("GET", "/api/projects", "listProjects"),
    ("POST", "/api/projects", "createProject"),
    ("PUT", "/api/projects/{}", "updateProjectTitle"),
    ("POST", "/api/projects/{}/archive", "archiveProject"),
    ("POST", "/api/projects/{}/workflow", "setProjectWorkflow"),
    ("GET", "/api/projects/{}/resources", "listProjectResources"),
    ("POST", "/api/projects/{}/resources", "addProjectRepo"),
    (
        "DELETE",
        "/api/projects/{}/resources/{}",
        "removeProjectResource",
    ),
];

/// The operation of a request and the IDs captured from its path. A query string never matches.
fn route<'a>(method: &str, path: &'a str) -> Option<(&'static str, Vec<&'a str>)> {
    if path.contains('?') {
        return None;
    }
    ROUTES.iter().find_map(|(verb, pattern, operation)| {
        if *verb != method {
            return None;
        }
        let mut ids = Vec::new();
        let mut parts = path.split('/');
        for want in pattern.split('/') {
            let have = parts.next()?;
            if want == "{}" {
                ids.push(have);
            } else if want != have {
                return None;
            }
        }
        parts.next().is_none().then_some((*operation, ids))
    })
}

// ---- write schemas (`multica.yaml`), checked before the part-B writes exist -------------------

const TEXT: Schema = Schema::Str(0, usize::MAX);
const NAME: Schema = Schema::Str(1, usize::MAX);

static REGISTRY_REPO: ObjectSchema = ObjectSchema {
    required: &["url"],
    fields: &[("url", TEXT)],
    closed: false,
    min_props: 0,
};
static REPOS: ObjectSchema = ObjectSchema {
    required: &["repos"],
    fields: &[(
        "repos",
        Schema::List {
            items: &Schema::Object(&REGISTRY_REPO),
            min: 0,
        },
    )],
    closed: true,
    min_props: 0,
};
static STATUS: ObjectSchema = ObjectSchema {
    required: &["key", "name", "category", "color"],
    fields: &[
        ("key", Schema::Matches(is_status_key)),
        ("name", Schema::Str(1, 64)),
        (
            "category",
            Schema::OneOf(&["backlog", "unstarted", "started", "done", "closed"]),
        ),
        ("color", Schema::Matches(is_color)),
    ],
    closed: true,
    min_props: 0,
};
static AGENT_CREATE: ObjectSchema = ObjectSchema {
    required: &[
        "name",
        "description",
        "instructions",
        "runtime_id",
        "visibility",
        "max_concurrent_tasks",
    ],
    fields: &[
        ("name", NAME),
        ("description", TEXT),
        ("instructions", TEXT),
        ("runtime_id", Schema::Uuid),
        ("visibility", Schema::Is("workspace")),
        ("max_concurrent_tasks", Schema::IsInt(1)),
    ],
    closed: true,
    min_props: 0,
};
static AGENT_UPDATE: ObjectSchema = ObjectSchema {
    required: &[],
    fields: &[
        ("name", NAME),
        ("description", TEXT),
        ("instructions", TEXT),
        ("runtime_id", Schema::Uuid),
    ],
    closed: true,
    min_props: 1,
};
static HANDLER: ObjectSchema = ObjectSchema {
    required: &["type"],
    fields: &[
        ("type", Schema::OneOf(&["agent", "none"])),
        ("id", Schema::Uuid),
    ],
    closed: true,
    min_props: 0,
};
static STEP: ObjectSchema = ObjectSchema {
    required: &["status_key", "handler"],
    fields: &[
        ("status_key", TEXT),
        ("handler", Schema::Object(&HANDLER)),
        ("instructions", TEXT),
        ("next_status_key", TEXT),
        ("back_status_key", TEXT),
    ],
    closed: true,
    min_props: 0,
};
static WORKFLOW: ObjectSchema = ObjectSchema {
    required: &["name", "description", "steps"],
    fields: &[
        ("name", NAME),
        ("description", TEXT),
        (
            "steps",
            Schema::List {
                items: &Schema::Object(&STEP),
                min: 1,
            },
        ),
    ],
    closed: true,
    min_props: 0,
};
static REPO_REF: ObjectSchema = ObjectSchema {
    required: &["url"],
    fields: &[("url", TEXT)],
    closed: true,
    min_props: 0,
};
static GITHUB_REPO: ObjectSchema = ObjectSchema {
    required: &["resource_type", "resource_ref"],
    fields: &[
        ("resource_type", Schema::Is("github_repo")),
        ("resource_ref", Schema::Object(&REPO_REF)),
    ],
    closed: true,
    min_props: 0,
};
static PROJECT_CREATE: ObjectSchema = ObjectSchema {
    required: &["title", "workflow_id", "resources"],
    fields: &[
        ("title", NAME),
        ("workflow_id", Schema::Uuid),
        (
            "resources",
            Schema::List {
                items: &Schema::Object(&GITHUB_REPO),
                min: 0,
            },
        ),
    ],
    closed: true,
    min_props: 0,
};
static PROJECT_TITLE: ObjectSchema = ObjectSchema {
    required: &["title"],
    fields: &[("title", NAME)],
    closed: true,
    min_props: 0,
};
static PROJECT_WORKFLOW: ObjectSchema = ObjectSchema {
    required: &["workflow_id"],
    fields: &[("workflow_id", Schema::Uuid)],
    closed: true,
    min_props: 0,
};

/// `^#[0-9a-f]{6}$`.
fn is_color(text: &str) -> bool {
    text.strip_prefix('#').is_some_and(|hex| {
        hex.len() == 6
            && hex
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    })
}

/// The body schema of a write operation (`None` for operations without a body).
fn body_schema(operation: &str) -> Option<&'static ObjectSchema> {
    Some(match operation {
        "updateWorkspaceRepos" => &REPOS,
        "createIssueStatus" => &STATUS,
        "createAgent" => &AGENT_CREATE,
        "updateAgent" => &AGENT_UPDATE,
        "createWorkflow" | "updateWorkflow" => &WORKFLOW,
        "createProject" => &PROJECT_CREATE,
        "updateProjectTitle" => &PROJECT_TITLE,
        "setProjectWorkflow" => &PROJECT_WORKFLOW,
        "addProjectRepo" => &GITHUB_REPO,
        _ => return None,
    })
}

// ---- the state ----------------------------------------------------------------------------------

/// Everything the emulator holds: the seed's document, the log and the unexpected requests.
pub(crate) struct State {
    token: String,
    doc: Map<String, Value>,
    log: Vec<Logged>,
    unexpected: Vec<String>,
}

impl State {
    pub(crate) fn new(seed: Seed) -> Self {
        Self {
            token: seed.token,
            doc: seed.doc,
            log: Vec::new(),
            unexpected: Vec::new(),
        }
    }

    /// The whole state in the seed format, with the token redacted.
    pub(crate) fn dump(&self) -> Value {
        let mut state = self.doc.clone();
        state.insert("token".to_owned(), json!("<redacted>"));
        Value::Object(state)
    }

    /// The request log and the unexpected requests.
    pub(crate) fn log_value(&self) -> Value {
        let requests: Vec<Value> = self
            .log
            .iter()
            .map(
                |r| json!({"method": r.method, "path": r.path, "status": r.status, "body": r.body}),
            )
            .collect();
        json!({"requests": requests, "unexpected": self.unexpected})
    }

    /// Answers one request; returns the status and the JSON body.
    pub(crate) fn handle(&mut self, request: &Request) -> (u16, Value) {
        let found = route(&request.method, &request.path);
        let inspection = matches!(found, Some(("getEmulatorState" | "getEmulatorLog", _)));
        let outcome = match &found {
            Some((operation, ids)) => self.serve(operation, ids, request),
            None => Err(unexpected(
                501,
                format!("not in the contract: {} {}", request.method, request.path),
            )),
        };
        let (status, body) = match outcome {
            Ok(body) => (200, body),
            Err(failure) => {
                let line = describe(
                    failure.status,
                    &request.method,
                    &request.path,
                    &failure.reason,
                );
                warn(&line);
                if failure.unexpected {
                    self.unexpected.push(line);
                }
                (failure.status, json!({"error": failure.reason}))
            }
        };
        if !inspection {
            self.log.push(Logged {
                method: request.method.clone(),
                path: request.path.clone(),
                status,
                body: String::from_utf8_lossy(&request.body).into_owned(),
            });
        }
        (status, body)
    }

    fn serve(&self, operation: &str, ids: &[&str], request: &Request) -> Outcome {
        if operation == "getConfig" {
            return Ok(self.config());
        }
        if request.header("authorization") != Some(format!("Bearer {}", self.token).as_str()) {
            return Err(refuse(401, "unauthorized"));
        }
        match operation {
            "getEmulatorState" => return Ok(self.dump()),
            "getEmulatorLog" => return Ok(self.log_value()),
            "listWorkspaces" => return Ok(self.workspaces()),
            _ => {}
        }
        match request.header("x-workspace-slug") {
            None => return Err(refuse(400, "missing X-Workspace-Slug")),
            Some(slug) if Some(slug) != self.workspace()["slug"].as_str() => {
                return Err(refuse(403, "not a member of this workspace"));
            }
            Some(_) => {}
        }
        match operation {
            "listIssueStatuses" => Ok(json!({"statuses": self.doc["statuses"]})),
            "listRuntimes" => Ok(self.doc["runtimes"].clone()),
            "listAgents" => Ok(self.live("agents")),
            "listWorkflows" => Ok(json!({"workflows": self.workflows()})),
            "listProjects" => Ok(json!({"projects": self.live("projects")})),
            "listProjectResources" => self.resources(ids[0]),
            _ => Self::write(operation, request),
        }
    }

    /// Write operations arrive with part B: the body is checked, then the answer is 501.
    fn write(operation: &str, request: &Request) -> Outcome {
        if let Some(shape) = body_schema(operation) {
            let body: Value = serde_json::from_slice(&request.body)
                .map_err(|_| unexpected(400, "the body is not valid JSON".to_owned()))?;
            validate(&body, &Schema::Object(shape), "body")
                .map_err(|reason| unexpected(400, reason))?;
        }
        Err(unexpected(501, format!("not implemented yet: {operation}")))
    }

    fn config(&self) -> Value {
        match self.doc.get("server_version") {
            Some(version) => json!({"server_version": version}),
            None => json!({}),
        }
    }

    fn workspace(&self) -> &Value {
        &self.doc["workspace"]
    }

    /// The stateful workspace first, then the others (which have an empty registry).
    fn workspaces(&self) -> Value {
        let mut list = vec![self.workspace().clone()];
        for other in self.doc["other_workspaces"]
            .as_array()
            .into_iter()
            .flatten()
        {
            let mut other = other.clone();
            other["repos"] = json!([]);
            list.push(other);
        }
        Value::Array(list)
    }

    /// The entities of `key` that are not archived.
    fn live(&self, key: &str) -> Value {
        let rows = self.doc[key].as_array().into_iter().flatten();
        Value::Array(
            rows.filter(|row| row["archived_at"].is_null())
                .cloned()
                .collect(),
        )
    }

    /// Workflows with `project_ids` derived from the projects bound to them.
    fn workflows(&self) -> Value {
        let projects = self.doc["projects"].as_array().into_iter().flatten();
        let bound: Vec<(&Value, &Value)> =
            projects.map(|p| (&p["workflow_id"], &p["id"])).collect();
        let flows = self.doc["workflows"].as_array().into_iter().flatten();
        Value::Array(
            flows
                .map(|flow| {
                    let mut flow = flow.clone();
                    let ids: Vec<&Value> = bound
                        .iter()
                        .filter(|(w, _)| **w == flow["id"])
                        .map(|(_, id)| *id)
                        .collect();
                    flow["project_ids"] = json!(ids);
                    flow
                })
                .collect(),
        )
    }

    fn resources(&self, project: &str) -> Outcome {
        let known: HashSet<&str> = self.doc["projects"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|p| p["id"].as_str())
            .collect();
        if !known.contains(project) {
            return Err(refuse(404, "project not found"));
        }
        Ok(json!({"resources": self.doc["resources"].get(project).cloned().unwrap_or(json!([]))}))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn routes_capture_ids_and_refuse_queries_and_unknown_methods() {
        assert_eq!(route("GET", "/api/agents"), Some(("listAgents", vec![])));
        assert_eq!(
            route("DELETE", "/api/projects/p/resources/r"),
            Some(("removeProjectResource", vec!["p", "r"]))
        );
        assert_eq!(route("GET", "/api/agents?x=1"), None);
        assert_eq!(route("DELETE", "/api/projects/p"), None);
        assert_eq!(route("GET", "/api/agents/extra/segments"), None);
        assert_eq!(route("GET", "/api"), None);
        assert_eq!(route("GET", "/other"), None);
    }

    #[test]
    fn every_operation_of_the_contract_is_routed() {
        let contract = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../.fogon/contracts/multica.yaml"
        );
        let text = std::fs::read_to_string(contract).unwrap();
        let operations: Vec<&str> = text
            .lines()
            .filter_map(|l| l.trim().strip_prefix("operationId: "))
            .collect();
        assert_eq!(operations.len(), 21);
        for operation in operations {
            assert!(
                ROUTES.iter().any(|(_, _, op)| *op == operation),
                "{operation} has no route"
            );
        }
    }

    #[test]
    fn colors_are_six_lowercase_hex_digits() {
        assert!(is_color("#0a1b2c"));
        assert!(!is_color("0a1b2c"));
        assert!(!is_color("#0A1B2C"));
        assert!(!is_color("#0a1b2"));
    }
}
