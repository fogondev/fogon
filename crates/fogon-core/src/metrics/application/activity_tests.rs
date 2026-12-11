//! `activity_page` through its ports, with fakes.

use std::str::FromStr;
use std::sync::Mutex;

use async_trait::async_trait;

use super::{ActivityContext, ActivityFilter, MetricsStore, activity_page};
use crate::factory::application::test_support::FakeState;
use crate::factory::application::{StateError, StateStore};
use crate::factory::domain::{
    NewAgent, NewProject, NewRuntime, Provider, RemoteId, Role, RuntimeKind, StateScope, Timestamp,
};
use crate::metrics::domain::{
    ActivityIssue, ActivityQuery, ActivityRecord, ActivityStatus, BoardIssue, BoardRun,
    ChangeActor, IssueBatch, IssueCursor, IssueKey, IssueTimeline, Recipe, RunStatus, RunTokens,
    StatusKey, StoreOutcome, StoredComment, StoredRecipe, StoredRun,
};
use crate::shared::domain::Name;

fn remote(text: &str) -> RemoteId {
    RemoteId::new(text).expect("remote id")
}

/// Answers every activity read with `records` and keeps the queries it was asked.
struct Canned {
    records: Vec<ActivityRecord>,
    asked: Mutex<Vec<ActivityQuery>>,
}

#[async_trait]
impl MetricsStore for Canned {
    async fn runs_without_recipe(
        &self,
        _: &StateScope,
        _: Timestamp,
    ) -> Result<Vec<RemoteId>, StateError> {
        Ok(vec![])
    }

    async fn store_recipes(
        &self,
        _: &StateScope,
        _: &[(RemoteId, Recipe)],
    ) -> Result<u64, StateError> {
        Ok(0)
    }

    async fn recipes_between(
        &self,
        _: &StateScope,
        _: Timestamp,
        _: Timestamp,
    ) -> Result<Vec<StoredRecipe>, StateError> {
        Ok(vec![])
    }

    async fn activity(
        &self,
        _: &StateScope,
        query: &ActivityQuery,
    ) -> Result<Vec<ActivityRecord>, StateError> {
        self.asked.lock().expect("lock").push(query.clone());
        Ok(self.records.clone())
    }

    async fn issue_cursors(&self, _: &StateScope) -> Result<Vec<IssueCursor>, StateError> {
        Ok(vec![])
    }

    async fn store_issue(&self, _: &StateScope, _: IssueBatch) -> Result<StoreOutcome, StateError> {
        Ok(StoreOutcome::default())
    }

    async fn assign_role(&self, _: &StateScope, _: &RemoteId, _: Role) -> Result<u64, StateError> {
        Ok(0)
    }

    async fn change_actors(&self, _: &StateScope) -> Result<Vec<ChangeActor>, StateError> {
        Ok(vec![])
    }

    async fn comments_between(
        &self,
        _: &StateScope,
        _: Timestamp,
        _: Timestamp,
    ) -> Result<Vec<StoredComment>, StateError> {
        Ok(vec![])
    }

    async fn runs_between(
        &self,
        _: &StateScope,
        _: Timestamp,
        _: Timestamp,
    ) -> Result<Vec<StoredRun>, StateError> {
        Ok(vec![])
    }

    async fn message_runs(
        &self,
        _: &StateScope,
        _: &RemoteId,
    ) -> Result<std::collections::HashSet<RemoteId>, StateError> {
        Ok(std::collections::HashSet::new())
    }

    async fn run_messages_between(
        &self,
        _: &StateScope,
        _: Timestamp,
        _: Timestamp,
    ) -> Result<Vec<crate::metrics::domain::StoredRunMessages>, StateError> {
        Ok(vec![])
    }

    async fn timelines(&self, _: &StateScope) -> Result<Vec<IssueTimeline>, StateError> {
        Ok(vec![])
    }

    async fn board(&self, _: &StateScope, _: Timestamp) -> Result<Vec<BoardIssue>, StateError> {
        Ok(vec![])
    }

    async fn board_timelines(
        &self,
        _: &StateScope,
        _: Timestamp,
    ) -> Result<Vec<IssueTimeline>, StateError> {
        Ok(vec![])
    }
}

fn record(n: i64, status: &str, issue_status: &str, role: Option<Role>) -> ActivityRecord {
    ActivityRecord {
        row_id: format!("01a253e9-f3b4-7042-a50c-6c74af0994f{n}"),
        latest_of_issue: true,
        run: BoardRun {
            id: remote(&format!("run-{n}")),
            role,
            tokens: RunTokens::default(),
            agent: role.map(|_| remote("agent-dev")),
            status: RunStatus::new(status).expect("status"),
            created_at: Timestamp(1_000 - n),
            started_at: Some(Timestamp(1_000)),
            completed_at: Some(Timestamp(4_000)),
        },
        issue: ActivityIssue {
            key: IssueKey::new("FOGO-9").expect("key"),
            title: None,
            status: StatusKey::new(issue_status).expect("status"),
            project: remote("project"),
        },
    }
}

async fn world() -> (FakeState, StateScope) {
    let state = FakeState::default();
    let scope = StateScope::new("multica:test/acme").expect("scope");
    let runtime = state
        .insert_runtime(
            &scope,
            NewRuntime {
                name: Name::from_str("host").expect("name"),
                kind: RuntimeKind::Host,
                remote_id: remote("rt"),
            },
        )
        .await
        .expect("runtime");
    state
        .insert_agent(
            &scope,
            NewAgent {
                name: Name::from_str("dev").expect("name"),
                role: Some(Role::Developer),
                project: None,
                provider: Provider::ClaudeCode,
                runtime: runtime.id,
                remote_id: remote("agent-dev"),
            },
        )
        .await
        .expect("agent");
    state
        .insert_project(
            &scope,
            NewProject {
                name: Name::from_str("fogon").expect("name"),
                home_repo: "https://github.com/o/r".into(),
                team: vec![],
                remote_id: remote("project"),
            },
        )
        .await
        .expect("project");
    (state, scope)
}

fn filter(agent: Option<&str>, limit: usize) -> ActivityFilter {
    ActivityFilter {
        agent: agent.map(|name| Name::from_str(name).expect("name")),
        issue: None,
        status: None,
        since: None,
        until: None,
        after: None,
        limit,
    }
}

#[tokio::test]
async fn a_page_names_the_agent_and_project_and_derives_the_rest() {
    let (state, scope) = world().await;
    let store = Canned {
        records: vec![
            record(1, "completed", "ready_for_human", Some(Role::Developer)),
            record(2, "running", "in_dev", None),
        ],
        asked: Mutex::new(vec![]),
    };
    let ctx = ActivityContext {
        state: &state,
        store: &store,
        scope: &scope,
        now: Timestamp(9_000),
    };
    let page = activity_page(&ctx, &filter(Some("dev"), 10))
        .await
        .expect("page");
    assert_eq!(page.next_cursor, None);
    let [first, second] = page.runs.as_slice() else {
        panic!("two runs");
    };
    assert_eq!(first.description, "developer on FOGO-9");
    assert_eq!(first.status, ActivityStatus::WaitingOnYou);
    assert_eq!(first.duration_seconds, Some(3));
    assert_eq!(
        (first.issue.project.as_str(), first.run.agent.as_deref()),
        ("fogon", Some("dev"))
    );
    assert_eq!(second.description, "unmapped on FOGO-9");
    assert_eq!(second.status, ActivityStatus::Running);
    assert_eq!(second.duration_seconds, Some(8));
    let asked = store.asked.lock().expect("lock");
    assert_eq!(asked[0].agents, Some(vec![remote("agent-dev")]));
    assert_eq!(asked[0].projects, vec![remote("project")]);
    assert_eq!(asked[0].limit, 10);
}

#[tokio::test]
async fn the_extra_record_only_makes_a_cursor_to_the_last_run_served() {
    let (state, scope) = world().await;
    let store = Canned {
        records: (1..=3)
            .map(|n| record(n, "completed", "in_dev", None))
            .collect(),
        asked: Mutex::new(vec![]),
    };
    let ctx = ActivityContext {
        state: &state,
        store: &store,
        scope: &scope,
        now: Timestamp(0),
    };
    let page = activity_page(&ctx, &filter(None, 2)).await.expect("page");
    assert_eq!(page.runs.len(), 2);
    let cursor = page.next_cursor.expect("a next page");
    assert_eq!(cursor.created_at(), 998);
    assert_eq!(cursor.id(), "01a253e9-f3b4-7042-a50c-6c74af0994f2");
}

#[tokio::test]
async fn an_agent_outside_this_factory_gives_an_empty_page_without_reading() {
    let (state, scope) = world().await;
    let store = Canned {
        records: vec![record(1, "completed", "in_dev", None)],
        asked: Mutex::new(vec![]),
    };
    let ctx = ActivityContext {
        state: &state,
        store: &store,
        scope: &scope,
        now: Timestamp(0),
    };
    let page = activity_page(&ctx, &filter(Some("nobody"), 5))
        .await
        .expect("page");
    assert!(page.runs.is_empty() && page.next_cursor.is_none());
    assert!(store.asked.lock().expect("lock").is_empty());
}
