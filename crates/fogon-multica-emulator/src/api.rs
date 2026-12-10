//! The emulated Multica: routing, authentication, strictness and the read operations of
//! `.fogon/contracts/multica.yaml` 1.1.0, plus the `/_emulator/` inspection endpoints.

mod chat;

use std::collections::HashSet;
use std::io::Write;

use serde_json::{Map, Value, json};

use crate::ids::{IdGenerator, is_uuid};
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

/// A status and a JSON body, or the reason the request was refused.
type Outcome = Result<(u16, Value), Failure>;

/// A `200` answer with a JSON body.
macro_rules! ok {
    ($body:expr) => {
        Ok((200, $body))
    };
}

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
    ("GET", "/api/issues", "listIssues"),
    (
        "POST",
        "/_emulator/issues/{}/status",
        "setEmulatorIssueStatus",
    ),
    ("GET", "/api/agents/{}/tasks", "listAgentTasks"),
    ("GET", "/api/issues/{}", "getIssue"),
    ("PUT", "/api/issues/{}", "updateIssue"),
    ("GET", "/api/issues/{}/children", "listIssueChildren"),
    ("PUT", "/api/issues/{}/metadata/{}", "setIssueMetadata"),
    ("GET", "/api/issues/{}/comments", "listIssueComments"),
    ("POST", "/api/issues/{}/comments", "addIssueComment"),
    ("GET", "/api/issues/{}/wakeups", "listIssueWakeups"),
    ("POST", "/api/issues/{}/wakeups", "createIssueWakeup"),
    ("GET", "/api/issues/{}/task-runs", "listIssueRuns"),
    (
        "GET",
        "/api/issues/{}/pull-requests",
        "listIssuePullRequests",
    ),
    ("GET", "/api/issues/{}/timeline", "getIssueTimeline"),
    ("GET", "/api/tasks/{}/messages", "listTaskMessages"),
    ("GET", "/api/me", "getCurrentUser"),
    ("GET", "/api/chat/sessions", "listChatSessions"),
    ("POST", "/api/chat/sessions", "createChatSession"),
    ("POST", "/api/chat/sessions/{}/messages", "sendChatMessage"),
    (
        "GET",
        "/api/chat/sessions/{}/messages/page",
        "listChatMessagesPage",
    ),
    (
        "GET",
        "/api/chat/sessions/{}/pending-task",
        "getChatPendingTask",
    ),
    (
        "POST",
        "/_emulator/chat/sessions/{}/finish",
        "finishEmulatorChatTurn",
    ),
    (
        "POST",
        "/_emulator/runtimes/{}/owner",
        "setEmulatorRuntimeOwner",
    ),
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
        ("model", TEXT),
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
        ("model", TEXT),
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

static WAKEUP_CONDITION: ObjectSchema = ObjectSchema {
    required: &["type", "field", "value"],
    fields: &[
        ("type", Schema::Is("issue_field")),
        ("field", Schema::Is("status")),
        ("value", Schema::Matches(is_status_key)),
    ],
    closed: true,
    min_props: 0,
};
static WAKEUP: ObjectSchema = ObjectSchema {
    required: &[
        "agent_id",
        "condition",
        "instruction",
        "kind",
        "mode",
        "timezone",
    ],
    fields: &[
        ("agent_id", Schema::Uuid),
        ("condition", Schema::Object(&WAKEUP_CONDITION)),
        ("instruction", NAME),
        ("kind", Schema::Is("event")),
        ("mode", Schema::Is("once")),
        ("timezone", Schema::Is("UTC")),
    ],
    closed: true,
    min_props: 0,
};
static ISSUE_STATUS: ObjectSchema = ObjectSchema {
    required: &["status"],
    fields: &[("status", Schema::Matches(is_status_key))],
    closed: true,
    min_props: 0,
};

/// `CommentWrite` (1.5.0; `parent_id` since 1.13.0).
static COMMENT_WRITE: ObjectSchema = ObjectSchema {
    required: &["content"],
    fields: &[
        ("content", Schema::Str(1, 65_536)),
        ("parent_id", Schema::Uuid),
    ],
    closed: true,
    min_props: 0,
};
/// `IssueUpdate` (1.5.0): `{status}` or `{assignee_type, assignee_id}` (checked in `update_issue`).
static ISSUE_UPDATE: ObjectSchema = ObjectSchema {
    required: &[],
    fields: &[
        ("status", Schema::Matches(is_status_key)),
        ("assignee_type", Schema::Is("agent")),
        ("assignee_id", Schema::Uuid),
    ],
    closed: true,
    min_props: 1,
};
/// `MetadataWrite` (1.5.0).
static METADATA_WRITE: ObjectSchema = ObjectSchema {
    required: &["value"],
    fields: &[("value", Schema::Str(0, 256))],
    closed: true,
    min_props: 0,
};
/// The metadata keys `fogon` may write (1.10.0): the CI gate's two, and the routing's counters.
const WRITABLE_METADATA: [&str; 5] = [
    "fogon_rejects_integration",
    "fogon_rejects_design_review",
    "fogon_rejects_security_review",
    "fogon_rejects_qa_review",
    "fogon_resume_status",
];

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
        "createIssueWakeup" => &WAKEUP,
        "setEmulatorIssueStatus" => &ISSUE_STATUS,
        "addIssueComment" => &COMMENT_WRITE,
        "updateIssue" => &ISSUE_UPDATE,
        "setIssueMetadata" => &METADATA_WRITE,
        _ => return None,
    })
}

// ---- the state ----------------------------------------------------------------------------------

/// Everything the emulator holds: the seed's document, the log and the unexpected requests.
pub(crate) struct State {
    token: String,
    doc: Map<String, Value>,
    ids: IdGenerator,
    log: Vec<Logged>,
    unexpected: Vec<String>,
    /// The `X-Timeline-Truncated` value of the answer being built (taken by `handle`).
    truncated: Option<String>,
    /// Chat turns in progress (not part of the seed's document).
    chat: chat::ChatRuntime,
    /// Comments written so far: each one is a second later than the one before.
    writes: u64,
}

/// `clock` (`YYYY-MM-DDTHH:MM:SSZ`) plus `secs` seconds; `clock` itself when it has another shape.
fn later(clock: &str, secs: u64) -> String {
    match epoch_seconds(clock) {
        Some(at) => rfc3339(at + i64::try_from(secs).unwrap_or(0)),
        None => clock.to_owned(),
    }
}

/// Seconds since the Unix epoch of `YYYY-MM-DDTHH:MM:SSZ`.
fn epoch_seconds(text: &str) -> Option<i64> {
    let number = |range: std::ops::Range<usize>| text.get(range)?.parse::<i64>().ok();
    if text.len() != 20 || !text.ends_with('Z') {
        return None;
    }
    let (month, day) = (number(5..7)?, number(8..10)?);
    let year = number(0..4)? - i64::from(month <= 2);
    let era = year.div_euclid(400);
    let in_era = year - era * 400;
    let in_year = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    let days = era * 146_097 + in_era * 365 + in_era / 4 - in_era / 100 + in_year - 719_468;
    let clock = number(11..13)? * 3600 + number(14..16)? * 60 + number(17..19)?;
    Some(days * 86_400 + clock)
}

/// `YYYY-MM-DDTHH:MM:SSZ` of a number of seconds since the Unix epoch.
fn rfc3339(epoch: i64) -> String {
    let shifted = epoch.div_euclid(86_400) + 719_468;
    let (since_midnight, era) = (epoch.rem_euclid(86_400), shifted.div_euclid(146_097));
    let in_era = shifted - era * 146_097;
    let year_of_era = (in_era - in_era / 1460 + in_era / 36_524 - in_era / 146_096) / 365;
    let in_year = in_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_index = (5 * in_year + 2) / 153;
    let day = in_year - (153 * month_index + 2) / 5 + 1;
    let month = if month_index < 10 {
        month_index + 3
    } else {
        month_index - 9
    };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        since_midnight / 3600,
        since_midnight % 3600 / 60,
        since_midnight % 60
    )
}

/// The four parameters of `listIssues`, once validated.
struct IssueQuery<'a> {
    workspace: &'a str,
    project: &'a str,
    offset: u64,
}

/// `workspace_id`, `project_id`, `limit=100` and `offset`, each once, in any order, with plain
/// values (no percent-encoding): the query the real adapter sends. Anything else is `None`.
fn parse_issue_query(query: &str) -> Option<IssueQuery<'_>> {
    let (mut workspace, mut project, mut limit, mut offset) = (None, None, None, None);
    for pair in query.split('&') {
        let (name, value) = pair.split_once('=')?;
        let slot = match name {
            "workspace_id" => &mut workspace,
            "project_id" => &mut project,
            "limit" => &mut limit,
            "offset" => &mut offset,
            _ => return None,
        };
        if slot.replace(value).is_some() {
            return None;
        }
    }
    let plain_number = |text: &str| {
        (1..=10).contains(&text.len())
            && text.bytes().all(|b| b.is_ascii_digit())
            && (text == "0" || !text.starts_with('0'))
    };
    let (workspace, project, limit, offset) = (workspace?, project?, limit?, offset?);
    (is_uuid(workspace) && is_uuid(project) && limit == "100" && plain_number(offset))
        .then(|| offset.parse().ok())
        .flatten()
        .map(|offset| IssueQuery {
            workspace,
            project,
            offset,
        })
}

impl State {
    pub(crate) fn new(seed: Seed) -> Self {
        let mut taken = Vec::new();
        collect_ids(&Value::Object(seed.doc.clone()), &mut taken);
        Self {
            token: seed.token,
            doc: seed.doc,
            ids: IdGenerator::new(taken),
            log: Vec::new(),
            unexpected: Vec::new(),
            truncated: None,
            chat: chat::ChatRuntime::default(),
            writes: 0,
        }
    }

    /// The token the emulator accepts (for `Emulator::with_state`, which puts it back).
    pub(crate) fn token(&self) -> &str {
        &self.token
    }

    /// Replaces the document with a re-validated seed. The log, the unexpected requests and the
    /// IDs already handed out are kept, so nothing generated before collides with what comes next.
    pub(crate) fn reseed(&mut self, seed: Seed) {
        let mut taken = Vec::new();
        collect_ids(&Value::Object(seed.doc.clone()), &mut taken);
        self.ids.reserve(taken);
        self.token = seed.token;
        self.doc = seed.doc;
        self.chat = chat::ChatRuntime::default();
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

    /// Answers one request; returns the status, the JSON body and the value of the
    /// `X-Timeline-Truncated` header when the answer has one.
    pub(crate) fn handle(&mut self, request: &Request) -> (u16, Value, Option<String>) {
        // Only `listIssues`, `listAgentTasks`, `listIssueComments` and `listTaskMessages` take a
        // query string; on any other route it is outside the contract.
        let (bare, query) = match request.path.split_once('?') {
            Some((path, query)) => (path, Some(query)),
            None => (request.path.as_str(), None),
        };
        let found = route(&request.method, bare).filter(|(operation, _)| {
            query.is_none()
                || matches!(
                    *operation,
                    "listIssues"
                        | "listAgentTasks"
                        | "listIssueComments"
                        | "listTaskMessages"
                        | "listChatSessions"
                        | "listChatMessagesPage"
                )
        });
        let inspection = matches!(found, Some(("getEmulatorState" | "getEmulatorLog", _)));
        self.truncated = None;
        let outcome = match &found {
            Some((operation, ids)) => self.serve(operation, ids, query, request),
            None => Err(unexpected(
                501,
                format!("not in the contract: {} {}", request.method, request.path),
            )),
        };
        let (status, body) = match outcome {
            Ok(answer) => answer,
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
                self.truncated = None;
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
        (status, body, self.truncated.take())
    }

    fn serve(
        &mut self,
        operation: &str,
        ids: &[&str],
        query: Option<&str>,
        request: &Request,
    ) -> Outcome {
        if operation == "getConfig" {
            return ok!(self.config());
        }
        if request.header("authorization") != Some(format!("Bearer {}", self.token).as_str()) {
            return Err(refuse(401, "unauthorized"));
        }
        match operation {
            "getEmulatorState" => return ok!(self.dump()),
            "getEmulatorLog" => return ok!(self.log_value()),
            "listWorkspaces" => return ok!(self.workspaces()),
            "setEmulatorIssueStatus" => {
                let body = parse_body(&ISSUE_STATUS, &request.body)?;
                let id = ids.first().copied().unwrap_or_default();
                return self.set_issue_status(id, text(&body, "status"));
            }
            "finishEmulatorChatTurn" => {
                return self.finish_chat_turn(ids.first().copied().unwrap_or_default());
            }
            "setEmulatorRuntimeOwner" => {
                return self.set_runtime_owner(ids.first().copied().unwrap_or_default(), request);
            }
            _ => {}
        }
        // A run names the workspace by ID (D71); everything else by slug.
        let (header, want) = match request.header("x-workspace-id") {
            Some(id) => (Some(id), &self.workspace()["id"]),
            None => (
                request.header("x-workspace-slug"),
                &self.workspace()["slug"],
            ),
        };
        match header {
            None => return Err(refuse(400, "missing X-Workspace-Slug")),
            Some(value) if Some(value) != want.as_str() => {
                return Err(refuse(403, "not a member of this workspace"));
            }
            Some(_) => {}
        }
        match operation {
            "listIssueStatuses" => ok!(json!({"statuses": self.doc["statuses"]})),
            "listIssues" => self.list_issues(query.unwrap_or_default()),
            "listIssueRuns" => {
                let id = ids.first().copied().unwrap_or_default();
                ok!(self.issue_data("task_runs", id, json!([]))?)
            }
            "listIssuePullRequests" => self.pull_requests(ids.first().copied().unwrap_or_default()),
            "getIssueTimeline" => self.timeline(ids.first().copied().unwrap_or_default()),
            "listTaskMessages" => self.task_messages(ids.first().copied().unwrap_or(""), query),
            "listRuntimes" => ok!(self.doc["runtimes"].clone()),
            "listAgents" => ok!(self.live("agents")),
            "listWorkflows" => ok!(json!({"workflows": self.workflows()})),
            "listProjects" => ok!(json!({"projects": self.live("projects")})),
            "listProjectResources" => self.resources(ids.first().copied().unwrap_or_default()),
            "listAgentTasks" => self.agent_tasks(
                ids.first().copied().unwrap_or_default(),
                query.unwrap_or_default(),
            ),
            "getIssue" => self.issue(ids.first().copied().unwrap_or_default()),
            "listIssueChildren" => self.children(ids.first().copied().unwrap_or_default()),
            "listIssueComments" => {
                if query != Some("fold=false") {
                    return Err(unexpected(
                        400,
                        "the query does not follow listIssueComments in the contract".to_owned(),
                    ));
                }
                let id = ids.first().copied().unwrap_or_default();
                ok!(self.issue_data("comments", id, json!([]))?)
            }
            "listIssueWakeups" => {
                let id = ids.first().copied().unwrap_or_default();
                ok!(self.issue_data("wakeups", id, json!([]))?)
            }
            "getCurrentUser"
            | "createChatSession"
            | "listChatSessions"
            | "sendChatMessage"
            | "listChatMessagesPage"
            | "getChatPendingTask" => self.chat_op(operation, ids, query, request),
            _ => self.write(operation, ids, request),
        }
    }

    /// `listIssues`: one page of the issues of a project, in seed order.
    fn list_issues(&self, query: &str) -> Outcome {
        let Some(query) = parse_issue_query(query) else {
            // The reason is fixed: the (escaped) query is already in the log line.
            return Err(unexpected(
                400,
                "the query does not follow listIssues in the contract".to_owned(),
            ));
        };
        if self.workspace()["id"] != query.workspace {
            return Err(refuse(403, "not a member of this workspace"));
        }
        let issues: Vec<&Value> = self.doc["issues"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|issue| issue["project_id"] == query.project)
            .collect();
        let total = issues.len() as u64;
        let skip = usize::try_from(query.offset).unwrap_or(usize::MAX);
        let page: Vec<Value> = issues.into_iter().skip(skip).take(100).cloned().collect();
        ok!(
            // Multica's server shape: no `has_more`, `limit` or `offset` (its CLI adds those).
            json!({"created_by_user_id": "", "issues": page, "total": total})
        )
    }

    /// The per-issue data of the seed under `key`, or `empty` for a seeded issue without any.
    /// `listIssuePullRequests`: the seeded rows of the issue, as seeded; 404 for an unseeded issue.
    fn pull_requests(&self, issue: &str) -> Outcome {
        let rows = self.issue_data("pull_requests", issue, json!([]))?;
        ok!(json!({"pull_requests": rows}))
    }

    fn issue_data(&self, key: &str, id: &str, empty: Value) -> Result<Value, Failure> {
        if !self.has("issues", id) {
            return Err(refuse(404, "issue not found"));
        }
        Ok(self.doc[key].get(id).cloned().unwrap_or(empty))
    }

    /// `listTaskMessages`: the seeded messages of a run with `seq` greater than `since`, sorted, as
    /// a bare array (Multica has no paging). A run in no issue's `task_runs` is `404`; a `since`
    /// that is not a non-negative integer is `400`.
    fn task_messages(&self, run: &str, query: Option<&str>) -> Outcome {
        let since = match query {
            None => None,
            Some(query) => match query
                .strip_prefix("since=")
                .filter(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
                .and_then(|n| n.parse::<u64>().ok())
            {
                Some(n) => Some(n),
                None => {
                    return Err(unexpected(400, "invalid since parameter".to_owned()));
                }
            },
        };
        let known = self.doc["task_runs"]
            .as_object()
            .into_iter()
            .flat_map(|by_issue| by_issue.values())
            .filter_map(Value::as_array)
            .flatten()
            .any(|seeded| seeded["id"] == run);
        if !known {
            return Err(refuse(404, "task not found"));
        }
        let mut messages: Vec<Value> = self.doc["task_messages"]
            .get(run)
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter(|message| since.is_none_or(|since| message["seq"].as_u64() > Some(since)))
            .cloned()
            .collect();
        messages.sort_by_key(|message| message["seq"].as_u64());
        ok!(Value::Array(messages))
    }

    /// `listAgentTasks`: the agent's runs across every issue, newest first, at most `limit=20`.
    fn agent_tasks(&self, agent: &str, query: &str) -> Outcome {
        if query != "limit=20" {
            return Err(unexpected(
                400,
                "the query does not follow listAgentTasks in the contract".to_owned(),
            ));
        }
        if !self.has("agents", agent) {
            return Err(refuse(404, "agent not found"));
        }
        let mut runs: Vec<Value> = self.doc["task_runs"]
            .as_object()
            .into_iter()
            .flat_map(|by_issue| by_issue.values())
            .filter_map(Value::as_array)
            .flatten()
            .filter(|run| run["agent_id"] == agent)
            .cloned()
            .collect();
        // RFC 3339 in one zone sorts as text; ties keep the later-added run first.
        runs.reverse();
        runs.sort_by(|a, b| b["created_at"].as_str().cmp(&a["created_at"].as_str()));
        runs.truncate(20);
        ok!(Value::Array(runs))
    }

    /// `getIssue`: the seeded issue.
    fn issue(&self, id: &str) -> Outcome {
        self.doc["issues"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|issue| issue["id"] == id)
            .cloned()
            .map_or_else(|| Err(refuse(404, "issue not found")), |issue| ok!(issue))
    }

    /// `listIssueChildren`: the issues whose `parent_issue_id` is this issue, in seed order.
    fn children(&self, id: &str) -> Outcome {
        if !self.has("issues", id) {
            return Err(refuse(404, "issue not found"));
        }
        let rows = self.doc["issues"].as_array().into_iter().flatten();
        // As the real server answers (contract 1.10.2): the children under `issues`.
        let children: Vec<Value> = rows
            .filter(|issue| issue["parent_issue_id"] == id)
            .cloned()
            .collect();
        ok!(serde_json::json!({ "issues": children }))
    }

    /// `addIssueComment`: a comment, top-level or a reply under `parent_id` (a comment of the same
    /// issue, else 422). Its author is the agent of the issue's latest run
    /// (the run whose token wrote it), and its time moves on from the clock by one second per write.
    fn add_comment(&mut self, issue: &str, body: &Map<String, Value>) -> Outcome {
        if !self.has("issues", issue) {
            return Err(refuse(404, "issue not found"));
        }
        let parent = body.get("parent_id").and_then(Value::as_str);
        if let Some(parent) = parent
            && !self
                .issue_rows("comments", issue)
                .iter()
                .any(|c| c["id"] == parent)
        {
            return Err(refuse(422, "parent comment not found"));
        }
        let parent = parent.map_or(Value::Null, |id| json!(id));
        self.writes += 1;
        let author = self
            .issue_rows("task_runs", issue)
            .iter()
            .rev()
            .find_map(|run| run["agent_id"].as_str().map(str::to_owned))
            .unwrap_or_else(|| "00000000-0000-4000-8000-000000000000".to_owned());
        let at = later(self.doc["clock"].as_str().unwrap_or_default(), self.writes);
        let comment = json!({"id": self.ids.next_id(), "issue_id": issue, "author_type": "agent",
            "author_id": author, "content": text(body, "content"), "created_at": at,
            "parent_id": parent, "attachments": []});
        self.issue_rows("comments", issue).push(comment.clone());
        Ok((201, comment))
    }

    /// `updateIssue`: `{status}` moves the issue (and fires the wakeups it now meets);
    /// `{assignee_type, assignee_id}` assigns it to a live agent.
    fn update_issue(&mut self, issue: &str, body: &Map<String, Value>) -> Outcome {
        if !self.has("issues", issue) {
            return Err(refuse(404, "issue not found"));
        }
        if body.contains_key("status") {
            if body.len() != 1 {
                return Err(unexpected(
                    400,
                    "send {status} or an assignee, not both".to_owned(),
                ));
            }
            let status = text(body, "status");
            if !self.status_keys().contains(status) {
                return Err(refuse(422, "status not in the catalog"));
            }
            self.set_issue_status(issue, status)?;
        } else {
            if body.len() != 2
                || !body.contains_key("assignee_type")
                || !body.contains_key("assignee_id")
            {
                return Err(unexpected(
                    400,
                    "an assignee needs assignee_type and assignee_id".to_owned(),
                ));
            }
            let agent = text(body, "assignee_id");
            if !self.live_agent(&json!(agent)) {
                return Err(refuse(422, "agent not found"));
            }
            if let Some(row) = self.row("issues", issue) {
                row["assignee_type"] = json!("agent");
                row["assignee_id"] = json!(agent);
            }
        }
        self.issue(issue)
    }

    /// `setIssueMetadata`: one of the four keys `fogon` writes, as a string.
    fn set_metadata(&mut self, issue: &str, key: &str, body: &Map<String, Value>) -> Outcome {
        if !WRITABLE_METADATA.contains(&key) {
            return Err(unexpected(
                400,
                "a metadata key the contract does not allow".to_owned(),
            ));
        }
        let Some(row) = self.row("issues", issue) else {
            return Err(refuse(404, "issue not found"));
        };
        if !row["metadata"].is_object() {
            row["metadata"] = json!({});
        }
        row["metadata"][key] = body["value"].clone();
        self.issue(issue)
    }

    /// `createIssueWakeup`: adds a live `once` wakeup (Multica never deduplicates), and fires it at
    /// once when the open issue already meets its condition, as Multica's scheduler does at its
    /// next check; on a closed issue it is disabled at once.
    fn create_wakeup(&mut self, issue: &str, body: Map<String, Value>) -> Outcome {
        if !self.has("issues", issue) {
            return Err(refuse(404, "issue not found"));
        }
        if !self.has("agents", text(&body, "agent_id")) {
            return Err(refuse(422, "agent not found"));
        }
        let mut wakeup = body;
        wakeup.insert("id".to_owned(), json!(self.ids.next_id()));
        wakeup.insert("issue_id".to_owned(), json!(issue));
        wakeup.insert("enabled".to_owned(), json!(true));
        wakeup.insert("fire_count".to_owned(), json!(0));
        let wakeup = Value::Object(wakeup);
        self.issue_rows("wakeups", issue).push(wakeup.clone());
        let status = self.issue_status(issue);
        self.settle(issue, &status);
        Ok((
            201,
            self.issue_rows("wakeups", issue)
                .last()
                .cloned()
                .unwrap_or(wakeup),
        ))
    }

    /// `setEmulatorIssueStatus`: moves the issue and fires the wakeups it now meets.
    fn set_issue_status(&mut self, issue: &str, status: &str) -> Outcome {
        if !self.status_keys().contains(status) {
            return Err(refuse(400, "status not in the catalog"));
        }
        let Some(row) = self.doc["issues"]
            .as_array_mut()
            .into_iter()
            .flatten()
            .find(|row| row["id"] == issue)
        else {
            return Err(refuse(404, "issue not found"));
        };
        row["status"] = json!(status);
        ok!(json!({"fired": self.settle(issue, status)}))
    }

    /// What Multica does when an issue is at `status`: a closed issue (`done`, `cancelled`)
    /// disables every live wakeup without firing any (verified live, 2026-12-07); otherwise the
    /// wakeups the status meets fire.
    fn settle(&mut self, issue: &str, status: &str) -> Vec<Value> {
        if matches!(status, "done" | "cancelled") {
            let clock = self.doc["clock"].clone();
            for wakeup in self.issue_rows("wakeups", issue) {
                if wakeup["enabled"] == true {
                    wakeup["enabled"] = json!(false);
                    wakeup["disabled_at"] = clock.clone();
                }
            }
            return Vec::new();
        }
        self.fire(issue, status)
    }

    fn issue_status(&self, issue: &str) -> String {
        self.doc["issues"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|row| row["id"] == issue)
            .and_then(|row| row["status"].as_str())
            .unwrap_or_default()
            .to_owned()
    }

    /// The per-issue list under `key`, created empty when the issue has none.
    fn issue_rows(&mut self, key: &str, issue: &str) -> &mut Vec<Value> {
        let map = self.doc.entry(key.to_owned()).or_insert_with(|| json!({}));
        if !map.is_object() {
            *map = json!({});
        }
        let list = map
            .as_object_mut()
            .map(|m| m.entry(issue.to_owned()).or_insert_with(|| json!([])));
        match list {
            Some(Value::Array(rows)) => rows,
            _ => unreachable!("a per-issue list is an array"),
        }
    }

    /// Fires every live wakeup of `issue` whose condition `status` meets: counts the fire,
    /// disables a `once` wakeup, and queues a run of its agent. The queued runs, in wakeup order.
    fn fire(&mut self, issue: &str, status: &str) -> Vec<Value> {
        let clock = self.doc["clock"].clone();
        let meets = |w: &Value| {
            w["enabled"] == true
                && w["condition"]["type"] == "issue_field"
                && w["condition"]["field"] == "status"
                && w["condition"]["value"] == status
        };
        let due: Vec<usize> = self
            .issue_rows("wakeups", issue)
            .iter()
            .enumerate()
            .filter(|(_, w)| meets(w))
            .map(|(at, _)| at)
            .collect();
        let mut fired = Vec::new();
        for at in due {
            let run_id = self.ids.next_id();
            let wakeup = &mut self.issue_rows("wakeups", issue)[at];
            let count = wakeup["fire_count"].as_u64().unwrap_or(0) + 1;
            wakeup["fire_count"] = json!(count);
            wakeup["last_task_id"] = json!(run_id);
            if wakeup["mode"] == "once" {
                wakeup["enabled"] = json!(false);
            }
            let run = json!({
                "id": run_id,
                "issue_id": issue,
                "agent_id": wakeup["agent_id"],
                "status": "queued",
                "created_at": clock,
                "trigger": "wakeup",
                "instruction": wakeup["instruction"],
            });
            self.issue_rows("task_runs", issue).push(run.clone());
            fired.push(run);
        }
        fired
    }

    /// `getIssueTimeline`: the seeded entries, and the header when the seed says the log was cut.
    fn timeline(&mut self, id: &str) -> Outcome {
        let answer = self.issue_data("timelines", id, json!({"entries": []}))?;
        if let Some(cut) = answer["truncated"].as_str().filter(|cut| !cut.is_empty()) {
            self.truncated = Some(cut.to_owned());
        }
        ok!(answer["entries"].clone())
    }

    /// A write operation: the body is validated against the contract, then the state changes.
    fn write(&mut self, operation: &str, ids: &[&str], request: &Request) -> Outcome {
        let body = match body_schema(operation) {
            Some(shape) => parse_body(shape, &request.body)?,
            None => Map::new(),
        };
        let id = ids.first().copied().unwrap_or_default();
        match operation {
            "updateWorkspaceRepos" => self.update_repos(id, &body),
            "createIssueStatus" => self.create_status(body),
            "createAgent" => self.create_agent(body),
            "updateAgent" => self.update_agent(id, body),
            "archiveAgent" => self.archive("agents", id, "agent"),
            "createWorkflow" => self.save_workflow(None, &body),
            "updateWorkflow" => self.save_workflow(Some(id), &body),
            "createProject" => self.create_project(&body),
            "updateProjectTitle" => self.update_title(id, &body),
            "archiveProject" => self.archive("projects", id, "project"),
            "setProjectWorkflow" => self.set_workflow(id, &body),
            "addProjectRepo" => self.add_repo(id, &body),
            "removeProjectResource" => {
                self.remove_resource(id, ids.get(1).copied().unwrap_or_default())
            }
            "createIssueWakeup" => self.create_wakeup(id, body),
            "addIssueComment" => self.add_comment(id, &body),
            "updateIssue" => self.update_issue(id, &body),
            "setIssueMetadata" => {
                self.set_metadata(id, ids.get(1).copied().unwrap_or_default(), &body)
            }
            _ => Err(unexpected(501, format!("not implemented: {operation}"))),
        }
    }

    fn rows(&mut self, key: &str) -> Result<&mut Vec<Value>, Failure> {
        self.doc
            .get_mut(key)
            .and_then(Value::as_array_mut)
            .ok_or_else(|| refuse(500, "the state is malformed"))
    }

    fn row(&mut self, key: &str, id: &str) -> Option<&mut Value> {
        let rows = self.doc.get_mut(key)?.as_array_mut()?;
        rows.iter_mut().find(|row| row["id"] == id)
    }

    fn has(&self, key: &str, id: &str) -> bool {
        let mut rows = self.doc[key].as_array().into_iter().flatten();
        rows.any(|row| row["id"] == id)
    }

    fn status_keys(&self) -> HashSet<&str> {
        let rows = self.doc["statuses"].as_array().into_iter().flatten();
        rows.filter_map(|row| row["key"].as_str()).collect()
    }

    /// Whether a non-archived agent other than `except` already has this name.
    fn name_taken(&self, name: &str, except: &str) -> bool {
        let mut agents = self.doc["agents"].as_array().into_iter().flatten();
        agents.any(|a| a["archived_at"].is_null() && a["name"] == name && a["id"] != except)
    }

    fn update_repos(&mut self, id: &str, body: &Map<String, Value>) -> Outcome {
        if self.workspace()["id"] != id {
            return Err(refuse(404, "workspace not found"));
        }
        if self.workspace()["role"] == "member" {
            return Err(refuse(403, "requires the owner or admin role"));
        }
        let mut seen = HashSet::new();
        let mut kept = Vec::new();
        for repo in body["repos"].as_array().into_iter().flatten() {
            let url = repo["url"].as_str().unwrap_or_default().trim();
            if !is_git_url(url) {
                return Err(refuse(400, "not an http(s) or ssh git URL"));
            }
            if seen.insert(url.to_owned()) {
                let mut entry = repo.clone();
                entry["url"] = json!(url);
                kept.push(entry);
            }
        }
        self.doc["workspace"]["repos"] = Value::Array(kept);
        ok!(self.workspace().clone())
    }

    fn create_status(&mut self, body: Map<String, Value>) -> Outcome {
        let key = text(&body, "key");
        if self.status_keys().contains(key) {
            return Err(refuse(409, "the status key already exists"));
        }
        let status = Value::Object(body);
        self.rows("statuses")?.push(status.clone());
        Ok((201, status))
    }

    fn create_agent(&mut self, mut body: Map<String, Value>) -> Outcome {
        if !self.has("runtimes", text(&body, "runtime_id")) {
            return Err(refuse(400, "runtime not found"));
        }
        if self.name_taken(text(&body, "name"), "") {
            return Err(refuse(409, "an agent with this name exists"));
        }
        body.insert("id".to_owned(), json!(self.ids.next_id()));
        body.insert("archived_at".to_owned(), Value::Null);
        body.insert("custom_env".to_owned(), json!({}));
        let agent = Value::Object(body);
        self.rows("agents")?.push(agent.clone());
        Ok((201, agent))
    }

    fn update_agent(&mut self, id: &str, body: Map<String, Value>) -> Outcome {
        if !self.has("agents", id) {
            return Err(refuse(404, "agent not found"));
        }
        if body.contains_key("runtime_id") && !self.has("runtimes", text(&body, "runtime_id")) {
            return Err(refuse(400, "runtime not found"));
        }
        if body.contains_key("name") && self.name_taken(text(&body, "name"), id) {
            return Err(refuse(409, "an agent with this name exists"));
        }
        let agent = self
            .row("agents", id)
            .ok_or_else(|| refuse(404, "agent not found"))?;
        for (key, value) in body {
            agent[key.as_str()] = value;
        }
        ok!(agent.clone())
    }

    /// Sets `archived_at` to the clock; an already archived entity keeps its date.
    fn archive(&mut self, key: &str, id: &str, what: &str) -> Outcome {
        let clock = self.doc["clock"].clone();
        let row = self
            .row(key, id)
            .ok_or_else(|| refuse(404, &format!("{what} not found")))?;
        if row["archived_at"].is_null() {
            row["archived_at"] = clock;
        }
        ok!(row.clone())
    }

    /// The steps as sent, checked against the catalog and the agents, with `todo` first and `done`
    /// and `cancelled` last when missing.
    fn complete_steps(&self, sent: &Value) -> Result<Value, Failure> {
        let catalog = self.status_keys();
        let mut seen = HashSet::new();
        let mut steps = Vec::new();
        for step in sent.as_array().into_iter().flatten() {
            let key = step["status_key"].as_str().unwrap_or_default();
            if !catalog.contains(key) {
                return Err(refuse(400, "a step names a status outside the catalog"));
            }
            if !seen.insert(key.to_owned()) {
                return Err(refuse(400, "a status appears in two steps"));
            }
            for link in ["next_status_key", "back_status_key"] {
                if step[link].as_str().is_some_and(|to| !catalog.contains(to)) {
                    return Err(refuse(400, "a step links to a status outside the catalog"));
                }
            }
            if step["handler"]["type"] == "agent" && !self.live_agent(&step["handler"]["id"]) {
                return Err(refuse(400, "a step handler is not a live agent"));
            }
            let mut step = step.clone();
            if step.get("instructions").is_none() {
                step["instructions"] = json!("");
            }
            steps.push(step);
        }
        let blank =
            |key: &str| json!({"status_key": key, "handler": {"type": "none"}, "instructions": ""});
        if !seen.contains("todo") {
            steps.insert(0, blank("todo"));
        }
        for key in ["done", "cancelled"] {
            if !seen.contains(key) {
                steps.push(blank(key));
            }
        }
        Ok(Value::Array(steps))
    }

    fn live_agent(&self, id: &Value) -> bool {
        let mut agents = self.doc["agents"].as_array().into_iter().flatten();
        agents.any(|a| a["id"] == *id && a["archived_at"].is_null())
    }

    fn save_workflow(&mut self, id: Option<&str>, body: &Map<String, Value>) -> Outcome {
        if id.is_some_and(|id| !self.has("workflows", id)) {
            return Err(refuse(404, "workflow not found"));
        }
        let steps = self.complete_steps(&body["steps"])?;
        let (name, description) = (body["name"].clone(), body["description"].clone());
        let (status, id) = if let Some(id) = id {
            let flow = self
                .row("workflows", id)
                .ok_or_else(|| refuse(404, "workflow not found"))?;
            flow["name"] = name;
            flow["description"] = description;
            flow["steps"] = steps;
            (200, id.to_owned())
        } else {
            let id = self.ids.next_id();
            let flow = json!({"id": id, "name": name, "description": description,
                "is_default": false, "steps": steps});
            self.rows("workflows")?.push(flow);
            (201, id)
        };
        let flows = self.workflows();
        let flow = flows
            .as_array()
            .into_iter()
            .flatten()
            .find(|f| f["id"] == id);
        Ok((status, flow.cloned().unwrap_or(Value::Null)))
    }

    fn create_project(&mut self, body: &Map<String, Value>) -> Outcome {
        if !self.has("workflows", text(body, "workflow_id")) {
            return Err(refuse(400, "workflow not found"));
        }
        let id = self.ids.next_id();
        let mut resources = Vec::new();
        for resource in body["resources"].as_array().into_iter().flatten() {
            resources.push(self.new_resource(resource));
        }
        let project = json!({"id": id, "title": body["title"], "workflow_id": body["workflow_id"],
            "archived_at": null});
        self.rows("projects")?.push(project.clone());
        self.resource_map()?.insert(id, Value::Array(resources));
        Ok((201, project))
    }

    fn new_resource(&mut self, write: &Value) -> Value {
        json!({"id": self.ids.next_id(), "resource_type": write["resource_type"],
            "resource_ref": write["resource_ref"]})
    }

    fn resource_map(&mut self) -> Result<&mut Map<String, Value>, Failure> {
        self.doc
            .get_mut("resources")
            .and_then(Value::as_object_mut)
            .ok_or_else(|| refuse(500, "the state is malformed"))
    }

    fn update_title(&mut self, id: &str, body: &Map<String, Value>) -> Outcome {
        let project = self
            .row("projects", id)
            .ok_or_else(|| refuse(404, "project not found"))?;
        project["title"] = body["title"].clone();
        ok!(project.clone())
    }

    fn set_workflow(&mut self, id: &str, body: &Map<String, Value>) -> Outcome {
        if !self.has("projects", id) {
            return Err(refuse(404, "project not found"));
        }
        if !self.has("workflows", text(body, "workflow_id")) {
            return Err(refuse(400, "workflow not found"));
        }
        let project = self
            .row("projects", id)
            .ok_or_else(|| refuse(404, "project not found"))?;
        project["workflow_id"] = body["workflow_id"].clone();
        ok!(project.clone())
    }

    fn add_repo(&mut self, project: &str, body: &Map<String, Value>) -> Outcome {
        if !self.has("projects", project) {
            return Err(refuse(404, "project not found"));
        }
        let url = &body["resource_ref"]["url"];
        let held = self.doc["resources"][project]
            .as_array()
            .into_iter()
            .flatten();
        if held.into_iter().any(|r| r["resource_ref"]["url"] == *url) {
            return Err(refuse(409, "the repository is already attached"));
        }
        let resource = self.new_resource(&Value::Object(body.clone()));
        let list = self
            .resource_map()?
            .entry(project.to_owned())
            .or_insert_with(|| json!([]));
        if let Some(list) = list.as_array_mut() {
            list.push(resource.clone());
        }
        Ok((201, resource))
    }

    fn remove_resource(&mut self, project: &str, resource: &str) -> Outcome {
        if !self.has("projects", project) {
            return Err(refuse(404, "project not found"));
        }
        let list = self
            .resource_map()?
            .get_mut(project)
            .and_then(Value::as_array_mut);
        let at = list
            .as_ref()
            .and_then(|list| list.iter().position(|r| r["id"] == resource));
        match (list, at) {
            (Some(list), Some(at)) => {
                list.remove(at);
                ok!(json!({}))
            }
            _ => Err(refuse(404, "resource not found")),
        }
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
        ok!(json!({"resources": self.doc["resources"].get(project).cloned().unwrap_or(json!([]))}))
    }
}

/// Parses a request body and checks it against the write schema of its operation.
fn parse_body(shape: &'static ObjectSchema, raw: &[u8]) -> Result<Map<String, Value>, Failure> {
    let body: Value = serde_json::from_slice(raw)
        .map_err(|_| unexpected(400, "the body is not valid JSON".to_owned()))?;
    validate(&body, &Schema::Object(shape), "body").map_err(|reason| unexpected(400, reason))?;
    match body {
        Value::Object(map) => Ok(map),
        _ => Err(unexpected(400, "the body is not an object".to_owned())),
    }
}

/// A string field of a validated body.
fn text<'a>(body: &'a Map<String, Value>, key: &str) -> &'a str {
    body.get(key).and_then(Value::as_str).unwrap_or_default()
}

/// `http://`, `https://`, `ssh://` or `user@host:path`.
fn is_git_url(url: &str) -> bool {
    if url.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return false;
    }
    for scheme in ["http://", "https://", "ssh://"] {
        if let Some(rest) = url.strip_prefix(scheme) {
            return !rest.is_empty();
        }
    }
    url.split_once('@').is_some_and(|(user, rest)| {
        !user.is_empty()
            && !user.contains([':', '/'])
            && rest
                .split_once(':')
                .is_some_and(|(host, path)| !host.is_empty() && !path.is_empty())
    })
}

/// Every UUID held in the document, as a value or as a map key.
fn collect_ids(value: &Value, out: &mut Vec<String>) {
    match value {
        Value::String(text) if is_uuid(text) => out.push(text.clone()),
        Value::Array(items) => items.iter().for_each(|item| collect_ids(item, out)),
        Value::Object(map) => {
            for (key, item) in map {
                if is_uuid(key) {
                    out.push(key.clone());
                }
                collect_ids(item, out);
            }
        }
        _ => {}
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
        assert_eq!(operations.len(), 41);
        for operation in operations {
            assert!(
                ROUTES.iter().any(|(_, _, op)| *op == operation),
                "{operation} has no route"
            );
        }
    }

    #[test]
    fn written_comments_move_the_clock_on_second_by_second() {
        assert_eq!(later("2026-01-01T00:00:00Z", 1), "2026-01-01T00:00:01Z");
        assert_eq!(later("2026-12-31T23:59:59Z", 2), "2027-01-01T00:00:01Z");
        assert_eq!(later("2028-02-28T23:59:59Z", 1), "2028-02-29T00:00:00Z");
        assert_eq!(later("not a time", 5), "not a time");
    }

    #[test]
    fn colors_are_six_lowercase_hex_digits() {
        assert!(is_color("#0a1b2c"));
        assert!(!is_color("0a1b2c"));
        assert!(!is_color("#0A1B2C"));
        assert!(!is_color("#0a1b2"));
    }
}
