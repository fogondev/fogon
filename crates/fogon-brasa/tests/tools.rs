//! The agent's tools through their public interface: the work tools over the control plane and
//! Brasa's memory for the project of the run.

#![allow(clippy::unwrap_used, clippy::expect_used)] // test code

use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use brasa_core::Brasa;
use brasa_core::application::ports::{MemoryStore as _, Query};
use brasa_core::application::ports::{NoEvidence, SystemClock};
use brasa_core::domain::ContextPack;
use brasa_core::domain::{
    AgentId, NewEntry, Policy, ProfileId, Provenance, SpaceId, Tier, Timestamp,
};
use brasa_sqlite::SqliteStore;
use fogon_brasa::{
    BrasaTools, MemoryTools, ProjectWorkspaces, WorkTools, agent_space, project_identity,
    project_space,
};
use fogon_core::work::application::{
    MemoryPacks as _, PostMessage, PullStatsError, StaticPullStats, ToolHost as _,
};
use fogon_core::work::domain::{
    AgentName, ClaimRequest, Origin, PathPattern, PullChange, Repo, Run, Ticket, TicketStatus,
};
use fogon_core::work::runtime::{ToolCall, ToolReply};
use fogon_core::work::testing::Harness;
use serde_json::{Value, json};

fn call(tool: &str, arguments: &Value) -> ToolCall {
    ToolCall {
        tool: tool.to_owned(),
        arguments: arguments.to_string(),
    }
}

/// A harness with one claimed run on FOGO-1.
async fn claimed() -> (Harness, Run, Ticket) {
    let harness = Harness::new();
    harness
        .plane
        .post_message(PostMessage {
            project: "fogon".to_owned(),
            ticket: None,
            text: "build the thing\nwith care".to_owned(),
            submission_id: None,
            origin: Origin::Chat,
        })
        .await
        .unwrap();
    let task = harness
        .plane
        .claim_once(&ClaimRequest {
            runtime: "local".to_owned(),
            free_slots: 1,
            providers: vec!["claude-code".to_owned()],
            labels: vec![],
            talk: false,
        })
        .await
        .unwrap()
        .expect("a run");
    (harness, task.run, task.ticket)
}

fn json_of(reply: &ToolReply) -> Value {
    serde_json::from_str(&reply.content).expect("a JSON reply")
}

#[derive(Default)]
struct FakeMemory {
    calls: Mutex<Vec<String>>,
    proposals: Mutex<Vec<String>>,
}

#[async_trait]
impl MemoryTools for FakeMemory {
    async fn call(&self, ticket: &Ticket, call: &ToolCall) -> Option<ToolReply> {
        if call.tool != "recall" {
            return None;
        }
        self.calls
            .lock()
            .unwrap()
            .push(format!("{}:{}", ticket.project, call.tool));
        Some(ToolReply {
            content: "remembered".to_owned(),
            is_error: false,
        })
    }

    async fn propose(&self, _: &Ticket, reflection: &str) -> Result<(), String> {
        self.proposals.lock().unwrap().push(reflection.to_owned());
        Ok(())
    }
}

#[tokio::test]
async fn get_ticket_returns_the_ticket_and_its_thread() {
    let (harness, run, _) = claimed().await;
    let tools = WorkTools::new(harness.plane.clone());
    let reply = tools.call(&run, &call("get_ticket", &json!({}))).await;
    assert!(!reply.is_error, "{}", reply.content);
    let body = json_of(&reply);
    assert_eq!(body["key"], "FOGO-1");
    assert_eq!(body["project"], "fogon");
    assert_eq!(body["title"], "build the thing");
    assert_eq!(body["status"], "in_progress");
    assert_eq!(body["messages"][0]["author"], "human");
}

#[tokio::test]
async fn deliver_result_moves_the_ticket_and_keeps_the_result_after_the_run_closes() {
    for (outcome, status) in [
        ("done", TicketStatus::Done),
        ("review", TicketStatus::InReview),
        ("blocked", TicketStatus::Blocked),
    ] {
        let (harness, run, ticket) = claimed().await;
        harness.plane.start(&run.id, "local").await.unwrap();
        let tools = WorkTools::new(harness.plane.clone());
        let reply = tools
            .call(
                &run,
                &call(
                    "deliver_result",
                    &json!({"outcome": outcome, "summary": "all done", "pull_requests": ["https://github.com/acme/web/pull/7"]}),
                ),
            )
            .await;
        assert!(!reply.is_error, "{}", reply.content);
        assert_eq!(json_of(&reply)["status"], status.as_str());
        // The runtime closes the run with its last message: it must not undo the delivery.
        let mut completion = fogon_core::work::application::Completion::succeeded();
        completion.result = Some(fogon_core::work::domain::TicketResult {
            summary: "the last message".to_owned(),
            pull_requests: Vec::new(),
        });
        harness
            .plane
            .complete(&run.id, "local", completion)
            .await
            .unwrap();
        let after = harness.plane.ticket(&ticket.key).await.unwrap();
        assert_eq!(after.status, status, "{outcome}");
        let result = after.result.expect("a result");
        assert_eq!(result.summary, "all done");
        assert_eq!(result.pull_requests, ["https://github.com/acme/web/pull/7"]);
    }
}

#[tokio::test]
async fn deliver_result_refuses_what_is_not_an_outcome_or_not_a_pull_request() {
    let (harness, run, ticket) = claimed().await;
    let tools = WorkTools::new(harness.plane.clone());
    for arguments in [
        json!({"outcome": "great", "summary": "x"}),
        json!({"outcome": "done", "summary": "  "}),
        json!({"outcome": "done", "summary": "x", "pull_requests": ["javascript:alert(1)"]}),
        json!({"outcome": "done"}),
        json!({"outcome": "done", "summary": "x", "extra": 1}),
    ] {
        let reply = tools.call(&run, &call("deliver_result", &arguments)).await;
        assert!(reply.is_error, "{arguments}");
    }
    let still = harness.plane.ticket(&ticket.key).await.unwrap();
    assert_eq!(still.status, TicketStatus::InProgress, "nothing moved");
    assert!(still.result.is_none());
}

#[tokio::test]
async fn deliver_result_hands_the_reflection_to_memory_as_a_proposal() {
    let (harness, run, _) = claimed().await;
    let memory = Arc::new(FakeMemory::default());
    let tools = WorkTools::new(harness.plane.clone()).with_memory(memory.clone());
    let reply = tools
        .call(
            &run,
            &call(
                "deliver_result",
                &json!({"outcome": "done", "summary": "ok", "reflection": "run cargo fmt first"}),
            ),
        )
        .await;
    assert!(!reply.is_error);
    assert_eq!(json_of(&reply)["reflection_proposed"], true);
    assert_eq!(*memory.proposals.lock().unwrap(), ["run cargo fmt first"]);
}

#[tokio::test]
async fn link_pr_adds_a_pull_request_once() {
    let (harness, run, ticket) = claimed().await;
    let tools = WorkTools::new(harness.plane.clone());
    let url = "https://github.com/acme/web/pull/9";
    for _ in 0..2 {
        let reply = tools
            .call(&run, &call("link_pr", &json!({"url": url})))
            .await;
        assert!(!reply.is_error, "{}", reply.content);
    }
    let after = harness.plane.ticket(&ticket.key).await.unwrap();
    assert_eq!(after.result.unwrap().pull_requests, [url]);
    let bad = tools
        .call(
            &run,
            &call("link_pr", &json!({"url": "file:///etc/passwd"})),
        )
        .await;
    assert!(bad.is_error);
}

#[tokio::test]
async fn link_pr_refuses_a_pull_request_the_pr_guardrails_refuse_and_the_agent_reads_why() {
    let (harness, run, ticket) = claimed().await;
    let mut project = harness.plane.projects().await.unwrap().remove(0);
    project.guardrails.pr.max_lines = Some(100);
    project.guardrails.pr.protected_paths = vec![PathPattern::new(".github/**").unwrap()];
    project.repos = vec![Repo {
        url: "https://github.com/acme/web.git".to_owned(),
        home: true,
    }];
    harness.plane.apply_project(project).await.unwrap();
    let url = "https://github.com/acme/web/pull/9";
    let stats = |change: Result<PullChange, PullStatsError>| {
        WorkTools::new(
            harness
                .plane
                .clone()
                .with_pull_stats(Arc::new(StaticPullStats(change))),
        )
    };
    let change = |additions, deletions, file: &str| PullChange {
        additions,
        deletions,
        files: vec![file.to_owned()],
    };
    let link = |tools: WorkTools| {
        let run = run.clone();
        async move {
            tools
                .call(&run, &call("link_pr", &json!({"url": url})))
                .await
        }
    };

    let over = link(stats(Ok(change(90, 60, "src/a.rs")))).await;
    assert!(over.is_error);
    assert!(
        over.content.contains("150 lines (90 added + 60 deleted)"),
        "{}",
        over.content
    );
    assert!(over.content.contains("100"), "{}", over.content);

    let protected = link(stats(Ok(change(1, 1, ".github/workflows/ci.yml")))).await;
    assert!(protected.is_error);
    assert!(
        protected.content.contains(".github/workflows/ci.yml"),
        "{}",
        protected.content
    );

    let after = harness.plane.ticket(&ticket.key).await.unwrap();
    assert!(
        after.result.is_none_or(|r| r.pull_requests.is_empty()),
        "nothing was linked"
    );
    let fine = link(stats(Ok(change(30, 20, "src/a.rs")))).await;
    assert!(!fine.is_error, "{}", fine.content);
    let after = harness.plane.ticket(&ticket.key).await.unwrap();
    assert_eq!(after.result.unwrap().pull_requests, [url]);
}

#[tokio::test]
async fn report_problem_is_acknowledged_and_a_bad_kind_is_not() {
    let (harness, run, _) = claimed().await;
    let tools = WorkTools::new(harness.plane.clone());
    let ok = tools
        .call(
            &run,
            &call(
                "report_problem",
                &json!({"kind": "credential", "summary": "gh token rejected"}),
            ),
        )
        .await;
    assert!(!ok.is_error);
    assert!(ok.content.contains("Report recorded"));
    let bad = tools
        .call(
            &run,
            &call(
                "report_problem",
                &json!({"kind": "gremlins", "summary": "boo"}),
            ),
        )
        .await;
    assert!(bad.is_error);
}

#[tokio::test]
async fn other_tools_go_to_memory_and_an_unknown_one_is_an_error() {
    let (harness, run, _) = claimed().await;
    let memory = Arc::new(FakeMemory::default());
    let tools = WorkTools::new(harness.plane.clone()).with_memory(memory.clone());
    let reply = tools.call(&run, &call("recall", &json!({}))).await;
    assert_eq!(reply.content, "remembered");
    assert_eq!(*memory.calls.lock().unwrap(), ["fogon:recall"]);
    let unknown = tools.call(&run, &call("rm_rf", &json!({}))).await;
    assert!(unknown.is_error);
    let bare = WorkTools::new(harness.plane.clone());
    assert!(bare.call(&run, &call("recall", &json!({}))).await.is_error);
}

async fn brasa() -> BrasaTools {
    let store = SqliteStore::open_in_memory().await.unwrap();
    BrasaTools::new(Arc::new(Brasa::new(
        store,
        NoEvidence,
        SystemClock,
        Policy::default(),
    )))
}

#[tokio::test]
async fn memory_tools_work_on_the_project_of_the_run_and_its_ticket() {
    let (_, _, ticket) = claimed().await;
    let memory = brasa().await;
    let remembered = memory
        .call(
            &ticket,
            &call(
                "remember",
                &json!({"task": "FOGO-1", "text": "the build lives in make ci"}),
            ),
        )
        .await
        .expect("a memory tool");
    assert!(!remembered.is_error, "{}", remembered.content);
    let found = memory
        .call(
            &ticket,
            &call("recall", &json!({"task": "FOGO-1", "query": "make ci"})),
        )
        .await
        .unwrap();
    assert!(found.content.contains("make ci"), "{}", found.content);
    // Another ticket's key is not this run's task: Brasa's host refuses the claim.
    let other = memory
        .call(
            &ticket,
            &call("remember", &json!({"task": "FOGO-99", "text": "nope"})),
        )
        .await
        .unwrap();
    assert!(other.is_error);
    assert!(
        memory
            .call(&ticket, &call("get_ticket", &json!({})))
            .await
            .is_none()
    );
}

#[tokio::test]
async fn the_pack_of_a_turn_holds_the_notes_of_the_ticket() {
    let (_, _, ticket) = claimed().await;
    let memory = brasa().await;
    memory
        .call(
            &ticket,
            &call(
                "remember",
                &json!({"task": "FOGO-1", "text": "needle fact"}),
            ),
        )
        .await
        .unwrap();
    let pack = memory.pack(&ticket, &[]).await.unwrap().expect("a pack");
    assert!(pack.contains("needle fact"), "{pack}");
    assert!(pack.contains("FOGO-1"));
}

#[test]
fn spaces_are_named_by_workspace_and_never_collide() {
    let name = |space: Result<SpaceId, brasa_core::domain::IdError>| {
        space.map(|s| s.to_string()).map_err(|e| e.to_string())
    };
    let table = [
        ("default", "shop", "default/shop", "default/agents/shop"),
        ("acme", "fogon", "acme/fogon", "acme/agents/fogon"),
        // A project can be called `agents`: its space has two segments, an agent's has three.
        ("acme", "agents", "acme/agents", "acme/agents/agents"),
    ];
    for (workspace, name_in, project, agent) in table {
        assert_eq!(name(project_space(workspace, name_in)), Ok(project.into()));
        assert_eq!(name(agent_space(workspace, name_in)), Ok(agent.into()));
    }
    // No project space is ever an agent space, whatever the names.
    assert_ne!(
        project_space("acme", "agents").unwrap(),
        agent_space("acme", "agents").unwrap()
    );
    for bad in ["", "A", "a/b", "..", "a b"] {
        assert!(project_space("acme", bad).is_err(), "{bad:?}");
        assert!(agent_space("acme", bad).is_err(), "{bad:?}");
        assert!(project_space(bad, "shop").is_err(), "{bad:?}");
    }
    let identity = project_identity("acme", "fogon").unwrap();
    assert_eq!(identity.space.to_string(), "acme/fogon");
    assert_eq!(identity.agent.to_string(), "fogon");
}

struct InWorkspace(&'static str);

#[async_trait]
impl ProjectWorkspaces for InWorkspace {
    async fn workspace_of(&self, project: &str) -> Result<Option<String>, String> {
        Ok((project == "fogon").then(|| self.0.to_owned()))
    }

    async fn default_agent_of(&self, _: &str) -> Result<Option<String>, String> {
        Ok(None)
    }

    async fn projects_in(&self, _: &str) -> Result<Vec<String>, String> {
        Ok(vec!["fogon".to_owned()])
    }
}

async fn written_in(workspaces: Option<&'static str>) -> Vec<String> {
    let (_, _, ticket) = claimed().await;
    let store = SqliteStore::open_in_memory().await.unwrap();
    let mut memory = BrasaTools::new(Arc::new(Brasa::new(
        store.clone(),
        NoEvidence,
        SystemClock,
        Policy::default(),
    )));
    if let Some(workspace) = workspaces {
        memory = memory.in_workspaces(Arc::new(InWorkspace(workspace)));
    }
    let reply = memory
        .call(
            &ticket,
            &call(
                "remember",
                &json!({"task": "FOGO-1", "text": "the build lives in make ci"}),
            ),
        )
        .await
        .expect("a memory tool");
    assert!(!reply.is_error, "{}", reply.content);
    let mut found = vec![];
    for space in ["fogon", "default/fogon", "acme/fogon", "acme/agents/fogon"] {
        let entries = store
            .find(&Query::space(SpaceId::new(space).unwrap(), 10))
            .await
            .unwrap();
        if !entries.is_empty() {
            found.push(space.to_owned());
        }
    }
    found
}

#[tokio::test]
async fn a_run_writes_to_the_space_of_its_workspace_and_project() {
    assert_eq!(written_in(Some("acme")).await, ["acme/fogon"]);
}

#[tokio::test]
async fn without_workspaces_a_run_writes_to_the_default_workspace() {
    assert_eq!(written_in(None).await, ["default/fogon"]);
}

// --- T6.2: the context pack reads the project space and the agent space (D146) ---

/// Where each project lives, its default agent, and the projects of each workspace.
struct Layout {
    /// `(project, workspace, default agent)`.
    projects: Vec<(&'static str, &'static str, Option<&'static str>)>,
}

#[async_trait]
impl ProjectWorkspaces for Layout {
    async fn workspace_of(&self, project: &str) -> Result<Option<String>, String> {
        Ok(self
            .projects
            .iter()
            .find(|(name, _, _)| *name == project)
            .map(|(_, workspace, _)| (*workspace).to_owned()))
    }

    async fn default_agent_of(&self, project: &str) -> Result<Option<String>, String> {
        Ok(self
            .projects
            .iter()
            .find(|(name, _, _)| *name == project)
            .and_then(|(_, _, agent)| agent.map(str::to_owned)))
    }

    async fn projects_in(&self, workspace: &str) -> Result<Vec<String>, String> {
        Ok(self
            .projects
            .iter()
            .filter(|(_, ws, _)| *ws == workspace)
            .map(|(name, _, _)| (*name).to_owned())
            .collect())
    }
}

fn layout(default_agent: Option<&'static str>) -> Layout {
    Layout {
        projects: vec![
            ("fogon", "acme", default_agent),
            ("shop", "acme", None),
            ("blog", "acme", None),
            ("other", "rival", None),
        ],
    }
}

fn brasa_over(store: &SqliteStore, workspaces: Layout) -> BrasaTools {
    BrasaTools::new(Arc::new(Brasa::new(
        store.clone(),
        NoEvidence,
        SystemClock,
        Policy::default(),
    )))
    .in_workspaces(Arc::new(workspaces))
}

/// A semantic entry (always pushed into a pack) in `space`.
async fn seed(store: &SqliteStore, space: &str, text: &str) {
    store
        .insert(NewEntry {
            space: SpaceId::new(space).unwrap(),
            profile: ProfileId::new(fogon_brasa::PROJECT_PROFILE).unwrap(),
            tier: Tier::Semantic,
            text: text.to_owned(),
            provenance: Provenance {
                agent: Some(AgentId::new("seeder").unwrap()),
                task: None,
                tainted: false,
            },
            evidence: vec![],
            supersedes: vec![],
            created_at: Timestamp::from_unix(1),
            valid_until: None,
        })
        .await
        .unwrap();
}

/// `count` entries of about 100 tokens each, every one carrying `tag` and its number.
async fn seed_many(store: &SqliteStore, space: &str, tag: &str, count: usize) {
    for n in 0..count {
        let text = format!("{tag}-{n:03} {}", "x".repeat(400));
        seed(store, space, &text).await;
    }
}

fn run_of(ticket: &Ticket, agent: Option<&str>) -> Ticket {
    let mut ticket = ticket.clone();
    ticket.agent = agent.map(|a| AgentName::new(a).unwrap());
    ticket
}

fn mentions(pack: &str, tag: &str) -> usize {
    pack.matches(&format!("{tag}-")).count()
}

#[tokio::test]
async fn the_pack_holds_entries_of_the_project_and_of_the_agent() {
    let (_, _, ticket) = claimed().await;
    let store = SqliteStore::open_in_memory().await.unwrap();
    seed(&store, "acme/fogon", "project-fact build with make ci").await;
    seed(
        &store,
        "acme/agents/reviewer",
        "agent-fact review small diffs",
    )
    .await;
    let memory = brasa_over(&store, layout(None));
    let pack = memory
        .pack(&run_of(&ticket, Some("reviewer")), &[])
        .await
        .unwrap()
        .unwrap();
    assert!(pack.contains("project-fact"), "{pack}");
    assert!(pack.contains("agent-fact"), "{pack}");
    assert!(pack.contains("[agent reviewer]"), "{pack}");
    // The project's items come first.
    assert!(
        pack.find("project-fact") < pack.find("agent-fact"),
        "{pack}"
    );
}

#[tokio::test]
async fn without_an_agent_on_the_ticket_the_default_agent_of_the_project_is_read() {
    let (_, _, ticket) = claimed().await;
    let store = SqliteStore::open_in_memory().await.unwrap();
    seed(&store, "acme/agents/builder", "agent-fact from the default").await;
    let memory = brasa_over(&store, layout(Some("builder")));
    let pack = memory
        .pack(&run_of(&ticket, None), &[])
        .await
        .unwrap()
        .unwrap();
    assert!(pack.contains("agent-fact"), "{pack}");
    // A ticket's own agent wins over the project's default.
    let named = memory
        .pack(&run_of(&ticket, Some("reviewer")), &[])
        .await
        .unwrap()
        .unwrap();
    assert!(!named.contains("agent-fact"), "{named}");
}

#[tokio::test]
async fn an_empty_agent_space_leaves_the_pack_exactly_as_it_was() {
    let (_, _, ticket) = claimed().await;
    let store = SqliteStore::open_in_memory().await.unwrap();
    // More project memory than the whole budget, so the pack is full and any budget taken
    // from the project would show.
    seed_many(&store, "acme/fogon", "proj", 80).await;
    let memory = brasa_over(&store, layout(None));
    let before = memory
        .pack(&run_of(&ticket, None), &[])
        .await
        .unwrap()
        .unwrap();
    let after = memory
        .pack(&run_of(&ticket, Some("reviewer")), &[])
        .await
        .unwrap()
        .unwrap();
    assert!(
        mentions(&before, "proj") > 40,
        "{}",
        mentions(&before, "proj")
    );
    assert_eq!(before, after);
}

#[tokio::test]
async fn the_budget_is_split_and_never_exceeded() {
    let (_, _, ticket) = claimed().await;
    let ticket = run_of(&ticket, Some("reviewer"));
    // Both spaces hold far more than the budget (80 entries of ~100 tokens each).
    let store = SqliteStore::open_in_memory().await.unwrap();
    seed_many(&store, "acme/fogon", "proj", 80).await;
    seed_many(&store, "acme/agents/reviewer", "agnt", 80).await;
    let memory = brasa_over(&store, layout(None));
    let full = memory.pack(&ticket, &[]).await.unwrap().unwrap();
    let (project, agent) = (mentions(&full, "proj"), mentions(&full, "agnt"));
    // The agent takes about a quarter of 6000 tokens and the project the rest.
    assert!((10..=15).contains(&agent), "agent items: {agent}");
    assert!((38..=48).contains(&project), "project items: {project}");
    // Every item costs 100 tokens or more: the total is within the budget of 6000.
    assert!(project + agent <= 60, "{}", project + agent);

    // An agent that uses little leaves the rest to the project.
    let small = SqliteStore::open_in_memory().await.unwrap();
    seed_many(&small, "acme/fogon", "proj", 80).await;
    seed_many(&small, "acme/agents/reviewer", "agnt", 2).await;
    let memory = brasa_over(&small, layout(None));
    let flowed = memory.pack(&ticket, &[]).await.unwrap().unwrap();
    assert_eq!(mentions(&flowed, "agnt"), 2);
    assert!(
        mentions(&flowed, "proj") > project,
        "{}",
        mentions(&flowed, "proj")
    );
    assert!(mentions(&flowed, "proj") + 2 <= 60);
}

#[tokio::test]
async fn another_agent_or_another_workspace_is_never_read() {
    let (_, _, ticket) = claimed().await;
    let store = SqliteStore::open_in_memory().await.unwrap();
    seed(&store, "acme/agents/reviewer", "mine-agent").await;
    seed(&store, "acme/agents/builder", "other-agent").await;
    seed(&store, "rival/agents/reviewer", "rival-agent").await;
    seed(&store, "rival/fogon", "rival-project").await;
    seed(&store, "acme/shop", "sibling-project").await;
    seed(&store, "acme/fogon", "mine-project").await;
    let memory = brasa_over(&store, layout(None));
    let pack = memory
        .pack(&run_of(&ticket, Some("reviewer")), &[])
        .await
        .unwrap()
        .unwrap();
    assert!(
        pack.contains("mine-agent") && pack.contains("mine-project"),
        "{pack}"
    );
    for foreign in [
        "other-agent",
        "rival-agent",
        "rival-project",
        "sibling-project",
    ] {
        assert!(!pack.contains(foreign), "{foreign} leaked: {pack}");
    }
}

#[tokio::test]
async fn the_memory_tools_still_write_only_to_the_project_space() {
    let (_, _, ticket) = claimed().await;
    let store = SqliteStore::open_in_memory().await.unwrap();
    let memory = brasa_over(&store, layout(None));
    let ticket = run_of(&ticket, Some("reviewer"));
    let reply = memory
        .call(
            &ticket,
            &call(
                "remember",
                &json!({"task": "FOGO-1", "text": "a note about the build"}),
            ),
        )
        .await
        .unwrap();
    assert!(!reply.is_error, "{}", reply.content);
    let count = |space: &'static str| {
        let store = store.clone();
        async move {
            store
                .find(&Query::space(SpaceId::new(space).unwrap(), 10))
                .await
                .unwrap()
                .len()
        }
    };
    assert!(count("acme/fogon").await > 0);
    memory
        .propose(&ticket, "a lesson about the build")
        .await
        .unwrap();
    assert_eq!(count("acme/agents/reviewer").await, 0);
}

fn texts(pack: &ContextPack) -> String {
    pack.items
        .iter()
        .map(|i| i.text.as_str())
        .collect::<Vec<_>>()
        .join("\n")
}

#[tokio::test]
async fn a_workspace_pack_reads_every_project_space_of_its_workspace_and_no_other() {
    let store = SqliteStore::open_in_memory().await.unwrap();
    seed(&store, "acme/fogon", "in-fogon").await;
    seed(&store, "acme/shop", "in-shop").await;
    seed(&store, "acme/blog", "in-blog").await;
    seed(&store, "acme/agents/lead", "in-lead").await;
    seed(&store, "acme/agents/other", "in-other-agent").await;
    seed(&store, "rival/other", "in-rival").await;
    seed(&store, "rival/agents/lead", "in-rival-lead").await;
    let memory = brasa_over(&store, layout(None));
    let pack = memory
        .workspace_pack("acme", "lead", "", 6_000)
        .await
        .unwrap();
    let all = texts(&pack);
    for wanted in ["in-fogon", "in-shop", "in-blog", "in-lead"] {
        assert!(all.contains(wanted), "{wanted} missing: {all}");
    }
    for foreign in ["in-other-agent", "in-rival", "in-rival-lead"] {
        assert!(!all.contains(foreign), "{foreign} leaked: {all}");
    }
    // The agent first, then the projects in alphabetical order.
    let order: Vec<&str> = pack.items.iter().map(|i| i.text.as_str()).collect();
    assert_eq!(order, ["in-lead", "in-blog", "in-fogon", "in-shop"]);
    // Read-only: nothing was written anywhere.
    for space in ["acme/fogon", "acme/shop", "acme/blog", "acme/agents/lead"] {
        let entries = store
            .find(&Query::space(SpaceId::new(space).unwrap(), 10))
            .await
            .unwrap();
        assert_eq!(entries.len(), 1, "{space}");
    }
}

#[tokio::test]
async fn a_workspace_pack_never_exceeds_its_budget() {
    let store = SqliteStore::open_in_memory().await.unwrap();
    for space in ["acme/fogon", "acme/shop", "acme/blog", "acme/agents/lead"] {
        seed_many(&store, space, "fill", 40).await;
    }
    let memory = brasa_over(&store, layout(None));
    for budget in [0, 100, 1_000, 3_000, 6_000] {
        let pack = memory
            .workspace_pack("acme", "lead", "", budget)
            .await
            .unwrap();
        assert!(
            pack.used_tokens <= budget,
            "{} > {budget}",
            pack.used_tokens
        );
        assert_eq!(pack.budget_tokens, budget);
    }
    // The agent keeps to its share, so projects are not starved.
    let pack = memory
        .workspace_pack("acme", "lead", "", 4_000)
        .await
        .unwrap();
    let from_agent = pack
        .items
        .iter()
        .filter(|i| i.label.starts_with("[agent lead]"))
        .count();
    assert!((1..=10).contains(&from_agent), "{from_agent}");
    for project in ["blog", "fogon", "shop"] {
        let label = format!("[{project}]");
        assert!(
            pack.items.iter().any(|i| i.label.starts_with(&label)),
            "{project}"
        );
    }
}

// --- T6.3: `scope: agent` writes proposals a person approves (S10, D146) ---

use fogon_brasa::{MemoryReview, ReviewError};

const NOTE: &str = "The reviewer checks migrations before anything else.";

async fn pending_in(store: &SqliteStore, space: &str) -> usize {
    store
        .proposals(&SpaceId::new(space).unwrap(), 100)
        .await
        .unwrap()
        .len()
}

async fn entries_in(store: &SqliteStore, space: &str) -> usize {
    store
        .find(&Query::space(SpaceId::new(space).unwrap(), 100))
        .await
        .unwrap()
        .len()
}

async fn remember_in_agent_scope(memory: &BrasaTools, ticket: &Ticket) -> ToolReply {
    memory
        .call(
            ticket,
            &call(
                "remember",
                &json!({"task": "FOGO-1", "text": NOTE, "scope": "agent"}),
            ),
        )
        .await
        .unwrap()
}

#[tokio::test]
async fn agent_scope_never_writes_the_agent_space_only_a_pending_proposal() {
    let (_, _, ticket) = claimed().await;
    let store = SqliteStore::open_in_memory().await.unwrap();
    let memory = brasa_over(&store, layout(None));
    let reply = remember_in_agent_scope(&memory, &run_of(&ticket, Some("reviewer"))).await;
    assert!(!reply.is_error, "{}", reply.content);
    assert_eq!(entries_in(&store, "acme/agents/reviewer").await, 0);
    assert_eq!(entries_in(&store, "acme/fogon").await, 0);
    assert_eq!(pending_in(&store, "acme/agents/reviewer").await, 1);
    assert_eq!(pending_in(&store, "acme/fogon").await, 0);
}

#[tokio::test]
async fn the_agent_of_the_run_is_the_default_agent_of_the_project_when_the_ticket_names_none() {
    let (_, _, ticket) = claimed().await;
    let store = SqliteStore::open_in_memory().await.unwrap();
    let memory = brasa_over(&store, layout(Some("cook")));
    let reply = remember_in_agent_scope(&memory, &run_of(&ticket, None)).await;
    assert!(!reply.is_error, "{}", reply.content);
    assert_eq!(pending_in(&store, "acme/agents/cook").await, 1);
}

#[tokio::test]
async fn a_tainted_run_is_refused_in_agent_scope_and_the_store_is_unchanged() {
    let (_, _, ticket) = claimed().await;
    let store = SqliteStore::open_in_memory().await.unwrap();
    let memory = brasa_over(&store, layout(None)).reading_outside(["fogon".to_owned()]);
    let reply = remember_in_agent_scope(&memory, &run_of(&ticket, Some("reviewer"))).await;
    assert!(reply.is_error, "{}", reply.content);
    assert!(reply.content.contains("untrusted"), "{}", reply.content);
    assert_eq!(pending_in(&store, "acme/agents/reviewer").await, 0);
    assert_eq!(entries_in(&store, "acme/agents/reviewer").await, 0);
    assert_eq!(entries_in(&store, "acme/fogon").await, 0);
}

#[tokio::test]
async fn a_run_with_no_agent_asking_for_agent_scope_gets_a_clear_error() {
    let (_, _, ticket) = claimed().await;
    let store = SqliteStore::open_in_memory().await.unwrap();
    let memory = brasa_over(&store, layout(None));
    let reply = remember_in_agent_scope(&memory, &run_of(&ticket, None)).await;
    assert!(reply.is_error, "{}", reply.content);
    assert!(reply.content.contains("no agent"), "{}", reply.content);
    assert_eq!(pending_in(&store, "acme/fogon").await, 0);
}

#[tokio::test]
async fn project_scope_is_unchanged_when_it_is_named() {
    let (_, _, ticket) = claimed().await;
    let store = SqliteStore::open_in_memory().await.unwrap();
    let memory = brasa_over(&store, layout(None));
    let reply = memory
        .call(
            &run_of(&ticket, Some("reviewer")),
            &call(
                "remember",
                &json!({"task": "FOGO-1", "text": NOTE, "scope": "project"}),
            ),
        )
        .await
        .unwrap();
    assert!(!reply.is_error, "{}", reply.content);
    assert_eq!(entries_in(&store, "acme/fogon").await, 1);
    assert_eq!(pending_in(&store, "acme/agents/reviewer").await, 0);
}

#[tokio::test]
async fn a_person_lists_approves_and_rejects_the_proposals_of_an_agent() {
    let (_, _, ticket) = claimed().await;
    let store = SqliteStore::open_in_memory().await.unwrap();
    let memory = brasa_over(&store, layout(None));
    let ticket = run_of(&ticket, Some("reviewer"));
    remember_in_agent_scope(&memory, &ticket).await;
    memory
        .call(
            &ticket,
            &call(
                "remember",
                &json!({"task": "FOGO-1", "text": "Reject this other note, please.", "scope": "agent"}),
            ),
        )
        .await
        .unwrap();

    let listed = memory.pending("acme", "reviewer").await.unwrap();
    assert_eq!(listed.len(), 2);
    assert_eq!(listed[0].text, NOTE);
    assert_eq!(listed[0].agent, "reviewer");
    assert_eq!(listed[0].ticket.as_deref(), Some("FOGO-1"));
    // Another agent or another workspace sees nothing of it.
    assert_eq!(memory.pending("acme", "cook").await.unwrap().len(), 0);
    assert_eq!(memory.pending("rival", "reviewer").await.unwrap().len(), 0);

    memory
        .approve("acme", "reviewer", listed[0].id)
        .await
        .unwrap();
    memory
        .reject("acme", "reviewer", listed[1].id)
        .await
        .unwrap();
    assert_eq!(pending_in(&store, "acme/agents/reviewer").await, 0);
    assert_eq!(entries_in(&store, "acme/agents/reviewer").await, 1);
    assert_eq!(entries_in(&store, "acme/fogon").await, 0);
    // Decided once: a second decision, or one in the wrong workspace, finds nothing.
    assert!(matches!(
        memory.approve("acme", "reviewer", listed[0].id).await,
        Err(ReviewError::NotFound)
    ));
    assert!(matches!(
        memory.reject("rival", "reviewer", listed[1].id).await,
        Err(ReviewError::NotFound)
    ));
}

#[tokio::test]
async fn an_approved_proposal_reaches_the_next_pack_of_the_agent() {
    let (_, _, ticket) = claimed().await;
    let store = SqliteStore::open_in_memory().await.unwrap();
    let memory = brasa_over(&store, layout(None));
    let ticket = run_of(&ticket, Some("reviewer"));
    remember_in_agent_scope(&memory, &ticket).await;
    let pack = memory.pack(&ticket, &[]).await.unwrap().unwrap();
    assert!(!pack.contains("migrations"), "{pack}");
    let id = memory.pending("acme", "reviewer").await.unwrap()[0].id;
    memory.approve("acme", "reviewer", id).await.unwrap();
    let pack = memory.pack(&ticket, &[]).await.unwrap().unwrap();
    assert!(pack.contains("migrations"), "{pack}");
}

/// A harness with one claimed turn of a conversation about `fogon`.
async fn claimed_turn() -> (Harness, Run) {
    use fogon_core::work::application::OpenConversation;
    use fogon_core::work::domain::WorkspaceName;
    let harness = Harness::new();
    let workspace = WorkspaceName::default();
    let conversation = harness
        .plane
        .open_conversation(
            &workspace,
            OpenConversation {
                agent: AgentName::new("fogon-agent").unwrap(),
                project: Some("fogon".to_owned()),
                title: None,
            },
        )
        .await
        .unwrap();
    harness
        .plane
        .post_conversation_message(&workspace, &conversation.id, "what changed lately?")
        .await
        .unwrap();
    let task = harness
        .plane
        .claim_once(&ClaimRequest {
            runtime: "local".to_owned(),
            free_slots: 1,
            providers: vec!["claude-code".to_owned()],
            labels: vec![],
            talk: true,
        })
        .await
        .unwrap()
        .expect("a turn");
    (harness, task.run)
}

/// T5.2: a conversation turn reads the memory and calls nothing else, whatever the agent's
/// server lists.
#[tokio::test]
async fn a_conversation_turn_reads_memory_and_every_other_tool_is_refused() {
    let (harness, turn) = claimed_turn().await;
    assert!(turn.is_turn());
    let memory = Arc::new(FakeMemory::default());
    let tools = WorkTools::new(harness.plane.clone()).with_memory(memory.clone());

    let read = tools
        .call(&turn, &call("recall", &json!({"query": "sync"})))
        .await;
    assert!(!read.is_error, "{}", read.content);
    assert_eq!(read.content, "remembered");
    assert_eq!(*memory.calls.lock().unwrap(), ["fogon:recall"]);

    for tool in [
        "remember",
        "reflect",
        "consolidate",
        "outcomes",
        "deliver_result",
        "link_pr",
        "report_problem",
        "get_ticket",
        "made_up",
    ] {
        let reply = tools
            .call(
                &turn,
                &call(tool, &json!({"outcome": "done", "summary": "x", "url": "https://github.com/a/b/pull/1"})),
            )
            .await;
        assert!(reply.is_error, "{tool}");
        assert!(
            reply.content.contains("read-only"),
            "{tool}: {}",
            reply.content
        );
    }
    assert_eq!(
        memory.calls.lock().unwrap().len(),
        1,
        "no write reached the memory"
    );
    assert!(memory.proposals.lock().unwrap().is_empty());
    assert!(
        harness
            .plane
            .tickets(&fogon_core::work::application::TicketFilter::default(), 10)
            .await
            .unwrap()
            .is_empty(),
        "nothing became a ticket"
    );
}

/// T5.4: `propose_ticket` is a talk tool that stores a proposal and creates no ticket; the work
/// run of a ticket never has it.
#[tokio::test]
async fn propose_ticket_stores_a_proposal_for_the_conversation_and_creates_no_ticket() {
    let (harness, turn) = claimed_turn().await;
    let tools = WorkTools::new(harness.plane.clone());
    let reply = tools
        .call(
            &turn,
            &call(
                "propose_ticket",
                &json!({
                    "title": "Add a retry",
                    "description": "The sync gives up on the first error.",
                    "acceptance_criteria": ["the sync retries three times"]
                }),
            ),
        )
        .await;
    assert!(!reply.is_error, "{}", reply.content);
    let body: serde_json::Value = serde_json::from_str(&reply.content).unwrap();
    assert_eq!(body["status"], "pending");
    assert!(
        body["note"]
            .as_str()
            .unwrap()
            .contains("Nothing was created")
    );
    let conversation = harness.plane.conversation_of_turn(&turn).await.unwrap();
    let stored = harness
        .plane
        .proposals_in(
            &fogon_core::work::domain::WorkspaceName::default(),
            &conversation.id,
        )
        .await
        .unwrap();
    assert_eq!(stored.len(), 1);
    assert_eq!(stored[0].proposal.ticket.title, "Add a retry");
    assert_eq!(body["proposal"], stored[0].proposal.id.as_str());
    assert!(
        harness
            .plane
            .tickets(&fogon_core::work::application::TicketFilter::default(), 10)
            .await
            .unwrap()
            .is_empty(),
        "a proposal is not a ticket"
    );
}

#[tokio::test]
async fn propose_ticket_refuses_what_the_rules_refuse_and_children_from_a_project_agent() {
    let (harness, turn) = claimed_turn().await;
    let tools = WorkTools::new(harness.plane.clone());
    for arguments in [
        json!({"title": "", "acceptance_criteria": ["x"]}),
        json!({"title": "t", "acceptance_criteria": []}),
        json!({"title": "t"}),
        json!({"title": "t", "acceptance_criteria": ["x"], "unknown": 1}),
        json!({
            "title": "t",
            "acceptance_criteria": ["x"],
            "children": [{"project": "fogon", "title": "c", "acceptance_criteria": ["y"]}]
        }),
    ] {
        let reply = tools.call(&turn, &call("propose_ticket", &arguments)).await;
        assert!(reply.is_error, "{arguments}: {}", reply.content);
    }
    let conversation = harness.plane.conversation_of_turn(&turn).await.unwrap();
    let stored = harness
        .plane
        .proposals_in(
            &fogon_core::work::domain::WorkspaceName::default(),
            &conversation.id,
        )
        .await
        .unwrap();
    assert_eq!(stored.len(), 0, "nothing was stored");
}

#[tokio::test]
async fn propose_ticket_is_not_a_tool_of_a_work_run() {
    let harness = fogon_core::work::testing::Harness::new();
    let posted = harness
        .plane
        .post_message(fogon_core::work::application::PostMessage {
            project: "fogon".to_owned(),
            ticket: None,
            text: "fix the bug".to_owned(),
            submission_id: None,
            origin: fogon_core::work::domain::Origin::Chat,
        })
        .await
        .unwrap();
    let run = posted.run.expect("a run");
    let tools = WorkTools::new(harness.plane.clone());
    let reply = tools
        .call(
            &run,
            &call(
                "propose_ticket",
                &json!({"title": "t", "acceptance_criteria": ["x"]}),
            ),
        )
        .await;
    assert!(reply.is_error);
    assert!(reply.content.contains("unknown tool"), "{}", reply.content);
}
