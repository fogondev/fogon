//! Contract tests of the SQLite state store, through the `StateStore` port only.
//! Every test uses its own database file in a temporary directory.

#![allow(clippy::expect_used)] // a test helper may panic

use std::path::PathBuf;
use std::str::FromStr;

use fogon_core::factory::application::{StateError, StateStore};
use fogon_core::factory::domain::{
    ChangeAction, EntityKind, FogonId, NewAgent, NewProject, NewRegistryRepo, NewRuntime,
    NewSyncRun, NewWorkflow, Provider, RemoteId, Role, RuntimeKind, RuntimeState, StateScope,
    SyncChange, SyncOutcome, Timestamp, WorkflowState,
};
use fogon_core::shared::domain::Name;
use fogon_sqlite::SqliteStateStore;
use sqlx::sqlite::SqliteConnectOptions;
use sqlx::{ConnectOptions, Row, SqliteConnection};

struct Fixture {
    _dir: tempfile::TempDir,
    path: PathBuf,
    store: SqliteStateStore,
    scope: StateScope,
}

async fn fixture() -> Fixture {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("state.db");
    let store = SqliteStateStore::open(&path).await.expect("open");
    Fixture {
        _dir: dir,
        path,
        store,
        scope: scope("ws-one"),
    }
}

fn scope(value: &str) -> StateScope {
    StateScope::new(value).expect("scope")
}

fn name(value: &str) -> Name {
    Name::from_str(value).expect("name")
}

fn remote(value: &str) -> RemoteId {
    RemoteId::new(value).expect("remote id")
}

fn new_runtime(n: &str) -> NewRuntime {
    NewRuntime {
        name: name(n),
        kind: RuntimeKind::Host,
        remote_id: remote(&format!("rt-{n}")),
    }
}

fn new_agent(n: &str, runtime: &FogonId) -> NewAgent {
    NewAgent {
        name: name(n),
        role: Some(Role::Developer),
        project: None,
        provider: Provider::ClaudeCode,
        runtime: runtime.clone(),
        remote_id: remote(&format!("ag-{n}")),
    }
}

fn new_project(n: &str, team: Vec<FogonId>) -> NewProject {
    NewProject {
        name: name(n),
        home_repo: "https://github.com/fogondev/fogon".into(),
        team,
        remote_id: remote(&format!("pr-{n}")),
    }
}

async fn raw(path: &PathBuf) -> SqliteConnection {
    SqliteConnectOptions::new()
        .filename(path)
        .connect()
        .await
        .expect("raw connection")
}

fn assert_uuid_v7(id: &FogonId) {
    let text = id.as_str();
    assert_eq!(text.len(), 36);
    assert_eq!(text.as_bytes()[14], b'7', "version nibble of {text}");
}

#[tokio::test]
async fn ac1_open_creates_file_and_directory_and_applies_migration_1() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("nested").join("deeper").join("state.db");
    SqliteStateStore::open(&path).await.expect("open");
    assert!(path.is_file());
    let mut conn = raw(&path).await;
    let rows = sqlx::query("SELECT version, name FROM schema_migrations")
        .fetch_all(&mut conn)
        .await
        .expect("select");
    assert_eq!(rows.len(), 16);
    assert_eq!(rows[15].get::<String, _>(1), "add_agent_project");
    assert_eq!(rows[14].get::<String, _>(1), "add_approval_cards");
    assert_eq!(rows[13].get::<String, _>(1), "add_run_recipe_columns");
    assert_eq!(rows[12].get::<String, _>(1), "add_run_message_tables");
    assert_eq!(rows[11].get::<String, _>(1), "add_comment_tables");
    assert_eq!(rows[10].get::<String, _>(1), "add_status_change_actors");
    assert_eq!(rows[9].get::<String, _>(1), "add_routing_escalations");
    assert_eq!(rows[8].get::<String, _>(1), "add_routing_runs");
    assert_eq!(rows[7].get::<String, _>(1), "add_routing_tables");
    assert_eq!(rows[4].get::<String, _>(1), "add_issue_title_columns");
    assert_eq!(rows[5].get::<String, _>(1), "add_activity_indexes");
    assert_eq!(rows[6].get::<String, _>(1), "add_chat_sessions");
    assert_eq!(rows[0].get::<i64, _>(0), 1);
    assert_eq!(rows[0].get::<String, _>(1), "create_state_tables");
    assert_eq!(rows[1].get::<i64, _>(0), 2);
    assert_eq!(rows[1].get::<String, _>(1), "add_sync_tables");
    assert_eq!(rows[2].get::<i64, _>(0), 3);
    assert_eq!(rows[2].get::<String, _>(1), "add_usage_tables");
    assert_eq!(rows[3].get::<i64, _>(0), 4);
    assert_eq!(rows[3].get::<String, _>(1), "add_status_change_tables");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = |p: &std::path::Path| p.metadata().expect("meta").permissions().mode() & 0o777;
        assert_eq!(mode(&path), 0o600);
        assert_eq!(mode(path.parent().expect("parent")), 0o700);
    }
}

#[tokio::test]
async fn ac2_reopening_applies_nothing_and_keeps_data() {
    let f = fixture().await;
    f.store
        .insert_runtime(&f.scope, new_runtime("host-1"))
        .await
        .expect("insert");
    let mut conn = raw(&f.path).await;
    let before: i64 = sqlx::query("SELECT applied_at FROM schema_migrations")
        .fetch_one(&mut conn)
        .await
        .expect("row")
        .get(0);
    drop(conn);
    drop(f.store);

    let store = SqliteStateStore::open(&f.path).await.expect("reopen");
    let mut conn = raw(&f.path).await;
    let after: i64 = sqlx::query("SELECT applied_at FROM schema_migrations")
        .fetch_one(&mut conn)
        .await
        .expect("row")
        .get(0);
    assert_eq!(before, after);
    // AC12: the data survived closing and reopening.
    let found = store.runtime(&f.scope, &name("host-1")).await.expect("get");
    assert_eq!(found.map(|r| r.remote_id), Some(remote("rt-host-1")));
}

#[tokio::test]
async fn read_only_open_of_a_missing_file_is_none_and_creates_nothing() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("nested").join("state.db");

    let opened = SqliteStateStore::open_read_only(&path).await.expect("open");

    assert!(opened.is_none());
    assert!(!dir.path().join("nested").exists());
}

#[tokio::test]
async fn read_only_open_reads_the_data_and_cannot_write() {
    let f = fixture().await;
    f.store
        .insert_runtime(&f.scope, new_runtime("host-1"))
        .await
        .expect("insert");
    drop(f.store);

    let store = SqliteStateStore::open_read_only(&f.path)
        .await
        .expect("open")
        .expect("the file exists");

    let found = store.runtime(&f.scope, &name("host-1")).await.expect("get");
    assert_eq!(found.map(|r| r.remote_id), Some(remote("rt-host-1")));
    let written = store.insert_runtime(&f.scope, new_runtime("host-2")).await;
    assert!(written.is_err(), "a read-only store accepted a write");
}

#[tokio::test]
async fn read_only_open_refuses_a_file_that_is_not_a_state_and_leaves_it_alone() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("not-a-db.db");
    let content =
        b"this is definitely not a sqlite database, just some text padding padding padding";
    std::fs::write(&path, content).expect("write");

    let error = SqliteStateStore::open_read_only(&path)
        .await
        .expect_err("refused");

    assert!(matches!(error, StateError::Unavailable(_)), "{error:?}");
    assert_eq!(std::fs::read(&path).expect("read"), content);
}

#[tokio::test]
async fn ac7_a_directory_or_a_foreign_file_is_unavailable_and_not_overwritten() {
    let dir = tempfile::tempdir().expect("tempdir");
    let error = SqliteStateStore::open(dir.path()).await.expect_err("dir");
    assert!(matches!(error, StateError::Unavailable(_)));

    let path = dir.path().join("not-a-db.db");
    let content =
        b"this is definitely not a sqlite database, just some text padding padding padding padding";
    std::fs::write(&path, content).expect("write");
    let error = SqliteStateStore::open(&path).await.expect_err("foreign");
    assert!(matches!(error, StateError::Unavailable(_)));
    assert_eq!(std::fs::read(&path).expect("read"), content);
}

#[tokio::test]
async fn ac7_an_uncreatable_parent_is_unavailable() {
    let dir = tempfile::tempdir().expect("tempdir");
    let blocker = dir.path().join("file");
    std::fs::write(&blocker, b"x").expect("write");
    let error = SqliteStateStore::open(&blocker.join("state.db"))
        .await
        .expect_err("parent is a file");
    assert!(matches!(error, StateError::Unavailable(_)));
}

#[tokio::test]
async fn ac8_runtime_crud_and_scopes() {
    let f = fixture().await;
    let s = &f.scope;
    let a = f
        .store
        .insert_runtime(s, new_runtime("b-host"))
        .await
        .expect("a");
    assert_uuid_v7(&a.id);
    f.store
        .insert_runtime(s, new_runtime("a-host"))
        .await
        .expect("b");
    assert_eq!(
        f.store.runtime(s, &name("b-host")).await.expect("get"),
        Some(a.clone())
    );
    let names: Vec<_> = f
        .store
        .runtimes(s)
        .await
        .expect("list")
        .into_iter()
        .map(|r| r.name.to_string())
        .collect();
    assert_eq!(names, ["a-host", "b-host"]);

    let error = f.store.insert_runtime(s, new_runtime("a-host")).await;
    assert!(matches!(
        error,
        Err(StateError::AlreadyExists {
            kind: EntityKind::Runtime,
            ..
        })
    ));
    let other = scope("ws-two");
    f.store
        .insert_runtime(&other, new_runtime("a-host"))
        .await
        .expect("same name, other scope");
    assert_eq!(f.store.runtimes(s).await.expect("list").len(), 2);
    assert_eq!(f.store.runtimes(&other).await.expect("list").len(), 1);
    assert_eq!(
        f.store.runtime(&other, &name("b-host")).await.expect("get"),
        None
    );

    let updated = RuntimeState {
        name: name("c-host"),
        remote_id: remote("new-remote"),
        ..a.clone()
    };
    f.store
        .update_runtime(s, updated.clone())
        .await
        .expect("update");
    assert_eq!(
        f.store.runtime(s, &name("c-host")).await.expect("get"),
        Some(updated)
    );
    f.store.remove_runtime(s, &a.id).await.expect("remove");
    assert_eq!(
        f.store.runtime(s, &name("c-host")).await.expect("get"),
        None
    );
}

#[tokio::test]
async fn ac8_agent_crud() {
    let f = fixture().await;
    let s = &f.scope;
    let rt = f
        .store
        .insert_runtime(s, new_runtime("host"))
        .await
        .expect("rt");
    let agent = f
        .store
        .insert_agent(s, new_agent("dev", &rt.id))
        .await
        .expect("agent");
    assert_uuid_v7(&agent.id);
    assert_eq!(
        f.store.agent(s, &name("dev")).await.expect("get"),
        Some(agent.clone())
    );
    let again = f.store.insert_agent(s, new_agent("dev", &rt.id)).await;
    assert!(matches!(again, Err(StateError::AlreadyExists { .. })));
    f.store
        .insert_agent(s, new_agent("arch", &rt.id))
        .await
        .expect("arch");
    let listed = f.store.agents(s).await.expect("list");
    assert_eq!(listed[0].name.as_str(), "arch");
    assert_eq!(listed.len(), 2);

    let mut changed = agent.clone();
    changed.role = Some(Role::Ciso);
    changed.provider = Provider::Codex;
    changed.remote_id = remote("other");
    f.store
        .update_agent(s, changed.clone())
        .await
        .expect("update");
    assert_eq!(
        f.store.agent(s, &name("dev")).await.expect("get"),
        Some(changed)
    );
    f.store.remove_agent(s, &agent.id).await.expect("remove");
    assert_eq!(f.store.agent(s, &name("dev")).await.expect("get"), None);
    assert_eq!(
        f.store
            .agent(&scope("ws-two"), &name("arch"))
            .await
            .expect("get"),
        None
    );
}

#[tokio::test]
async fn ac8_project_crud_and_ac9_team_order() {
    let f = fixture().await;
    let s = &f.scope;
    let rt = f
        .store
        .insert_runtime(s, new_runtime("host"))
        .await
        .expect("rt");
    let a1 = f
        .store
        .insert_agent(s, new_agent("one", &rt.id))
        .await
        .expect("a1");
    let a2 = f
        .store
        .insert_agent(s, new_agent("two", &rt.id))
        .await
        .expect("a2");
    let team = vec![a2.id.clone(), a1.id.clone()];
    let project = f
        .store
        .insert_project(s, new_project("site", team.clone()))
        .await
        .expect("project");
    assert_uuid_v7(&project.id);
    let got = f
        .store
        .project(s, &name("site"))
        .await
        .expect("get")
        .expect("some");
    assert_eq!(got.team, team, "team order is preserved");
    let again = f.store.insert_project(s, new_project("site", vec![])).await;
    assert!(matches!(again, Err(StateError::AlreadyExists { .. })));
    assert_eq!(f.store.projects(s).await.expect("list").len(), 1);
    assert_eq!(
        f.store
            .projects(&scope("ws-two"))
            .await
            .expect("list")
            .len(),
        0
    );

    let mut changed = got.clone();
    changed.team = vec![a1.id.clone()];
    changed.home_repo = "https://example.com/r".into();
    f.store
        .update_project(s, changed.clone())
        .await
        .expect("update");
    assert_eq!(
        f.store.project(s, &name("site")).await.expect("get"),
        Some(changed)
    );

    // An agent in a team cannot be removed; removing the project frees it and keeps the agents.
    let in_use = f.store.remove_agent(s, &a1.id).await;
    assert!(matches!(
        in_use,
        Err(StateError::InUse {
            kind: EntityKind::Agent,
            ..
        })
    ));
    f.store
        .remove_project(s, &project.id)
        .await
        .expect("remove");
    assert_eq!(f.store.project(s, &name("site")).await.expect("get"), None);
    assert_eq!(f.store.agents(s).await.expect("agents").len(), 2);
    f.store.remove_agent(s, &a1.id).await.expect("now free");
}

#[tokio::test]
async fn ac9_references_are_checked() {
    let f = fixture().await;
    let s = &f.scope;
    let other = scope("ws-two");
    let rt = f
        .store
        .insert_runtime(s, new_runtime("host"))
        .await
        .expect("rt");
    let foreign = f
        .store
        .insert_runtime(&other, new_runtime("host"))
        .await
        .expect("rt2");
    let unknown = FogonId::parse("018f3b7e-0000-7000-8000-0123456789ab").expect("id");

    for runtime in [&unknown, &foreign.id] {
        let result = f.store.insert_agent(s, new_agent("dev", runtime)).await;
        assert!(matches!(
            result,
            Err(StateError::NotFound {
                kind: EntityKind::Runtime,
                ..
            })
        ));
    }
    let agent = f
        .store
        .insert_agent(s, new_agent("dev", &rt.id))
        .await
        .expect("agent");
    let in_use = f.store.remove_runtime(s, &rt.id).await;
    assert!(matches!(
        in_use,
        Err(StateError::InUse {
            kind: EntityKind::Runtime,
            ..
        })
    ));

    let missing = f
        .store
        .insert_project(s, new_project("p", vec![unknown]))
        .await;
    assert!(matches!(
        missing,
        Err(StateError::NotFound {
            kind: EntityKind::Agent,
            ..
        })
    ));
    let twice = f
        .store
        .insert_project(
            s,
            new_project("p", vec![agent.id.clone(), agent.id.clone()]),
        )
        .await;
    assert!(matches!(twice, Err(StateError::Invalid(_))));
    assert_eq!(
        f.store.project(s, &name("p")).await.expect("get"),
        None,
        "rolled back"
    );
}

#[tokio::test]
async fn ac10_unknown_ids_and_renames() {
    let f = fixture().await;
    let s = &f.scope;
    let a = f
        .store
        .insert_runtime(s, new_runtime("one"))
        .await
        .expect("a");
    f.store
        .insert_runtime(s, new_runtime("two"))
        .await
        .expect("b");
    let unknown = FogonId::parse("018f3b7e-0000-7000-8000-0123456789ab").expect("id");

    let ghost = RuntimeState {
        id: unknown.clone(),
        ..a.clone()
    };
    assert!(matches!(
        f.store.update_runtime(s, ghost).await,
        Err(StateError::NotFound { .. })
    ));
    assert!(matches!(
        f.store.remove_runtime(s, &unknown).await,
        Err(StateError::NotFound { .. })
    ));
    assert!(matches!(
        f.store.remove_runtime(&scope("ws-two"), &a.id).await,
        Err(StateError::NotFound { .. })
    ));
    let rename = RuntimeState {
        name: name("two"),
        ..a.clone()
    };
    assert!(matches!(
        f.store.update_runtime(s, rename).await,
        Err(StateError::AlreadyExists { .. })
    ));
    // Keeping the same name is not a conflict with itself.
    f.store.update_runtime(s, a).await.expect("same name");
    for result in [
        f.store.remove_agent(s, &unknown).await,
        f.store.remove_project(s, &unknown).await,
    ] {
        assert!(matches!(result, Err(StateError::NotFound { .. })));
    }
}

fn change(action: ChangeAction, n: &str, fogon_id: Option<FogonId>) -> SyncChange {
    SyncChange {
        action,
        kind: EntityKind::Agent,
        subject: n.to_owned(),
        fogon_id,
        remote_id: Some(remote(&format!("ag-{n}"))),
    }
}

async fn project_row(f: &Fixture, scope: &StateScope, n: &str) -> FogonId {
    f.store
        .insert_project(scope, new_project(n, vec![]))
        .await
        .expect("project")
        .id
}

#[tokio::test]
#[allow(clippy::too_many_lines)] // one scenario through every method of the port
async fn ac22_workflows_follow_the_port_rules() {
    let f = fixture().await;
    let s = &f.scope;
    let other = scope("ws-two");
    let project = project_row(&f, s, "fogon").await;
    let foreign = project_row(&f, &other, "fogon").await;

    let workflow = f
        .store
        .insert_workflow(
            s,
            NewWorkflow {
                project: project.clone(),
                remote_id: remote("wf-1"),
            },
        )
        .await
        .expect("insert");
    assert_uuid_v7(&workflow.id);
    assert_eq!(
        f.store.workflow(s, &project).await.expect("read"),
        Some(workflow.clone())
    );
    assert_eq!(
        f.store.workflows(s).await.expect("list"),
        vec![workflow.clone()]
    );

    // One workflow per project.
    let again = f
        .store
        .insert_workflow(
            s,
            NewWorkflow {
                project: project.clone(),
                remote_id: remote("wf-2"),
            },
        )
        .await;
    assert!(matches!(
        again,
        Err(StateError::AlreadyExists {
            kind: EntityKind::Workflow,
            ..
        })
    ));
    // A project of another scope is not found.
    let foreign_insert = f
        .store
        .insert_workflow(
            s,
            NewWorkflow {
                project: foreign.clone(),
                remote_id: remote("wf-3"),
            },
        )
        .await;
    assert!(matches!(
        foreign_insert,
        Err(StateError::NotFound {
            kind: EntityKind::Project,
            ..
        })
    ));
    // Scope isolation.
    assert_eq!(f.store.workflows(&other).await.expect("list"), []);
    assert_eq!(
        f.store.workflow(&other, &project).await.expect("read"),
        None
    );

    // Replace the remote ID; wrong scope and unknown IDs are NotFound.
    let moved = WorkflowState {
        remote_id: remote("wf-9"),
        ..workflow.clone()
    };
    f.store
        .update_workflow(s, moved.clone())
        .await
        .expect("update");
    assert_eq!(
        f.store.workflows(s).await.expect("list"),
        vec![moved.clone()]
    );
    assert!(matches!(
        f.store.update_workflow(&other, moved.clone()).await,
        Err(StateError::NotFound { .. })
    ));
    assert!(matches!(
        f.store.remove_workflow(&other, &moved.id).await,
        Err(StateError::NotFound { .. })
    ));
    f.store.remove_workflow(s, &moved.id).await.expect("remove");
    assert!(matches!(
        f.store.remove_workflow(s, &moved.id).await,
        Err(StateError::NotFound { .. })
    ));
}

#[tokio::test]
async fn ac22_removing_a_project_removes_its_workflow_row() {
    let f = fixture().await;
    let s = &f.scope;
    let project = project_row(&f, s, "fogon").await;
    f.store
        .insert_workflow(
            s,
            NewWorkflow {
                project: project.clone(),
                remote_id: remote("wf-1"),
            },
        )
        .await
        .expect("insert");
    f.store.remove_project(s, &project).await.expect("remove");
    assert_eq!(f.store.workflows(s).await.expect("list"), []);
}

#[tokio::test]
async fn ac22_registry_repos_follow_the_port_rules() {
    let f = fixture().await;
    let s = &f.scope;
    let other = scope("ws-two");
    let repo = |url: &str| NewRegistryRepo {
        url: url.into(),
        added_at: Timestamp(1_796_083_200_000),
    };
    let b = f
        .store
        .insert_registry_repo(s, repo("https://github.com/fogondev/b"))
        .await
        .expect("insert");
    f.store
        .insert_registry_repo(s, repo("https://github.com/fogondev/a"))
        .await
        .expect("insert");
    assert_uuid_v7(&b.id);
    let urls: Vec<String> = f
        .store
        .registry_repos(s)
        .await
        .expect("list")
        .into_iter()
        .map(|r| r.url)
        .collect();
    assert_eq!(
        urls,
        [
            "https://github.com/fogondev/a",
            "https://github.com/fogondev/b"
        ]
    );
    assert_eq!(b.added_at, Timestamp(1_796_083_200_000));
    assert!(matches!(
        f.store
            .insert_registry_repo(s, repo("https://github.com/fogondev/a"))
            .await,
        Err(StateError::AlreadyExists {
            kind: EntityKind::Repo,
            ..
        })
    ));
    // The same URL in another scope is fine; scopes do not see each other.
    f.store
        .insert_registry_repo(&other, repo("https://github.com/fogondev/a"))
        .await
        .expect("other scope");
    assert_eq!(f.store.registry_repos(&other).await.expect("list").len(), 1);
    assert!(matches!(
        f.store.remove_registry_repo(&other, &b.id).await,
        Err(StateError::NotFound { .. })
    ));
    f.store
        .remove_registry_repo(s, &b.id)
        .await
        .expect("remove");
    assert_eq!(f.store.registry_repos(s).await.expect("list").len(), 1);
    assert!(matches!(
        f.store.remove_registry_repo(s, &b.id).await,
        Err(StateError::NotFound { .. })
    ));
}

#[tokio::test]
async fn sync_changes_hold_a_subject_and_the_new_actions_and_kinds() {
    let f = fixture().await;
    let s = &f.scope;
    let subjects = [
        (ChangeAction::Created, EntityKind::Status, "spec_ready"),
        (
            ChangeAction::Created,
            EntityKind::Repo,
            "https://github.com/fogondev/a",
        ),
        (ChangeAction::Adopted, EntityKind::Agent, "architect"),
        (ChangeAction::Forgotten, EntityKind::Workflow, "fogon"),
    ];
    let changes: Vec<SyncChange> = subjects
        .iter()
        .map(|(action, kind, subject)| SyncChange {
            action: *action,
            kind: *kind,
            subject: (*subject).to_owned(),
            fogon_id: None,
            remote_id: None,
        })
        .collect();
    let recorded = f
        .store
        .record_sync_run(run(s, 10, changes.clone()))
        .await
        .expect("record");
    assert_eq!(recorded.changes, changes);
    assert_eq!(
        f.store.sync_runs(s, 5).await.expect("runs")[0].changes,
        changes
    );
    for bad in ["", "a\nb", &"x".repeat(2049)] {
        let bad_change = SyncChange {
            subject: bad.to_owned(),
            ..changes[0].clone()
        };
        assert!(matches!(
            f.store.record_sync_run(run(s, 11, vec![bad_change])).await,
            Err(StateError::Invalid(_))
        ));
    }
    assert_eq!(f.store.sync_runs(s, 5).await.expect("runs").len(), 1);
    let long = "x".repeat(2048);
    let ok = SyncChange {
        subject: long,
        ..changes[0].clone()
    };
    f.store
        .record_sync_run(run(s, 12, vec![ok]))
        .await
        .expect("2048 is fine");
}

fn run(scope: &StateScope, started: i64, changes: Vec<SyncChange>) -> NewSyncRun {
    NewSyncRun {
        scope: scope.clone(),
        started_at: Timestamp(started),
        finished_at: Timestamp(started + 5),
        outcome: SyncOutcome::Partial,
        changes,
    }
}

#[tokio::test]
async fn ac11_sync_runs_are_recorded_and_listed() {
    let f = fixture().await;
    let s = &f.scope;
    let id = FogonId::parse("018f3b7e-0000-7000-8000-0123456789ab").expect("id");
    let changes = vec![
        change(ChangeAction::Created, "new", Some(id.clone())),
        change(ChangeAction::Updated, "kept", Some(id)),
        SyncChange {
            remote_id: None,
            ..change(ChangeAction::Deleted, "gone", None)
        },
    ];
    let first = f
        .store
        .record_sync_run(run(s, 100, changes.clone()))
        .await
        .expect("run");
    assert_uuid_v7(&first.id);
    f.store
        .record_sync_run(run(s, 300, vec![]))
        .await
        .expect("run");
    f.store
        .record_sync_run(run(s, 200, vec![]))
        .await
        .expect("run");
    f.store
        .record_sync_run(run(&scope("ws-two"), 400, vec![]))
        .await
        .expect("run");

    let runs = f.store.sync_runs(s, 10).await.expect("list");
    let starts: Vec<_> = runs.iter().map(|r| r.started_at.0).collect();
    assert_eq!(
        starts,
        [300, 200, 100],
        "most recent first, other scope excluded"
    );
    assert_eq!(runs[2], first);
    assert_eq!(runs[2].changes, changes);
    assert_eq!(runs[2].finished_at, Timestamp(105));
    assert_eq!(runs[2].outcome, SyncOutcome::Partial);
    assert_eq!(f.store.sync_runs(s, 2).await.expect("limit").len(), 2);
}

#[tokio::test]
async fn ac13_an_invalid_stored_row_is_corrupt_not_a_panic() {
    let f = fixture().await;
    let s = &f.scope;
    let rt = f
        .store
        .insert_runtime(s, new_runtime("host"))
        .await
        .expect("rt");
    f.store
        .insert_agent(s, new_agent("dev", &rt.id))
        .await
        .expect("agent");
    let mut conn = raw(&f.path).await;
    sqlx::query("UPDATE agents SET role = 'wizard'")
        .execute(&mut conn)
        .await
        .expect("update");
    assert!(matches!(
        f.store.agents(s).await,
        Err(StateError::Corrupt(_))
    ));
    sqlx::query("UPDATE agents SET role = 'developer', name = 'Bad Name'")
        .execute(&mut conn)
        .await
        .expect("update");
    assert!(matches!(
        f.store.agents(s).await,
        Err(StateError::Corrupt(_))
    ));
    sqlx::query("UPDATE runtimes SET kind = 'moon'")
        .execute(&mut conn)
        .await
        .expect("update");
    assert!(matches!(
        f.store.runtimes(s).await,
        Err(StateError::Corrupt(_))
    ));
    sqlx::query("DELETE FROM agents")
        .execute(&mut conn)
        .await
        .expect("delete");
    sqlx::query("UPDATE runtimes SET kind = 'host', id = 'not-a-uuid'")
        .execute(&mut conn)
        .await
        .expect("update");
    assert!(matches!(
        f.store.runtimes(s).await,
        Err(StateError::Corrupt(_))
    ));
}

#[tokio::test]
async fn ac13_a_corrupt_sync_run_is_corrupt() {
    let f = fixture().await;
    let s = &f.scope;
    f.store
        .record_sync_run(run(s, 1, vec![change(ChangeAction::Created, "x", None)]))
        .await
        .expect("run");
    let mut conn = raw(&f.path).await;
    sqlx::query("UPDATE sync_changes SET action = 'exploded'")
        .execute(&mut conn)
        .await
        .expect("update");
    assert!(matches!(
        f.store.sync_runs(s, 5).await,
        Err(StateError::Corrupt(_))
    ));
    sqlx::query("UPDATE sync_changes SET action = 'created'; UPDATE sync_runs SET outcome = 'meh'")
        .execute(&mut conn)
        .await
        .expect("update");
    assert!(matches!(
        f.store.sync_runs(s, 5).await,
        Err(StateError::Corrupt(_))
    ));
}

#[tokio::test]
async fn ac15_no_table_uses_the_rowid_as_its_key() {
    let f = fixture().await;
    let mut conn = raw(&f.path).await;
    let tables = sqlx::query(
        "SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%'",
    )
    .fetch_all(&mut conn)
    .await
    .expect("tables");
    assert!(tables.len() >= 7);
    for table in tables {
        let table: String = table.get(0);
        let info = sqlx::query("SELECT name, type, pk FROM pragma_table_info(?)")
            .bind(&table)
            .fetch_all(&mut conn)
            .await
            .expect("info");
        let keys: Vec<_> = info.iter().filter(|r| r.get::<i64, _>(2) > 0).collect();
        assert!(!keys.is_empty(), "{table} has a declared primary key");
        if keys.len() == 1 {
            assert_ne!(
                keys[0].get::<String, _>(1).to_uppercase(),
                "INTEGER",
                "{table}"
            );
        }
    }
    let autoincrement =
        sqlx::query("SELECT name FROM sqlite_master WHERE sql LIKE '%AUTOINCREMENT%'")
            .fetch_all(&mut conn)
            .await
            .expect("master");
    assert!(autoincrement.is_empty());
}
