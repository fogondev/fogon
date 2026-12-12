//! The conformance suite of [`WorkStore`]: the same cases against every store, so the in-memory
//! double and the SQL adapters cannot drift apart. Call [`run_all`] with a function that makes a
//! fresh, empty store.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)] // assertions of a test suite
#![allow(clippy::too_many_lines, clippy::assert_is_empty)] // one story per case; emptiness reads best as `is_empty`

use std::future::Future;
use std::pin::pin;
use std::task::Poll;

use crate::work::application::{
    Changes, NewTicket, NewWorkspaceTicket, ParentLink, TicketFilter, WorkError, WorkStore,
};
use crate::work::domain::{
    Agent, AgentName, AgentProfile, Author, ClaimRequest, CommandPattern, EventKind, Failure,
    GuardScript, Guardrails, HostPattern, KeyPrefix, McpServer, McpTransport, MessageId,
    NewMessage, Origin, PathPattern, Project, Repo, Run, RunEvent, RunId, RunStatus, RunUsage,
    SecretName, Ticket, TicketDraft, TicketId, TicketResult, TicketSession, TicketStatus,
    Workspace, WorkspaceName,
};

const NOW: i64 = 1_000_000;
const TTL: i64 = 60_000;

/// Runs every case, each on a fresh store from `make`.
pub async fn run_all<S, F, Fut>(make: F)
where
    S: WorkStore,
    F: Fn() -> Fut,
    Fut: Future<Output = S>,
{
    keys_are_allocated_per_project(&make().await).await;
    prefixes_are_unique_and_fixed_once_used(&make().await).await;
    messages_are_numbered_and_submissions_unique(&make().await).await;
    a_stale_revision_conflicts_and_writes_nothing(&make().await).await;
    every_field_round_trips(&make().await).await;
    the_applied_configuration_round_trips(&make().await).await;
    guardrails_round_trip_clear_and_are_validated(&make().await).await;
    queries_filter_and_order(&make().await).await;
    events_are_unique_ordered_and_ranged(&make().await).await;
    claims_follow_the_policy(&make().await).await;
    a_claim_is_atomic(&make().await).await;
    a_claim_skips_a_run_whose_ticket_cannot_take_it(&make().await).await;
    the_default_workspace_exists_from_the_start(&make().await).await;
    workspaces_round_trip_and_list_sorted(&make().await).await;
    a_project_keeps_its_workspace(&make().await).await;
    a_project_in_an_unknown_workspace_is_refused(&make().await).await;
    names_and_prefixes_stay_unique_across_workspaces(&make().await).await;
    a_claim_stays_inside_the_runtimes_workspace(&make().await).await;
    agents_round_trip_and_list_sorted_per_workspace(&make().await).await;
    an_agent_in_an_unknown_workspace_is_refused(&make().await).await;
    rewriting_an_agent_keeps_its_template_and_creation_time(&make().await).await;
    an_agent_in_use_as_a_default_cannot_be_deleted(&make().await).await;
    a_project_keeps_its_default_agent_and_refuses_an_unknown_one(&make().await).await;
    the_default_agent_is_assigned_with_the_project(&make().await).await;
    agents_are_assigned_to_projects_of_their_workspace(&make().await).await;
    the_default_agent_cannot_be_unassigned(&make().await).await;
    deleting_an_agent_removes_its_assignments_and_clears_its_tickets(&make().await).await;
    a_ticket_keeps_the_agent_it_is_written_with(&make().await).await;
    an_agent_never_runs_more_than_its_maximum_at_once(&make().await).await;
    a_run_counts_for_the_agent_it_was_queued_for_whatever_its_ticket_says_now(&make().await).await;
    the_agent_cap_is_independent_per_agent_and_stacks_with_the_project_cap(&make().await).await;
    a_capped_agent_never_blocks_the_runs_of_others(&make().await).await;
    claims_without_agent_caps_behave_as_before(&make().await).await;
    an_agent_cap_of_zero_is_refused(&make().await).await;
    workspace_tickets_have_their_own_keys_prefixes_and_children(&make().await).await;
    a_run_cannot_create_more_tickets_than_its_guard_allows(&make().await).await;
    super::conversation_conformance::run_all(&make).await;
    super::turn_conformance::run_all(&make).await;
}

fn agent_named(workspace: &str, name: &str) -> Agent {
    Agent::new(
        workspace_named(workspace),
        AgentName::new(name).expect("agent name"),
        AgentProfile::new("claude-code"),
        NOW,
    )
}

async fn make_workspace(store: &impl WorkStore, name: &str) {
    store
        .put_workspace(&Workspace::new(workspace_named(name), 1))
        .await
        .expect("workspace");
}

/// Agents are unique per workspace (the key is the pair) and list sorted by name.
async fn agents_round_trip_and_list_sorted_per_workspace(store: &impl WorkStore) {
    make_workspace(store, "team").await;
    let mut full = agent_named("default", "zed");
    "Review first.\nThen code.".clone_into(&mut full.instructions);
    full.profile.model = Some("opus".to_owned());
    full.profile.effort = Some("high".to_owned());
    full.profile.runtime = Some("mac".to_owned());
    full.profile.label = Some("gpu".to_owned());
    full.profile.retry_lost = true;
    full.profile.limits_minutes = Some(90);
    full.profile.limits_tokens = Some(500_000);
    full.profile.system_prompt = Some("You are zed.".to_owned());
    full.skills = vec!["security".to_owned(), "qa".to_owned()];
    full.max_parallel_runs = Some(3);
    full.talk.enabled = true;
    full.talk_settings = crate::work::domain::TalkSettings {
        model: Some("sonnet".to_owned()),
        effort: Some("low".to_owned()),
        budget_tokens: Some(50_000),
    };
    full.sandbox_image = Some("fogon-sandbox:gpu".to_owned());
    full.mcp_servers = vec![McpServer {
        name: "docs".to_owned(),
        transport: McpTransport::Http {
            url: "https://docs.example.com/mcp".to_owned(),
        },
        secrets: vec![SecretName::new("DOCS_TOKEN").expect("name")],
        tools: vec!["read".to_owned(), "search".to_owned()],
    }];
    full.harness = Some("guided".to_owned());
    full.can_create = Some(crate::work::domain::CanCreate::Projects);
    full.updated_at = NOW + 5;
    store.put_agent(&full).await.expect("zed");
    store
        .put_agent(&agent_named("default", "alpha"))
        .await
        .expect("alpha");
    // The same name in another workspace is another agent.
    let mut other = agent_named("team", "alpha");
    "team's".clone_into(&mut other.instructions);
    store.put_agent(&other).await.expect("team alpha");

    let name = |n: &str| AgentName::new(n).expect("name");
    assert_eq!(
        store
            .agent(&workspace_named("default"), &name("zed"))
            .await
            .expect("get"),
        Some(full)
    );
    assert_eq!(
        store
            .agent(&workspace_named("team"), &name("alpha"))
            .await
            .expect("get"),
        Some(other)
    );
    assert_eq!(
        store
            .agent(&workspace_named("team"), &name("zed"))
            .await
            .expect("get"),
        None
    );
    let listed = store
        .agents(&workspace_named("default"))
        .await
        .expect("list");
    assert_eq!(
        listed.iter().map(|a| a.name.as_str()).collect::<Vec<_>>(),
        ["alpha", "zed"]
    );
    assert_eq!(
        store
            .agents(&workspace_named("team"))
            .await
            .expect("list")
            .len(),
        1
    );
}

async fn an_agent_in_an_unknown_workspace_is_refused(store: &impl WorkStore) {
    let refused = store.put_agent(&agent_named("ghost", "dev")).await;
    assert!(
        matches!(
            &refused,
            Err(WorkError::NotFound {
                kind: "workspace",
                ..
            })
        ),
        "{refused:?}"
    );
    assert!(
        store
            .agents(&workspace_named("ghost"))
            .await
            .expect("list")
            .is_empty()
    );
}

/// An edit changes what the agent is, never where it came from or when it was made.
async fn rewriting_an_agent_keeps_its_template_and_creation_time(store: &impl WorkStore) {
    let mut original = agent_named("default", "dev");
    original.template = Some("developer".to_owned());
    store.put_agent(&original).await.expect("create");

    let mut edited = agent_named("default", "dev");
    "new".clone_into(&mut edited.instructions);
    edited.template = Some("other".to_owned());
    edited.created_at = NOW + 100;
    edited.updated_at = NOW + 200;
    store.put_agent(&edited).await.expect("update");

    let stored = store
        .agent(&workspace_named("default"), &edited.name)
        .await
        .expect("get")
        .expect("there");
    assert_eq!(stored.instructions, "new");
    assert_eq!(stored.template.as_deref(), Some("developer"));
    assert_eq!((stored.created_at, stored.updated_at), (NOW, NOW + 200));
    assert_eq!(
        store
            .agents(&workspace_named("default"))
            .await
            .expect("list")
            .len(),
        1
    );
}

async fn an_agent_in_use_as_a_default_cannot_be_deleted(store: &impl WorkStore) {
    let dev = agent_named("default", "dev");
    store.put_agent(&dev).await.expect("agent");
    let mut alpha = project("alpha", "ALF");
    alpha.default_agent = Some(dev.name.clone());
    store.put_project(&alpha).await.expect("project");

    let refused = store.delete_agent(&dev.workspace, &dev.name).await;
    assert!(
        matches!(&refused, Err(WorkError::Conflict(_))),
        "{refused:?}"
    );
    assert!(
        store
            .agent(&dev.workspace, &dev.name)
            .await
            .expect("get")
            .is_some()
    );

    // Once the project points elsewhere, it can go; a second delete finds nothing.
    let spare = agent_named("default", "spare");
    store.put_agent(&spare).await.expect("spare");
    alpha.default_agent = Some(spare.name.clone());
    store.put_project(&alpha).await.expect("repoint");
    store
        .delete_agent(&dev.workspace, &dev.name)
        .await
        .expect("delete");
    assert_eq!(
        store.agent(&dev.workspace, &dev.name).await.expect("get"),
        None
    );
    let gone = store.delete_agent(&dev.workspace, &dev.name).await;
    assert!(
        matches!(&gone, Err(WorkError::NotFound { kind: "agent", .. })),
        "{gone:?}"
    );
}

async fn a_project_keeps_its_default_agent_and_refuses_an_unknown_one(store: &impl WorkStore) {
    make_workspace(store, "team").await;
    let mut lost = project("alpha", "ALF");
    lost.default_agent = Some(AgentName::new("ghost").expect("name"));
    let refused = store.put_project(&lost).await;
    assert!(
        matches!(&refused, Err(WorkError::NotFound { kind: "agent", .. })),
        "{refused:?}"
    );
    assert_eq!(store.project("alpha").await.expect("get"), None);

    // The agent of another workspace does not count.
    store
        .put_agent(&agent_named("default", "dev"))
        .await
        .expect("agent");
    let mut abroad = project("beta", "BET").in_workspace(workspace_named("team"));
    abroad.default_agent = Some(AgentName::new("dev").expect("name"));
    assert!(matches!(
        store.put_project(&abroad).await,
        Err(WorkError::NotFound { kind: "agent", .. })
    ));

    let mut ok = project("alpha", "ALF");
    ok.default_agent = Some(AgentName::new("dev").expect("name"));
    store.put_project(&ok).await.expect("put");
    assert_eq!(store.project("alpha").await.expect("get"), Some(ok.clone()));
    assert_eq!(store.projects().await.expect("all"), vec![ok]);
}

fn workspace_named(name: &str) -> WorkspaceName {
    WorkspaceName::new(name).expect("workspace name")
}

async fn the_default_workspace_exists_from_the_start(store: &impl WorkStore) {
    let all = store.workspaces().await.expect("list");
    assert_eq!(
        all.iter().map(|w| w.name.as_str()).collect::<Vec<_>>(),
        ["default"]
    );
    let default = store
        .workspace(&WorkspaceName::default())
        .await
        .expect("get")
        .expect("the default workspace");
    assert_eq!(default.name, WorkspaceName::default());
    // A project made without a workspace lands in it, and putting `default` again changes nothing.
    store
        .put_workspace(&Workspace::new(WorkspaceName::default(), 12_345))
        .await
        .expect("put default");
    assert_eq!(store.workspaces().await.expect("list"), all);
    store
        .put_project(&project("alpha", "ALF"))
        .await
        .expect("alpha");
    let read = store.project("alpha").await.expect("read").expect("there");
    assert_eq!(read.workspace, WorkspaceName::default());
}

async fn workspaces_round_trip_and_list_sorted(store: &impl WorkStore) {
    let zeta = Workspace::new(workspace_named("zeta"), 5);
    let alpha = Workspace::new(workspace_named("alpha"), 3);
    store.put_workspace(&zeta).await.expect("zeta");
    store.put_workspace(&alpha).await.expect("alpha");
    assert_eq!(
        store
            .workspace(&workspace_named("alpha"))
            .await
            .expect("get"),
        Some(alpha.clone())
    );
    assert_eq!(
        store
            .workspace(&workspace_named("zeta"))
            .await
            .expect("get"),
        Some(zeta.clone())
    );
    assert_eq!(
        store
            .workspace(&workspace_named("ghost"))
            .await
            .expect("get"),
        None
    );
    let names = |all: &[Workspace]| all.iter().map(|w| w.name.to_string()).collect::<Vec<_>>();
    assert_eq!(
        names(&store.workspaces().await.expect("list")),
        ["alpha", "default", "zeta"]
    );
    // Putting one again is idempotent: no error, no second row, the first creation time stays.
    store
        .put_workspace(&Workspace::new(workspace_named("alpha"), 99))
        .await
        .expect("again");
    assert_eq!(
        store
            .workspace(&workspace_named("alpha"))
            .await
            .expect("get"),
        Some(alpha)
    );
    assert_eq!(store.workspaces().await.expect("list").len(), 3);
}

async fn a_project_keeps_its_workspace(store: &impl WorkStore) {
    store
        .put_workspace(&Workspace::new(workspace_named("team"), 1))
        .await
        .expect("team");
    let team = project("alpha", "ALF").in_workspace(workspace_named("team"));
    store.put_project(&team).await.expect("put");
    store
        .put_project(&project("beta", "BE"))
        .await
        .expect("beta");
    assert_eq!(
        store.project("alpha").await.expect("get"),
        Some(team.clone())
    );
    let all = store.projects().await.expect("all");
    assert_eq!(
        all.iter()
            .map(|p| (p.name.as_str(), p.workspace.as_str()))
            .collect::<Vec<_>>(),
        [("alpha", "team"), ("beta", "default")]
    );
    // An update in the same workspace keeps it.
    let mut updated = team;
    updated.max_concurrent_runs = 4;
    store.put_project(&updated).await.expect("update");
    assert_eq!(store.project("alpha").await.expect("get"), Some(updated));
    // Tickets of a project in a workspace are keyed as usual.
    let ticket = open_ticket(store, "a1", "alpha", NOW).await;
    assert_eq!(ticket.key.to_string(), "ALF-1");
}

async fn a_project_in_an_unknown_workspace_is_refused(store: &impl WorkStore) {
    let lost = project("alpha", "ALF").in_workspace(workspace_named("ghost"));
    let refused = store.put_project(&lost).await;
    assert!(
        matches!(
            &refused,
            Err(WorkError::NotFound {
                kind: "workspace",
                ..
            })
        ),
        "{refused:?}"
    );
    assert_eq!(store.project("alpha").await.expect("get"), None);
    assert!(store.projects().await.expect("all").is_empty());
    assert_eq!(
        store
            .workspace(&workspace_named("ghost"))
            .await
            .expect("get"),
        None
    );
}

/// D148: one orchestrator, one namespace of project names and of key prefixes.
async fn names_and_prefixes_stay_unique_across_workspaces(store: &impl WorkStore) {
    for name in ["one", "two"] {
        store
            .put_workspace(&Workspace::new(workspace_named(name), 1))
            .await
            .expect("workspace");
    }
    let alpha = project("alpha", "ALF").in_workspace(workspace_named("one"));
    store.put_project(&alpha).await.expect("alpha");
    let same_prefix = project("beta", "ALF").in_workspace(workspace_named("two"));
    assert!(matches!(
        store.put_project(&same_prefix).await,
        Err(WorkError::Conflict(_))
    ));
    let same_name = project("alpha", "ZZ").in_workspace(workspace_named("two"));
    assert!(matches!(
        store.put_project(&same_name).await,
        Err(WorkError::Conflict(_))
    ));
    assert_eq!(store.project("alpha").await.expect("get"), Some(alpha));
    assert_eq!(store.projects().await.expect("all").len(), 1);
}

/// S5 (T7.1): a workspace's own tickets: a prefix unique across workspaces and projects, a counter of
/// their own, atomic parents and children, and the refusals of the two-level rule.
async fn workspace_tickets_have_their_own_keys_prefixes_and_children(store: &impl WorkStore) {
    let default = WorkspaceName::default();
    make_workspace(store, "other").await;
    let other = workspace_named("other");
    store
        .put_project(&project("site", "SITE"))
        .await
        .expect("project");
    store
        .put_project(&project("away", "AWAY").in_workspace(other.clone()))
        .await
        .expect("away");
    let acme = KeyPrefix::new("ACME").expect("prefix");
    let draft = |title: &str| TicketDraft {
        title: title.to_owned(),
        description: "d".to_owned(),
        origin: Origin::Cli,
        status: TicketStatus::Backlog,
    };
    let new_ws = |id: &str, workspace: &WorkspaceName, at: i64| NewWorkspaceTicket {
        id: TicketId::new(id),
        workspace: workspace.clone(),
        draft: draft(id),
        conversation: None,
        creation: None,
        created_at: at,
    };
    // No prefix, no ticket.
    let refused = store
        .commit(Changes {
            new_workspace_tickets: vec![new_ws("w0", &default, 1)],
            ..Changes::default()
        })
        .await;
    assert!(
        matches!(refused, Err(WorkError::Conflict(_))),
        "{refused:?}"
    );
    // The prefix is unique across projects and workspaces, and validated before it is stored.
    assert!(matches!(
        store
            .set_workspace_key_prefix(&default, Some(&KeyPrefix::new("SITE").expect("p")))
            .await,
        Err(WorkError::Conflict(_))
    ));
    store
        .set_workspace_key_prefix(&default, Some(&acme))
        .await
        .expect("set");
    assert!(matches!(
        store.set_workspace_key_prefix(&other, Some(&acme)).await,
        Err(WorkError::Conflict(_))
    ));
    assert!(matches!(
        store.put_project(&project("late", "ACME")).await,
        Err(WorkError::Conflict(_))
    ));
    assert_eq!(
        store
            .workspace(&default)
            .await
            .expect("get")
            .expect("ws")
            .key_prefix,
        Some(acme.clone())
    );
    // Own counter; a project ticket first does not move it.
    open_ticket(store, "p1", "site", 2).await;
    let made = store
        .commit(Changes {
            new_workspace_tickets: vec![new_ws("w1", &default, 3), new_ws("w2", &default, 4)],
            ..Changes::default()
        })
        .await
        .expect("commit");
    assert_eq!(
        made.workspace_tickets
            .iter()
            .map(|t| t.key.to_string())
            .collect::<Vec<_>>(),
        ["ACME-1", "ACME-2"]
    );
    let w1 = store
        .workspace_ticket(&TicketId::new("w1"))
        .await
        .expect("read")
        .expect("w1");
    assert_eq!(w1, made.workspace_tickets[0]);
    assert_eq!(
        store
            .workspace_ticket_by_key(&w1.key)
            .await
            .expect("by key"),
        Some(w1.clone())
    );
    assert_eq!(
        store
            .workspace_tickets(&default, 10)
            .await
            .expect("list")
            .iter()
            .map(|t| t.key.to_string())
            .collect::<Vec<_>>(),
        ["ACME-2", "ACME-1"],
        "newest first"
    );
    assert!(
        store
            .workspace_tickets(&other, 10)
            .await
            .expect("other")
            .is_empty()
    );
    // The prefix is fixed once there are tickets.
    assert!(matches!(
        store
            .set_workspace_key_prefix(&default, Some(&KeyPrefix::new("CORP").expect("p")))
            .await,
        Err(WorkError::Conflict(_))
    ));
    // A stale revision conflicts; a fresh one writes and bumps.
    let mut moved = w1.clone();
    moved.status = TicketStatus::Cancelled;
    store
        .commit(Changes {
            workspace_tickets: vec![moved.clone()],
            ..Changes::default()
        })
        .await
        .expect("move");
    assert!(matches!(
        store
            .commit(Changes {
                workspace_tickets: vec![moved],
                ..Changes::default()
            })
            .await,
        Err(WorkError::Conflict(_))
    ));
    let w1 = store
        .workspace_ticket(&TicketId::new("w1"))
        .await
        .expect("read")
        .expect("w1");
    assert_eq!((w1.status, w1.rev), (TicketStatus::Cancelled, 1));
    // Children: linked in the same step as the parent that is made with them.
    let both = store
        .commit(Changes {
            new_workspace_tickets: vec![new_ws("w3", &default, 5)],
            new_tickets: vec![NewTicket {
                id: TicketId::new("c1"),
                project: "site".to_owned(),
                draft: draft("child"),
                agent: None,
                conversation: None,
                creation: None,
                created_at: 6,
            }],
            parents: vec![ParentLink {
                child: TicketId::new("c1"),
                parent: TicketId::new("w3"),
            }],
            ..Changes::default()
        })
        .await
        .expect("parent and child");
    let parent_key = both.workspace_tickets[0].key.clone();
    assert_eq!(both.tickets[0].parent, Some(parent_key.clone()));
    let stored = store
        .ticket(&TicketId::new("c1"))
        .await
        .expect("r")
        .expect("c1");
    assert_eq!(stored.parent, Some(parent_key.clone()));
    let children = store.children_of(&parent_key).await.expect("children");
    assert_eq!(
        children.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(),
        ["c1"]
    );
    // Refusals write nothing: another workspace's project, a second parent, a project ticket as
    // the parent, and an unknown parent.
    let away = open_ticket(store, "a1", "away", 7).await;
    let refusals = [
        ParentLink {
            child: away.id.clone(),
            parent: TicketId::new("w2"),
        },
        ParentLink {
            child: TicketId::new("c1"),
            parent: TicketId::new("w2"),
        },
        ParentLink {
            child: away.id.clone(),
            parent: TicketId::new("p1"),
        },
        ParentLink {
            child: away.id.clone(),
            parent: TicketId::new("nope"),
        },
    ];
    for link in refusals {
        let refused = store
            .commit(Changes {
                new_workspace_tickets: vec![new_ws("never", &default, 8)],
                parents: vec![link],
                ..Changes::default()
            })
            .await;
        assert!(refused.is_err(), "{refused:?}");
    }
    assert_eq!(
        store
            .workspace_tickets(&default, 10)
            .await
            .expect("list")
            .len(),
        3,
        "the refused steps wrote no workspace ticket"
    );
    assert_eq!(
        store.ticket(&away.id).await.expect("r").expect("a1").parent,
        None
    );
}

fn project(name: &str, prefix: &str) -> Project {
    Project::new(
        name,
        KeyPrefix::new(prefix).expect("prefix"),
        AgentProfile::new("claude-code"),
    )
}

async fn open_ticket(store: &impl WorkStore, id: &str, project: &str, at: i64) -> Ticket {
    let changes = Changes {
        new_tickets: vec![NewTicket {
            id: TicketId::new(id),
            project: project.to_owned(),
            draft: TicketDraft {
                title: format!("title {id}"),
                description: String::new(),
                origin: Origin::Api,
                status: TicketStatus::Todo,
            },
            agent: None,
            conversation: None,
            creation: None,
            created_at: at,
        }],
        ..Changes::default()
    };
    store.commit(changes).await.expect("open").tickets.remove(0)
}

fn queued(id: &str, ticket: &Ticket, at: i64) -> Run {
    Run::enqueue(
        RunId::new(id),
        ticket.id.clone(),
        &ticket.project,
        &AgentProfile::new("claude-code"),
        at,
    )
    .for_agent(ticket.agent.clone())
}

async fn put_run(store: &impl WorkStore, run: Run) {
    store
        .commit(Changes {
            new_runs: vec![run],
            ..Changes::default()
        })
        .await
        .expect("run");
}

fn request(runtime: &str) -> ClaimRequest {
    ClaimRequest {
        runtime: runtime.to_owned(),
        free_slots: 1,
        providers: vec!["claude-code".to_owned()],
        labels: vec!["gpu".to_owned()],
        talk: false,
    }
}

/// What `fogon sync` applies (D133): the repositories, the model and effort, the token limit and
/// the rendered prompt survive a write and an update that changes them.
async fn the_applied_configuration_round_trips(store: &impl WorkStore) {
    let mut configured = project("alpha", "ALF");
    configured.repos = vec![
        Repo {
            url: "https://github.com/acme/alpha".to_owned(),
            home: true,
        },
        Repo {
            url: "https://github.com/acme/lib".to_owned(),
            home: false,
        },
    ];
    configured.profile.model = Some("opus".to_owned());
    configured.profile.effort = Some("high".to_owned());
    configured.profile.limits_tokens = Some(400_000);
    configured.profile.limits_minutes = Some(60);
    configured.profile.system_prompt = Some("You are the agent.\nBe brief.".to_owned());
    store.put_project(&configured).await.expect("put");
    assert_eq!(
        store.project("alpha").await.expect("read"),
        Some(configured.clone())
    );

    configured.repos.pop();
    configured.profile.limits_tokens = None;
    configured.profile.system_prompt = None;
    store.put_project(&configured).await.expect("update");
    assert_eq!(
        store.project("alpha").await.expect("read"),
        Some(configured)
    );
}

fn sample_guardrails() -> Guardrails {
    let mut g = Guardrails::default();
    g.commands.allow = vec![
        CommandPattern::new("cargo").expect("pattern"),
        CommandPattern::new("git").expect("pattern"),
    ];
    g.commands.deny = vec![CommandPattern::new("git push --force").expect("pattern")];
    g.network.allow = vec![
        HostPattern::new("*.crates.io").expect("host"),
        HostPattern::new("github.com").expect("host"),
    ];
    g.limits.minutes = Some(60);
    g.limits.tokens = Some(5_000_000_000);
    g.pr.max_lines = Some(400);
    g.pr.protected_paths = vec![PathPattern::new(".github/**").expect("path")];
    g.before_start = vec![GuardScript::new("make deps").expect("script")];
    g.before_done = vec![
        GuardScript::new("make check").expect("script"),
        GuardScript::new("make lint").expect("script"),
    ];
    g
}

/// The guardrails of a project and of an agent come back as written, can be cleared, and a store
/// refuses ones that are not valid (S8).
async fn guardrails_round_trip_clear_and_are_validated(store: &impl WorkStore) {
    let mut project = project("guarded", "GRD");
    project.guardrails = sample_guardrails();
    store.put_project(&project).await.expect("put project");
    assert_eq!(
        store.project("guarded").await.expect("read"),
        Some(project.clone())
    );
    let mut agent = agent_named("default", "careful");
    agent.guardrails = sample_guardrails();
    store.put_agent(&agent).await.expect("put agent");
    let name = AgentName::new("careful").expect("name");
    let stored = store
        .agent(&workspace_named("default"), &name)
        .await
        .expect("read")
        .expect("exists");
    assert_eq!(stored.guardrails, sample_guardrails());

    project.guardrails = Guardrails::default();
    store.put_project(&project).await.expect("clear project");
    assert!(
        store
            .project("guarded")
            .await
            .expect("read")
            .expect("exists")
            .guardrails
            .is_empty()
    );
    agent.guardrails = Guardrails::default();
    agent.guardrails.limits.minutes = Some(5);
    store.put_agent(&agent).await.expect("update agent");
    let stored = store
        .agent(&workspace_named("default"), &name)
        .await
        .expect("read")
        .expect("exists");
    assert_eq!(stored.guardrails.limits.minutes, Some(5));
    assert_eq!(stored.guardrails.limits.tokens, None);

    let mut bad = agent.clone();
    bad.guardrails.limits.minutes = Some(0);
    assert!(
        store.put_agent(&bad).await.is_err(),
        "an agent with zero minutes"
    );
    let mut bad_project = project;
    bad_project.guardrails.pr.max_lines = Some(0);
    assert!(store.put_project(&bad_project).await.is_err());
    let after = store
        .agent(&workspace_named("default"), &name)
        .await
        .expect("read")
        .expect("exists");
    assert_eq!(
        after.guardrails.limits.minutes,
        Some(5),
        "nothing was written"
    );
}

async fn keys_are_allocated_per_project(store: &impl WorkStore) {
    store
        .put_project(&project("alpha", "ALF"))
        .await
        .expect("alpha");
    store
        .put_project(&project("beta", "BE"))
        .await
        .expect("beta");
    let a1 = open_ticket(store, "a1", "alpha", NOW).await;
    let b1 = open_ticket(store, "b1", "beta", NOW).await;
    let a2 = open_ticket(store, "a2", "alpha", NOW + 1).await;
    assert_eq!(
        [a1.key.to_string(), b1.key.to_string(), a2.key.to_string()],
        ["ALF-1", "BE-1", "ALF-2"]
    );
    let found = store
        .ticket_by_key(&"ALF-2".parse().unwrap())
        .await
        .expect("by key");
    assert_eq!(found.map(|t| t.id), Some(TicketId::new("a2")));
    let unknown = store
        .commit(Changes {
            new_tickets: vec![NewTicket {
                id: TicketId::new("x"),
                project: "ghost".to_owned(),
                draft: TicketDraft {
                    title: String::new(),
                    description: String::new(),
                    origin: Origin::Api,
                    status: TicketStatus::Todo,
                },
                agent: None,
                conversation: None,
                creation: None,
                created_at: NOW,
            }],
            ..Changes::default()
        })
        .await;
    assert!(matches!(unknown, Err(WorkError::NotFound { .. })));
}

async fn prefixes_are_unique_and_fixed_once_used(store: &impl WorkStore) {
    store
        .put_project(&project("alpha", "ALF"))
        .await
        .expect("alpha");
    assert!(matches!(
        store.put_project(&project("beta", "ALF")).await,
        Err(WorkError::Conflict(_))
    ));
    store
        .put_project(&project("alpha", "AL"))
        .await
        .expect("a prefix may change while empty");
    open_ticket(store, "a1", "alpha", NOW).await;
    assert!(matches!(
        store.put_project(&project("alpha", "ZZ")).await,
        Err(WorkError::Conflict(_))
    ));
    let mut same_prefix = project("alpha", "AL");
    same_prefix.max_concurrent_runs = 3;
    same_prefix.profile.label = Some("gpu".to_owned());
    same_prefix.profile.limits_minutes = Some(30);
    store.put_project(&same_prefix).await.expect("update");
    assert_eq!(
        store.project("alpha").await.expect("get"),
        Some(same_prefix)
    );
    assert_eq!(store.projects().await.expect("all").len(), 1);
    assert_eq!(store.project("nope").await.expect("get"), None);
}

fn message(id: &str, ticket: &str, submission: Option<&str>, at: i64) -> NewMessage {
    NewMessage::new(
        MessageId::new(id),
        TicketId::new(ticket),
        Author::Human,
        "hello",
        at,
    )
    .expect("message")
    .with_submission(submission.map(str::to_owned))
}

async fn messages_are_numbered_and_submissions_unique(store: &impl WorkStore) {
    store
        .put_project(&project("alpha", "ALF"))
        .await
        .expect("alpha");
    store
        .put_project(&project("beta", "BE"))
        .await
        .expect("beta");
    open_ticket(store, "a1", "alpha", NOW).await;
    open_ticket(store, "a2", "alpha", NOW).await;
    open_ticket(store, "b1", "beta", NOW).await;
    let first = store
        .commit(Changes {
            new_messages: vec![
                message("m1", "a1", Some("s-1"), NOW),
                message("m2", "a1", None, NOW + 1),
            ],
            ..Changes::default()
        })
        .await
        .expect("post");
    assert_eq!(
        first.messages.iter().map(|m| m.seq).collect::<Vec<_>>(),
        vec![1, 2]
    );
    let other = store
        .commit(Changes {
            new_messages: vec![message("m3", "a2", None, NOW)],
            ..Changes::default()
        })
        .await
        .expect("other");
    assert_eq!(other.messages[0].seq, 1, "each thread counts from 1");
    let repeat = store
        .commit(Changes {
            new_messages: vec![message("m4", "a2", Some("s-1"), NOW)],
            ..Changes::default()
        })
        .await;
    assert!(
        matches!(repeat, Err(WorkError::Conflict(_))),
        "a submission id is unique in its project"
    );
    store
        .commit(Changes {
            new_messages: vec![message("m5", "b1", Some("s-1"), NOW)],
            ..Changes::default()
        })
        .await
        .expect("another project may reuse it");
    let found = store
        .message_by_submission("alpha", "s-1")
        .await
        .expect("find")
        .expect("some");
    assert_eq!(
        (found.id, found.ticket),
        (MessageId::new("m1"), TicketId::new("a1"))
    );
    assert_eq!(
        store
            .message_by_submission("alpha", "none")
            .await
            .expect("find"),
        None
    );
    let after = store
        .messages(&TicketId::new("a1"), 1, 10)
        .await
        .expect("after");
    assert_eq!(after.iter().map(|m| m.seq).collect::<Vec<_>>(), vec![2]);
    assert_eq!(
        store
            .messages(&TicketId::new("a1"), 0, 1)
            .await
            .expect("limit")
            .len(),
        1
    );
}

async fn a_stale_revision_conflicts_and_writes_nothing(store: &impl WorkStore) {
    store
        .put_project(&project("alpha", "ALF"))
        .await
        .expect("alpha");
    let ticket = open_ticket(store, "a1", "alpha", NOW).await;
    let mut edited = ticket.clone();
    edited
        .transition(TicketStatus::InProgress, NOW + 1)
        .expect("move");
    store
        .commit(Changes {
            tickets: vec![edited.clone()],
            ..Changes::default()
        })
        .await
        .expect("first write");
    let stored = store.ticket(&ticket.id).await.expect("get").expect("some");
    assert_eq!((stored.status, stored.rev), (TicketStatus::InProgress, 1));
    let mut stale = ticket.clone();
    "stale".clone_into(&mut stale.title);
    let run = queued("r1", &ticket, NOW);
    let result = store
        .commit(Changes {
            tickets: vec![stale],
            new_runs: vec![run],
            ..Changes::default()
        })
        .await;
    assert!(matches!(result, Err(WorkError::Conflict(_))));
    assert_eq!(
        store.run(&RunId::new("r1")).await.expect("get"),
        None,
        "the whole step is undone"
    );
    assert_eq!(
        store
            .ticket(&ticket.id)
            .await
            .expect("get")
            .expect("some")
            .title,
        "title a1"
    );
    let missing = store
        .commit(Changes {
            tickets: vec![Ticket {
                id: TicketId::new("ghost"),
                ..ticket
            }],
            ..Changes::default()
        })
        .await;
    assert!(matches!(missing, Err(WorkError::NotFound { .. })));
}

async fn every_field_round_trips(store: &impl WorkStore) {
    store
        .put_project(&project("alpha", "ALF"))
        .await
        .expect("alpha");
    let mut ticket = open_ticket(store, "a1", "alpha", NOW).await;
    ticket.result = Some(TicketResult {
        summary: "done it".to_owned(),
        pull_requests: vec!["https://x/1".to_owned(), "https://x/2".to_owned()],
    });
    ticket.session = Some(TicketSession {
        id: "sess".to_owned(),
        runtime: "mac".to_owned(),
    });
    ticket.consumed_messages = 4;
    "line one\nline two".clone_into(&mut ticket.description);
    store
        .commit(Changes {
            tickets: vec![ticket.clone()],
            ..Changes::default()
        })
        .await
        .expect("write");
    let back = store.ticket(&ticket.id).await.expect("get").expect("some");
    assert_eq!(
        back,
        Ticket {
            rev: 1,
            ..ticket.clone()
        }
    );
    let mut run = queued("r1", &ticket, NOW);
    run.requirements.runtime = Some("mac".to_owned());
    run.requirements.label = Some("gpu".to_owned());
    run.retry_lost = true;
    run.max_minutes = 30;
    put_run(store, run.clone()).await;
    let mut claimed = store.run(&run.id).await.expect("get").expect("some");
    assert_eq!(claimed, run);
    claimed
        .claim(
            crate::work::domain::ClaimGrant {
                runtime: "mac".to_owned(),
                messages_to: 4,
                session_in: Some("sess".to_owned()),
            },
            NOW + 5,
            TTL,
        )
        .expect("claim");
    claimed.start(NOW + 6).expect("start");
    claimed.usage = RunUsage {
        input_tokens: 1,
        output_tokens: 2,
        cache_read_tokens: 3,
        cache_creation_tokens: 4,
    };
    claimed.cancel_requested = true;
    claimed.session_out = Some("sess2".to_owned());
    claimed.failure = Some(Failure {
        code: "c".to_owned(),
        text: "t".to_owned(),
    });
    store
        .commit(Changes {
            runs: vec![claimed.clone()],
            ..Changes::default()
        })
        .await
        .expect("write run");
    let back = store.run(&run.id).await.expect("get").expect("some");
    assert_eq!(back, Run { rev: 1, ..claimed });
}

async fn queries_filter_and_order(store: &impl WorkStore) {
    store
        .put_project(&project("alpha", "ALF"))
        .await
        .expect("alpha");
    store
        .put_project(&project("beta", "BE"))
        .await
        .expect("beta");
    let a1 = open_ticket(store, "a1", "alpha", NOW).await;
    open_ticket(store, "a2", "alpha", NOW + 10).await;
    open_ticket(store, "b1", "beta", NOW + 5).await;
    let all = store
        .tickets(&TicketFilter::default(), 10)
        .await
        .expect("all");
    assert_eq!(
        all.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(),
        vec!["a2", "b1", "a1"]
    );
    let only = TicketFilter {
        project: Some("alpha".to_owned()),
        status: Some(TicketStatus::Todo),
    };
    assert_eq!(store.tickets(&only, 10).await.expect("filtered").len(), 2);
    let none = TicketFilter {
        status: Some(TicketStatus::Done),
        ..TicketFilter::default()
    };
    assert!(store.tickets(&none, 10).await.expect("none").is_empty());
    assert_eq!(
        store
            .tickets(&TicketFilter::default(), 1)
            .await
            .expect("limit")
            .len(),
        1
    );
    put_run(store, queued("r2", &a1, NOW + 2)).await;
    put_run(store, queued("r1", &a1, NOW + 1)).await;
    let runs = store.runs_of_ticket(&a1.id).await.expect("runs");
    assert_eq!(
        runs.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(),
        vec!["r1", "r2"]
    );
    assert_eq!(
        store.runs_in(&[RunStatus::Queued]).await.expect("in").len(),
        2
    );
    assert!(
        store
            .runs_in(&[RunStatus::Running])
            .await
            .expect("in")
            .is_empty()
    );
    assert!(store.runs_leased_by("rt").await.expect("leased").is_empty());
}

fn event(run: &str, seq: u64) -> RunEvent {
    RunEvent::new(RunId::new(run), seq, NOW, EventKind::Text, "hi")
}

async fn events_are_unique_ordered_and_ranged(store: &impl WorkStore) {
    store
        .put_project(&project("alpha", "ALF"))
        .await
        .expect("alpha");
    let ticket = open_ticket(store, "a1", "alpha", NOW).await;
    put_run(store, queued("r1", &ticket, NOW)).await;
    let run = RunId::new("r1");
    assert_eq!(store.last_event_seq(&run).await.expect("last"), 0);
    store
        .commit(Changes {
            events: vec![event("r1", 1), event("r1", 2), event("r1", 3)],
            ..Changes::default()
        })
        .await
        .expect("append");
    assert_eq!(store.last_event_seq(&run).await.expect("last"), 3);
    let again = store
        .commit(Changes {
            events: vec![event("r1", 4), event("r1", 3)],
            ..Changes::default()
        })
        .await;
    assert!(matches!(again, Err(WorkError::Conflict(_))));
    assert_eq!(
        store.last_event_seq(&run).await.expect("last"),
        3,
        "a refused step stores none of its events"
    );
    let tail = store.events(&run, 1, 10).await.expect("tail");
    assert_eq!(tail.iter().map(|e| e.seq).collect::<Vec<_>>(), vec![2, 3]);
    assert_eq!(store.events(&run, 0, 2).await.expect("limit").len(), 2);
    let mut cut = event("r1", 4);
    cut.payload = "é".repeat(8);
    cut.truncated = true;
    cut.kind = EventKind::ToolResult;
    store
        .commit(Changes {
            events: vec![cut.clone()],
            ..Changes::default()
        })
        .await
        .expect("append");
    assert_eq!(store.events(&run, 3, 10).await.expect("one"), vec![cut]);
    assert!(
        store
            .events(&RunId::new("other"), 0, 10)
            .await
            .expect("none")
            .is_empty()
    );
}

async fn claims_follow_the_policy(store: &impl WorkStore) {
    let mut alpha = project("alpha", "ALF");
    alpha.max_concurrent_runs = 2;
    store.put_project(&alpha).await.expect("alpha");
    store
        .put_project(&project("beta", "BE"))
        .await
        .expect("beta");
    let a1 = open_ticket(store, "a1", "alpha", NOW).await;
    let a2 = open_ticket(store, "a2", "alpha", NOW).await;
    let a3 = open_ticket(store, "a3", "alpha", NOW).await;
    let b1 = open_ticket(store, "b1", "beta", NOW).await;
    store
        .commit(Changes {
            new_messages: vec![
                message("m1", "a1", None, NOW),
                message("m2", "a1", None, NOW),
            ],
            ..Changes::default()
        })
        .await
        .expect("messages");
    put_run(store, queued("r-a1", &a1, NOW + 1)).await;
    put_run(store, queued("r-a1b", &a1, NOW + 2)).await;
    put_run(store, queued("r-a2", &a2, NOW + 3)).await;
    put_run(store, queued("r-a3", &a3, NOW + 4)).await;
    let mut pinned = queued("r-b1", &b1, NOW);
    pinned.requirements.runtime = Some("mac".to_owned());
    put_run(store, pinned).await;

    assert!(
        store
            .claim_next(
                &WorkspaceName::default(),
                &ClaimRequest {
                    free_slots: 0,
                    ..request("rt")
                },
                NOW + 9,
                TTL
            )
            .await
            .expect("no slots")
            .is_none()
    );
    assert!(
        store
            .claim_next(
                &WorkspaceName::default(),
                &ClaimRequest {
                    providers: vec!["codex".to_owned()],
                    ..request("rt")
                },
                NOW + 9,
                TTL
            )
            .await
            .expect("provider")
            .is_none()
    );

    let first = store
        .claim_next(&WorkspaceName::default(), &request("rt"), NOW + 9, TTL)
        .await
        .expect("claim")
        .expect("a run");
    assert_eq!(
        first.run.id.as_str(),
        "r-a1",
        "the oldest first, though r-b1 is older it is pinned elsewhere"
    );
    assert_eq!(
        (first.run.status, first.ticket.status),
        (RunStatus::Claimed, TicketStatus::InProgress)
    );
    assert_eq!(first.run.messages_to, 2);
    let lease = first.run.lease.clone().expect("lease");
    assert_eq!(
        (lease.runtime.as_str(), lease.expires_at),
        ("rt", NOW + 9 + TTL)
    );
    assert_eq!(store.runs_leased_by("rt").await.expect("leased").len(), 1);

    let second = store
        .claim_next(&WorkspaceName::default(), &request("rt"), NOW + 9, TTL)
        .await
        .expect("claim")
        .expect("a run");
    assert_eq!(
        second.run.id.as_str(),
        "r-a2",
        "r-a1b waits: its ticket has an active run"
    );
    assert!(
        store
            .claim_next(&WorkspaceName::default(), &request("rt"), NOW + 9, TTL)
            .await
            .expect("limit")
            .is_none(),
        "alpha is at its limit of two"
    );

    let pinned = store
        .claim_next(&WorkspaceName::default(), &request("mac"), NOW + 9, TTL)
        .await
        .expect("claim")
        .expect("a run");
    assert_eq!(pinned.run.id.as_str(), "r-b1");
    assert_eq!(pinned.run.runtime.as_deref(), Some("mac"));
}

async fn a_claim_is_atomic(store: &impl WorkStore) {
    store
        .put_project(&project("alpha", "ALF"))
        .await
        .expect("alpha");
    let ticket = open_ticket(store, "a1", "alpha", NOW).await;
    put_run(store, queued("r1", &ticket, NOW)).await;
    let (one, two) = join2(
        store.claim_next(&WorkspaceName::default(), &request("rt-1"), NOW, TTL),
        store.claim_next(&WorkspaceName::default(), &request("rt-2"), NOW, TTL),
    )
    .await;
    let winners = [one.expect("claim"), two.expect("claim")];
    assert_eq!(winners.iter().flatten().count(), 1, "one run, one winner");
    let run = store
        .run(&RunId::new("r1"))
        .await
        .expect("get")
        .expect("some");
    assert_eq!(run.status, RunStatus::Claimed);
    assert_eq!(run.rev, 1);
}

async fn a_claim_skips_a_run_whose_ticket_cannot_take_it(store: &impl WorkStore) {
    store
        .put_project(&project("alpha", "ALF"))
        .await
        .expect("alpha");
    let mut stuck = open_ticket(store, "a1", "alpha", NOW).await;
    let next = open_ticket(store, "a2", "alpha", NOW + 1).await;
    put_run(store, queued("r1", &stuck, NOW)).await;
    put_run(store, queued("r2", &next, NOW + 1)).await;
    // The first ticket is `done` while its run still waits: it cannot go to `in_progress`.
    stuck.status = TicketStatus::Done;
    store
        .commit(Changes {
            tickets: vec![stuck],
            ..Changes::default()
        })
        .await
        .expect("poison");
    let claimed = store
        .claim_next(&WorkspaceName::default(), &request("rt-1"), NOW + 2, TTL)
        .await
        .expect("one bad run never fails the claim")
        .expect("the next run");
    assert_eq!(claimed.run.id, RunId::new("r2"));
}

/// Polls two futures together on the caller's task.
async fn join2<A: Future, B: Future>(a: A, b: B) -> (A::Output, B::Output) {
    let mut a = pin!(a);
    let mut b = pin!(b);
    let (mut out_a, mut out_b) = (None, None);
    std::future::poll_fn(|cx| {
        if out_a.is_none()
            && let Poll::Ready(value) = a.as_mut().poll(cx)
        {
            out_a = Some(value);
        }
        if out_b.is_none()
            && let Poll::Ready(value) = b.as_mut().poll(cx)
        {
            out_b = Some(value);
        }
        if out_a.is_some() && out_b.is_some() {
            Poll::Ready(())
        } else {
            Poll::Pending
        }
    })
    .await;
    (out_a.expect("a is ready"), out_b.expect("b is ready"))
}

/// A runtime of one workspace never gets a run of a project of another (D140); the workspace is
/// the claimer's, not the run's.
async fn a_claim_stays_inside_the_runtimes_workspace(store: &impl WorkStore) {
    let team = workspace_named("team");
    store
        .put_workspace(&Workspace::new(team.clone(), 1))
        .await
        .expect("workspace");
    store
        .put_project(&project("home", "HOME"))
        .await
        .expect("home");
    store
        .put_project(&project("away", "AWAY").in_workspace(team.clone()))
        .await
        .expect("away");
    let away = open_ticket(store, "t-away", "away", NOW).await;
    put_run(store, queued("r-away", &away, NOW + 1)).await;

    let default = WorkspaceName::default();
    assert!(
        store
            .claim_next(&default, &request("rt-a"), NOW + 9, TTL)
            .await
            .expect("claim")
            .is_none(),
        "a runtime of default gets nothing of team"
    );
    let got = store
        .claim_next(&team, &request("rt-b"), NOW + 9, TTL)
        .await
        .expect("claim")
        .expect("a runtime of team gets it");
    assert_eq!(got.run.id.as_str(), "r-away");

    // The same holds the other way round: a queued run of `default` is not for team.
    let home = open_ticket(store, "t-home", "home", NOW).await;
    put_run(store, queued("r-home", &home, NOW + 2)).await;
    assert!(
        store
            .claim_next(&team, &request("rt-b"), NOW + 10, TTL)
            .await
            .expect("claim")
            .is_none()
    );
    let got = store
        .claim_next(&default, &request("rt-a"), NOW + 10, TTL)
        .await
        .expect("claim")
        .expect("default's run");
    assert_eq!(got.run.id.as_str(), "r-home");
}

async fn assigned(store: &impl WorkStore, project: &str) -> Vec<String> {
    store
        .agents_of_project(project)
        .await
        .expect("assignments")
        .iter()
        .map(ToString::to_string)
        .collect()
}

/// A project's default agent is assigned from the moment the project is written, with no call;
/// pointing the default elsewhere assigns the new one and leaves the old one assigned.
async fn the_default_agent_is_assigned_with_the_project(store: &impl WorkStore) {
    for name in ["dev", "qa"] {
        store
            .put_agent(&agent_named("default", name))
            .await
            .expect("agent");
    }
    let mut alpha = project("alpha", "ALF");
    assert_eq!(assigned(store, "alpha").await, Vec::<String>::new());
    alpha.default_agent = Some(AgentName::new("dev").expect("name"));
    store.put_project(&alpha).await.expect("project");
    assert_eq!(assigned(store, "alpha").await, ["dev"]);

    alpha.default_agent = Some(AgentName::new("qa").expect("name"));
    store.put_project(&alpha).await.expect("repoint");
    assert_eq!(assigned(store, "alpha").await, ["dev", "qa"]);
}

/// Assignment is many to many, idempotent, listed sorted both ways, and never crosses workspaces.
async fn agents_are_assigned_to_projects_of_their_workspace(store: &impl WorkStore) {
    make_workspace(store, "team").await;
    for name in ["zed", "dev", "qa"] {
        store
            .put_agent(&agent_named("default", name))
            .await
            .expect("agent");
    }
    store
        .put_agent(&agent_named("team", "outsider"))
        .await
        .expect("agent");
    store
        .put_project(&project("beta", "BET"))
        .await
        .expect("beta");
    store
        .put_project(&project("alpha", "ALF"))
        .await
        .expect("alpha");
    store
        .put_project(&project("crew", "CRE").in_workspace(workspace_named("team")))
        .await
        .expect("crew");
    let name = |text: &str| AgentName::new(text).expect("name");
    for (project, agent) in [
        ("alpha", "zed"),
        ("alpha", "dev"),
        ("beta", "dev"),
        ("alpha", "dev"),
    ] {
        store
            .assign_agent(project, &name(agent))
            .await
            .expect("assign");
    }
    assert_eq!(assigned(store, "alpha").await, ["dev", "zed"]);
    assert_eq!(assigned(store, "beta").await, ["dev"]);
    assert_eq!(
        store
            .projects_of_agent(&workspace_named("default"), &name("dev"))
            .await
            .expect("projects"),
        ["alpha", "beta"]
    );
    assert_eq!(
        store
            .projects_of_agent(&workspace_named("default"), &name("qa"))
            .await
            .expect("projects"),
        Vec::<String>::new()
    );

    // An agent of another workspace, an unknown agent and an unknown project are NotFound.
    for (project, agent, kind) in [
        ("alpha", "outsider", "agent"),
        ("crew", "dev", "agent"),
        ("alpha", "ghost", "agent"),
        ("ghost", "dev", "project"),
    ] {
        let refused = store.assign_agent(project, &name(agent)).await;
        assert!(
            matches!(&refused, Err(WorkError::NotFound { kind: k, .. }) if *k == kind),
            "{project}/{agent}: {refused:?}"
        );
    }
    assert_eq!(assigned(store, "crew").await, Vec::<String>::new());

    // Taking an agent off a project removes only that pair; taking it off twice finds nothing.
    store
        .unassign_agent("alpha", &name("zed"))
        .await
        .expect("unassign");
    assert_eq!(assigned(store, "alpha").await, ["dev"]);
    let again = store.unassign_agent("alpha", &name("zed")).await;
    assert!(
        matches!(
            &again,
            Err(WorkError::NotFound {
                kind: "assignment",
                ..
            })
        ),
        "{again:?}"
    );
    let unknown = store.unassign_agent("ghost", &name("zed")).await;
    assert!(
        matches!(
            &unknown,
            Err(WorkError::NotFound {
                kind: "project",
                ..
            })
        ),
        "{unknown:?}"
    );
}

async fn the_default_agent_cannot_be_unassigned(store: &impl WorkStore) {
    store
        .put_agent(&agent_named("default", "dev"))
        .await
        .expect("agent");
    let mut alpha = project("alpha", "ALF");
    alpha.default_agent = Some(AgentName::new("dev").expect("name"));
    store.put_project(&alpha).await.expect("project");
    let refused = store
        .unassign_agent("alpha", &AgentName::new("dev").expect("name"))
        .await;
    assert!(
        matches!(&refused, Err(WorkError::Conflict(_))),
        "{refused:?}"
    );
    assert_eq!(assigned(store, "alpha").await, ["dev"]);
}

/// Deleting an agent takes its assignments with it (only those of its own workspace) and the
/// tickets that named it name no agent; deleting the default stays refused.
async fn deleting_an_agent_removes_its_assignments_and_clears_its_tickets(store: &impl WorkStore) {
    make_workspace(store, "team").await;
    let name = |text: &str| AgentName::new(text).expect("name");
    for who in ["lead", "spare"] {
        store
            .put_agent(&agent_named("default", who))
            .await
            .expect("agent");
    }
    // The same name in another workspace is another agent.
    store
        .put_agent(&agent_named("team", "spare"))
        .await
        .expect("agent");
    let mut alpha = project("alpha", "ALF");
    alpha.default_agent = Some(name("lead"));
    store.put_project(&alpha).await.expect("alpha");
    let mut crew = project("crew", "CRE").in_workspace(workspace_named("team"));
    crew.default_agent = Some(name("spare"));
    store.put_project(&crew).await.expect("crew");
    store
        .assign_agent("alpha", &name("spare"))
        .await
        .expect("assign");

    let mut ticket = open_ticket(store, "a1", "alpha", NOW).await;
    ticket.agent = Some(name("spare"));
    store
        .commit(Changes {
            tickets: vec![ticket.clone()],
            ..Changes::default()
        })
        .await
        .expect("assign the ticket");

    let before = store.ticket(&ticket.id).await.expect("get").expect("some");
    assert_eq!(before.agent, Some(name("spare")));
    store
        .delete_agent(&workspace_named("default"), &name("spare"))
        .await
        .expect("delete");
    assert_eq!(assigned(store, "alpha").await, ["lead"]);
    assert_eq!(
        assigned(store, "crew").await,
        ["spare"],
        "the other workspace's agent stays"
    );
    let back = store.ticket(&ticket.id).await.expect("get").expect("some");
    assert_eq!(back.agent, None);
    assert_eq!(back.rev, before.rev + 1);

    let refused = store
        .delete_agent(&workspace_named("default"), &name("lead"))
        .await;
    assert!(
        matches!(&refused, Err(WorkError::Conflict(_))),
        "{refused:?}"
    );
    assert_eq!(assigned(store, "alpha").await, ["lead"]);
}

/// A new ticket is stored with the agent it is opened for, and an update changes it.
async fn a_ticket_keeps_the_agent_it_is_written_with(store: &impl WorkStore) {
    let name = |text: &str| AgentName::new(text).expect("name");
    for who in ["dev", "qa"] {
        store
            .put_agent(&agent_named("default", who))
            .await
            .expect("agent");
    }
    let mut alpha = project("alpha", "ALF");
    alpha.default_agent = Some(name("dev"));
    store.put_project(&alpha).await.expect("alpha");
    let created = store
        .commit(Changes {
            new_tickets: vec![NewTicket {
                id: TicketId::new("a1"),
                project: "alpha".to_owned(),
                draft: TicketDraft {
                    title: "t".to_owned(),
                    description: String::new(),
                    origin: Origin::Api,
                    status: TicketStatus::Backlog,
                },
                agent: Some(name("dev")),
                conversation: None,
                creation: None,
                created_at: NOW,
            }],
            ..Changes::default()
        })
        .await
        .expect("open")
        .tickets
        .remove(0);
    assert_eq!(created.agent, Some(name("dev")));
    let stored = store.ticket(&created.id).await.expect("get").expect("some");
    assert_eq!(stored, created);

    let mut moved = stored;
    moved.agent = Some(name("qa"));
    store
        .commit(Changes {
            tickets: vec![moved.clone()],
            ..Changes::default()
        })
        .await
        .expect("write");
    let back = store.ticket(&created.id).await.expect("get").expect("some");
    assert_eq!(back.agent, Some(name("qa")));
}

fn name_of(text: &str) -> AgentName {
    AgentName::new(text).expect("agent name")
}

/// Puts the agents (with their caps) and a project whose default agent is the first.
async fn capped_project(
    store: &impl WorkStore,
    project_name: &str,
    prefix: &str,
    max_concurrent: u32,
    agents: &[(&str, Option<u32>)],
) {
    for (who, cap) in agents {
        let mut agent = agent_named("default", who);
        agent.max_parallel_runs = *cap;
        store.put_agent(&agent).await.expect("agent");
    }
    let mut project = project(project_name, prefix);
    project.max_concurrent_runs = max_concurrent;
    project.default_agent = agents.first().map(|(who, _)| name_of(who));
    store.put_project(&project).await.expect("project");
    for (who, _) in agents {
        store
            .assign_agent(project_name, &name_of(who))
            .await
            .expect("assign");
    }
}

/// A ticket of the project that names its agent.
async fn ticket_of(
    store: &impl WorkStore,
    id: &str,
    project: &str,
    agent: &str,
    at: i64,
) -> Ticket {
    store
        .commit(Changes {
            new_tickets: vec![NewTicket {
                id: TicketId::new(id),
                project: project.to_owned(),
                draft: TicketDraft {
                    title: id.to_owned(),
                    description: String::new(),
                    origin: Origin::Api,
                    status: TicketStatus::Todo,
                },
                agent: Some(name_of(agent)),
                conversation: None,
                creation: None,
                created_at: at,
            }],
            ..Changes::default()
        })
        .await
        .expect("open")
        .tickets
        .remove(0)
}

async fn claim_id(store: &impl WorkStore, at: i64) -> Option<String> {
    store
        .claim_next(&WorkspaceName::default(), &request("rt"), at, TTL)
        .await
        .expect("claim")
        .map(|claimed| claimed.run.id.as_str().to_owned())
}

/// An agent with `max_parallel_runs` 1 gets a second run only when the first no longer holds a
/// live lease: it ended, or the lease sweep moved it on after its lease lapsed (the same notion as
/// the project's cap).
async fn an_agent_never_runs_more_than_its_maximum_at_once(store: &impl WorkStore) {
    capped_project(store, "alpha", "ALF", 5, &[("dev", Some(1))]).await;
    let t1 = ticket_of(store, "t1", "alpha", "dev", NOW).await;
    let t2 = ticket_of(store, "t2", "alpha", "dev", NOW + 1).await;
    put_run(store, queued("r1", &t1, NOW)).await;
    put_run(store, queued("r2", &t2, NOW + 1)).await;
    assert_eq!(claim_id(store, NOW + 2).await.as_deref(), Some("r1"));
    assert_eq!(
        claim_id(store, NOW + 3).await,
        None,
        "the project has room but dev is at its maximum of one"
    );
    // The first run ends: its slot is free again.
    let mut first = store
        .run(&RunId::new("r1"))
        .await
        .expect("get")
        .expect("r1");
    first.start(NOW + 4).expect("start");
    first
        .finish(
            crate::work::domain::Outcome {
                status: RunStatus::Succeeded,
                usage: RunUsage::default(),
                session: None,
                failure: None,
            },
            NOW + 5,
        )
        .expect("finish");
    store
        .commit(Changes {
            runs: vec![first],
            ..Changes::default()
        })
        .await
        .expect("end r1");
    assert_eq!(claim_id(store, NOW + 6).await.as_deref(), Some("r2"));
}

/// A run belongs to the agent it was queued for (L51): moving its ticket to another agent
/// afterwards neither frees the first agent's slot nor takes the second's, and the store keeps the
/// agent with the run.
async fn a_run_counts_for_the_agent_it_was_queued_for_whatever_its_ticket_says_now(
    store: &impl WorkStore,
) {
    capped_project(
        store,
        "alpha",
        "ALF",
        5,
        &[("dev", Some(1)), ("qa", Some(1))],
    )
    .await;
    let t1 = ticket_of(store, "t1", "alpha", "dev", NOW).await;
    let t2 = ticket_of(store, "t2", "alpha", "dev", NOW + 1).await;
    put_run(store, queued("r1", &t1, NOW)).await;
    put_run(store, queued("r2", &t2, NOW + 1)).await;
    let stored = store
        .run(&RunId::new("r1"))
        .await
        .expect("get")
        .expect("r1");
    assert_eq!(stored.agent, Some(name_of("dev")), "kept with the run");
    assert_eq!(claim_id(store, NOW + 2).await.as_deref(), Some("r1"));
    // The ticket of the waiting run moves to qa behind the run's back: r2 is still dev's.
    let mut moved = store.ticket(&t2.id).await.expect("get").expect("t2");
    moved.agent = Some(name_of("qa"));
    store
        .commit(Changes {
            tickets: vec![moved],
            ..Changes::default()
        })
        .await
        .expect("move");
    assert_eq!(
        claim_id(store, NOW + 3).await,
        None,
        "dev is at its maximum of one: the run is dev's, not qa's"
    );
}

/// Caps are per agent, and the stricter of the agent's and the project's wins.
async fn the_agent_cap_is_independent_per_agent_and_stacks_with_the_project_cap(
    store: &impl WorkStore,
) {
    // Project cap 2; dev capped at 1, qa at 2, ops uncapped.
    capped_project(
        store,
        "alpha",
        "ALF",
        2,
        &[("dev", Some(1)), ("qa", Some(2)), ("ops", None)],
    )
    .await;
    let d1 = ticket_of(store, "d1", "alpha", "dev", NOW).await;
    let d2 = ticket_of(store, "d2", "alpha", "dev", NOW + 1).await;
    let q1 = ticket_of(store, "q1", "alpha", "qa", NOW + 2).await;
    let o1 = ticket_of(store, "o1", "alpha", "ops", NOW + 3).await;
    put_run(store, queued("r-d1", &d1, NOW)).await;
    put_run(store, queued("r-d2", &d2, NOW + 1)).await;
    put_run(store, queued("r-q1", &q1, NOW + 2)).await;
    put_run(store, queued("r-o1", &o1, NOW + 3)).await;
    assert_eq!(claim_id(store, NOW + 9).await.as_deref(), Some("r-d1"));
    // dev is full, qa is independent of it.
    assert_eq!(claim_id(store, NOW + 9).await.as_deref(), Some("r-q1"));
    // The project cap of two is now reached: the agent caps never loosen it.
    assert_eq!(claim_id(store, NOW + 9).await, None);
}

/// A run skipped for its agent's cap stays queued and the others are claimed in the same call
/// order: no head-of-line blocking.
async fn a_capped_agent_never_blocks_the_runs_of_others(store: &impl WorkStore) {
    capped_project(store, "alpha", "ALF", 5, &[("dev", Some(1)), ("qa", None)]).await;
    capped_project(store, "beta", "BET", 5, &[("dev", Some(1))]).await;
    let d1 = ticket_of(store, "d1", "alpha", "dev", NOW).await;
    let d2 = ticket_of(store, "d2", "alpha", "dev", NOW + 1).await;
    let q1 = ticket_of(store, "q1", "alpha", "qa", NOW + 2).await;
    let b1 = ticket_of(store, "b1", "beta", "dev", NOW + 3).await;
    put_run(store, queued("r-d1", &d1, NOW)).await;
    put_run(store, queued("r-d2", &d2, NOW + 1)).await;
    put_run(store, queued("r-q1", &q1, NOW + 2)).await;
    put_run(store, queued("r-b1", &b1, NOW + 3)).await;
    assert_eq!(claim_id(store, NOW + 9).await.as_deref(), Some("r-d1"));
    assert_eq!(
        claim_id(store, NOW + 9).await.as_deref(),
        Some("r-q1"),
        "r-d2 is older but its agent is full"
    );
    // The agent is one per workspace: dev of the other project counts too.
    assert_eq!(claim_id(store, NOW + 9).await, None);
    let waiting = store
        .run(&RunId::new("r-d2"))
        .await
        .expect("get")
        .expect("r-d2");
    assert_eq!(waiting.status, RunStatus::Queued, "skipped, not dropped");
}

/// With no agent caps the claim is exactly the project-cap policy.
async fn claims_without_agent_caps_behave_as_before(store: &impl WorkStore) {
    capped_project(store, "alpha", "ALF", 2, &[("dev", None), ("qa", None)]).await;
    let t1 = ticket_of(store, "t1", "alpha", "dev", NOW).await;
    let t2 = ticket_of(store, "t2", "alpha", "dev", NOW + 1).await;
    let t3 = ticket_of(store, "t3", "alpha", "qa", NOW + 2).await;
    put_run(store, queued("r1", &t1, NOW)).await;
    put_run(store, queued("r2", &t2, NOW + 1)).await;
    put_run(store, queued("r3", &t3, NOW + 2)).await;
    assert_eq!(claim_id(store, NOW + 9).await.as_deref(), Some("r1"));
    assert_eq!(claim_id(store, NOW + 9).await.as_deref(), Some("r2"));
    assert_eq!(claim_id(store, NOW + 9).await, None, "only the project cap");
}

/// A cap of zero would starve the agent silently: it is refused when the agent is put.
async fn an_agent_cap_of_zero_is_refused(store: &impl WorkStore) {
    let mut agent = agent_named("default", "dev");
    agent.max_parallel_runs = Some(0);
    assert!(matches!(
        store.put_agent(&agent).await,
        Err(WorkError::Domain(_))
    ));
    assert!(
        store
            .agents(&WorkspaceName::default())
            .await
            .expect("list")
            .is_empty()
    );
}

/// D160: the cap of tickets one run creates is checked inside the write, so calls that all passed
/// a read beforehand still leave exactly the cap.
async fn a_run_cannot_create_more_tickets_than_its_guard_allows(store: &impl WorkStore) {
    use crate::work::domain::Creation;
    store
        .put_project(&project("site", "SITE"))
        .await
        .expect("project");
    let made_by = |run: &str, id: String| NewTicket {
        id: TicketId::new(id),
        project: "site".to_owned(),
        draft: TicketDraft {
            title: "made".to_owned(),
            description: String::new(),
            origin: Origin::Agent,
            status: TicketStatus::Backlog,
        },
        agent: None,
        conversation: None,
        creation: Some(Creation {
            agent: name_of("dev"),
            run: RunId::new(run),
            depth: 1,
        }),
        created_at: 1,
    };
    let guarded = |run: &str, ids: std::ops::Range<u32>| Changes {
        new_tickets: ids.map(|n| made_by(run, format!("g-{run}-{n}"))).collect(),
        created_by_run_at_most: Some((RunId::new(run), 10)),
        ..Changes::default()
    };
    store.commit(guarded("r1", 0..6)).await.expect("six");
    // Four more fit; two more than that do not, and nothing of that step is written.
    let over = store.commit(guarded("r1", 6..13)).await;
    assert!(matches!(over, Err(WorkError::Conflict(_))), "{over:?}");
    assert_eq!(
        store
            .tickets_created_by_run(&RunId::new("r1"))
            .await
            .expect("count"),
        6
    );
    store.commit(guarded("r1", 6..10)).await.expect("ten");
    let again = store.commit(guarded("r1", 10..11)).await;
    assert!(matches!(again, Err(WorkError::Conflict(_))), "{again:?}");
    assert_eq!(
        store
            .tickets_created_by_run(&RunId::new("r1"))
            .await
            .expect("count"),
        10
    );
    // Another run has its own ten, and a step without a guard is not limited by it.
    store.commit(guarded("r2", 0..10)).await.expect("r2");
}
