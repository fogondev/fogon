//! `collect_usage` and `usage_total` through their ports, with fakes.

use std::collections::HashMap;
use std::str::FromStr;
use std::sync::Mutex;

use async_trait::async_trait;

use super::RecipeSource;
use super::{
    BoardContext, CollectContext, Collected, MetricsError, MetricsStore, UsageSource,
    collect_usage, service_board, usage_total,
};
use crate::factory::application::test_support::FakeState;
use crate::factory::application::{Clock, OrchestratorError, StateError, StateStore};
use crate::factory::domain::{
    NewAgent, NewProject, NewRuntime, Provider, RemoteId, Role, RuntimeKind, StateScope, Timestamp,
};
use crate::metrics::domain::{
    ActivityQuery, ActivityRecord, Actor, ActorKind, BoardIssue, BoardRun, ChangeActor, IssueBatch,
    IssueCursor, IssueKey, IssueTimeline, IssueTitle, MessageShape, ModelId, ProviderName, Recipe,
    RemoteComment, RemoteIssue, RemoteRun, RunMessages, RunStatus, RunTokens, StatusChange,
    StatusKey, StoreOutcome, StoredComment, StoredRecipe, StoredRun, StoredRunMessages, Timeline,
    TokenCounts, UsageLine,
};
use crate::shared::domain::Name;

fn remote(text: &str) -> RemoteId {
    RemoteId::new(text).expect("remote id")
}

fn issue(id: &str, key: &str, updated: i64) -> RemoteIssue {
    RemoteIssue {
        id: remote(id),
        key: IssueKey::new(key).expect("key"),
        status: StatusKey::new("in_dev").expect("status"),
        updated_at: Timestamp(updated),
        last_activity_at: Timestamp(updated),
        title: None,
        created_at: None,
    }
}

fn run(
    id: &str,
    issue: &str,
    (agent, status): (Option<&str>, &str),
    started: i64,
    input: u64,
) -> RemoteRun {
    RemoteRun {
        id: remote(id),
        issue: remote(issue),
        agent: agent.map(remote),
        status: RunStatus::new(status).expect("status"),
        created_at: Timestamp(started),
        started_at: Some(Timestamp(started)),
        completed_at: None,
        usage: vec![UsageLine {
            provider: ProviderName::new("claude").expect("provider"),
            model: ModelId::new("claude-sonnet-5-5").expect("model"),
            tokens: TokenCounts {
                input,
                output: 1,
                cache_read: 2,
                cache_write: 3,
            },
        }],
    }
}

#[derive(Default)]
struct FakeSource {
    issues: Mutex<HashMap<String, Vec<RemoteIssue>>>,
    runs: Mutex<HashMap<String, Vec<RemoteRun>>>,
    gone: Mutex<Vec<String>>,
    broken: Mutex<Option<OrchestratorError>>,
    run_requests: Mutex<Vec<String>>,
    timelines: Mutex<HashMap<String, Timeline>>,
    comments: Mutex<HashMap<String, Vec<RemoteComment>>>,
    /// What a run's messages hold; a run with no entry reads as readable and empty.
    messages: Mutex<HashMap<String, RunMessages>>,
    message_requests: Mutex<Vec<String>>,
}

#[async_trait]
impl UsageSource for FakeSource {
    async fn run_message_stats(&self, run: &RemoteId) -> Result<RunMessages, OrchestratorError> {
        self.message_requests.lock().unwrap().push(run.to_string());
        Ok(self
            .messages
            .lock()
            .unwrap()
            .get(run.as_str())
            .cloned()
            .unwrap_or_else(|| RunMessages::summarize(run.clone(), [])))
    }

    async fn comments(
        &self,
        issue: &RemoteId,
    ) -> Result<Collected<RemoteComment>, OrchestratorError> {
        let items = self
            .comments
            .lock()
            .unwrap()
            .get(issue.as_str())
            .cloned()
            .unwrap_or_default();
        Ok(Collected {
            items,
            skipped: vec![],
        })
    }

    async fn status_changes(&self, issue: &RemoteId) -> Result<Timeline, OrchestratorError> {
        if self.gone.lock().unwrap().contains(&issue.to_string()) {
            return Err(OrchestratorError::NotFound);
        }
        Ok(self
            .timelines
            .lock()
            .unwrap()
            .get(issue.as_str())
            .cloned()
            .unwrap_or_default())
    }

    async fn issues(
        &self,
        project: &RemoteId,
    ) -> Result<Collected<RemoteIssue>, OrchestratorError> {
        let items = self
            .issues
            .lock()
            .unwrap()
            .get(project.as_str())
            .cloned()
            .unwrap_or_default();
        Ok(Collected {
            items,
            skipped: vec![],
        })
    }

    async fn runs(&self, issue: &RemoteId) -> Result<Collected<RemoteRun>, OrchestratorError> {
        self.run_requests.lock().unwrap().push(issue.to_string());
        if let Some(error) = self.broken.lock().unwrap().clone() {
            return Err(error);
        }
        if self.gone.lock().unwrap().contains(&issue.to_string()) {
            return Err(OrchestratorError::NotFound);
        }
        let items = self
            .runs
            .lock()
            .unwrap()
            .get(issue.as_str())
            .cloned()
            .unwrap_or_default();
        Ok(Collected {
            items,
            skipped: vec![],
        })
    }
}

/// Keeps what `store_issue` was given, like the real store: runs by ID, replaced as a whole.
#[derive(Default)]
struct FakeMetrics {
    issues: Mutex<HashMap<String, (IssueBatch, Vec<StoredRun>)>>,
    messages: Mutex<HashMap<String, RunMessages>>,
    recipes: Mutex<HashMap<String, Recipe>>,
}

/// The recipe files of the host: a recipe per run, and how many times each run was looked up.
#[derive(Default)]
struct FakeRecipes {
    files: Mutex<HashMap<String, Recipe>>,
    lookups: Mutex<Vec<String>>,
}

impl RecipeSource for FakeRecipes {
    fn recipe(&self, run: &RemoteId) -> Option<Recipe> {
        self.lookups.lock().unwrap().push(run.to_string());
        self.files.lock().unwrap().get(run.as_str()).cloned()
    }
}

#[async_trait]
impl MetricsStore for FakeMetrics {
    async fn runs_without_recipe(
        &self,
        _: &StateScope,
        created_since: Timestamp,
    ) -> Result<Vec<RemoteId>, StateError> {
        let recipes = self.recipes.lock().unwrap();
        let mut ids: Vec<RemoteId> = self
            .issues
            .lock()
            .unwrap()
            .values()
            .flat_map(|(_, runs)| runs.clone())
            .filter(|s| {
                s.run.created_at >= created_since && !recipes.contains_key(s.run.id.as_str())
            })
            .map(|s| s.run.id)
            .collect();
        ids.sort_by(|a, b| a.as_str().cmp(b.as_str()));
        Ok(ids)
    }

    async fn store_recipes(
        &self,
        _: &StateScope,
        found: &[(RemoteId, Recipe)],
    ) -> Result<u64, StateError> {
        let mut recipes = self.recipes.lock().unwrap();
        let mut filled = 0;
        for (run, recipe) in found {
            if !recipes.contains_key(run.as_str()) {
                recipes.insert(run.to_string(), recipe.clone());
                filled += 1;
            }
        }
        Ok(filled)
    }

    async fn recipes_between(
        &self,
        _: &StateScope,
        since: Timestamp,
        until: Timestamp,
    ) -> Result<Vec<StoredRecipe>, StateError> {
        let recipes = self.recipes.lock().unwrap();
        Ok(self
            .issues
            .lock()
            .unwrap()
            .values()
            .flat_map(|(_, runs)| runs.clone())
            .filter_map(|s| {
                let at = s.run.started_at.unwrap_or(s.run.created_at);
                let recipe = recipes.get(s.run.id.as_str())?;
                (since <= at && at < until).then(|| StoredRecipe {
                    run: s.run.id.clone(),
                    role_recipe: recipe.role_recipe(),
                    brigade_recipe: recipe.brigade_recipe(),
                    recipe: recipe.clone(),
                })
            })
            .collect())
    }

    async fn message_runs(
        &self,
        _: &StateScope,
        issue: &RemoteId,
    ) -> Result<std::collections::HashSet<RemoteId>, StateError> {
        let issues = self.issues.lock().unwrap();
        let runs = issues
            .get(issue.as_str())
            .map_or_default(|(_, runs)| runs.clone());
        let messages = self.messages.lock().unwrap();
        Ok(runs
            .iter()
            .filter(|r| messages.contains_key(r.run.id.as_str()))
            .map(|r| r.run.id.clone())
            .collect())
    }

    async fn run_messages_between(
        &self,
        _: &StateScope,
        since: Timestamp,
        until: Timestamp,
    ) -> Result<Vec<StoredRunMessages>, StateError> {
        let messages = self.messages.lock().unwrap();
        Ok(self
            .issues
            .lock()
            .unwrap()
            .values()
            .flat_map(|(_, runs)| runs.clone())
            .filter_map(|s| {
                let at = s.run.started_at.unwrap_or(s.run.created_at);
                let found = messages.get(s.run.id.as_str())?;
                (found.readable && since <= at && at < until).then(|| StoredRunMessages {
                    issue_key: s.issue_key.clone(),
                    role: s.role,
                    at,
                    messages: found.clone(),
                })
            })
            .collect())
    }

    async fn timelines(&self, _: &StateScope) -> Result<Vec<IssueTimeline>, StateError> {
        Ok(self
            .issues
            .lock()
            .unwrap()
            .values()
            .map(|(batch, _)| IssueTimeline {
                issue: batch.issue.id.clone(),
                key: batch.issue.key.clone(),
                truncated: batch.timeline_truncated,
                changes: batch.changes.clone(),
            })
            .collect())
    }

    async fn issue_cursors(&self, _: &StateScope) -> Result<Vec<IssueCursor>, StateError> {
        Ok(self
            .issues
            .lock()
            .unwrap()
            .values()
            .map(|(batch, runs)| IssueCursor {
                issue: batch.issue.id.clone(),
                updated_at: batch.issue.updated_at,
                last_activity_at: batch.issue.last_activity_at,
                has_in_flight_run: runs.iter().any(|r| r.run.status.in_flight()),
                has_title: batch.issue.title.is_some(),
                has_conversation: true,
                has_uncollected_messages: runs.iter().any(|r| {
                    !r.run.status.in_flight()
                        && !self
                            .messages
                            .lock()
                            .unwrap()
                            .contains_key(r.run.id.as_str())
                }),
            })
            .collect())
    }

    async fn board_timelines(
        &self,
        scope: &StateScope,
        _: Timestamp,
    ) -> Result<Vec<IssueTimeline>, StateError> {
        self.timelines(scope).await
    }

    async fn activity(
        &self,
        _: &StateScope,
        _: &ActivityQuery,
    ) -> Result<Vec<ActivityRecord>, StateError> {
        Ok(vec![])
    }

    async fn board(&self, _: &StateScope, _: Timestamp) -> Result<Vec<BoardIssue>, StateError> {
        Ok(self
            .issues
            .lock()
            .unwrap()
            .values()
            .map(|(batch, runs)| BoardIssue {
                id: batch.issue.id.clone(),
                key: batch.issue.key.clone(),
                title: batch.issue.title.clone(),
                created_at: batch.issue.created_at,
                status: batch.issue.status.clone(),
                project: batch.project.clone(),
                runs: runs
                    .iter()
                    .map(|s| BoardRun {
                        id: s.run.id.clone(),
                        role: s.role,
                        tokens: RunTokens::default(),
                        agent: s.run.agent.clone(),
                        status: s.run.status.clone(),
                        created_at: s.run.created_at,
                        started_at: s.run.started_at,
                        completed_at: s.run.completed_at,
                    })
                    .collect(),
            })
            .collect())
    }

    async fn store_issue(
        &self,
        _: &StateScope,
        batch: IssueBatch,
    ) -> Result<StoreOutcome, StateError> {
        let mut issues = self.issues.lock().unwrap();
        let old = issues
            .get(batch.issue.id.as_str())
            .map_or_default(|(_, runs)| runs.clone());
        let known: Vec<_> = issues
            .get(batch.issue.id.as_str())
            .map_or_default(|(before, _)| before.changes.iter().map(|c| c.id.clone()).collect());
        let mut outcome = StoreOutcome {
            changes_added: batch
                .changes
                .iter()
                .filter(|c| !known.contains(&c.id))
                .count() as u64,
            ..StoreOutcome::default()
        };
        for stored in &batch.runs {
            match old.iter().find(|o| o.run.id == stored.run.id) {
                None => outcome.runs_added += 1,
                Some(before) if before != stored => outcome.runs_updated += 1,
                Some(_) => {}
            }
        }
        for messages in &batch.run_messages {
            self.messages
                .lock()
                .unwrap()
                .insert(messages.run.to_string(), messages.clone());
        }
        issues.insert(batch.issue.id.to_string(), (batch.clone(), batch.runs));
        Ok(outcome)
    }

    async fn assign_role(
        &self,
        _: &StateScope,
        agent: &RemoteId,
        role: Role,
    ) -> Result<u64, StateError> {
        let mut changed = 0;
        for (_, runs) in self.issues.lock().unwrap().values_mut() {
            for stored in runs
                .iter_mut()
                .filter(|s| s.role.is_none() && s.run.agent.as_ref() == Some(agent))
            {
                stored.role = Some(role);
                changed += 1;
            }
        }
        Ok(changed)
    }

    async fn change_actors(&self, _: &StateScope) -> Result<Vec<ChangeActor>, StateError> {
        Ok(self
            .issues
            .lock()
            .unwrap()
            .values()
            .flat_map(|(batch, _)| batch.conversation.actors.clone())
            .collect())
    }

    async fn comments_between(
        &self,
        _: &StateScope,
        since: Timestamp,
        until: Timestamp,
    ) -> Result<Vec<StoredComment>, StateError> {
        Ok(self
            .issues
            .lock()
            .unwrap()
            .values()
            .flat_map(|(batch, _)| batch.conversation.comments.clone())
            .filter(|c| since <= c.comment.at && c.comment.at < until)
            .collect())
    }

    async fn runs_between(
        &self,
        _: &StateScope,
        since: Timestamp,
        until: Timestamp,
    ) -> Result<Vec<StoredRun>, StateError> {
        Ok(self
            .issues
            .lock()
            .unwrap()
            .values()
            .flat_map(|(_, runs)| runs.clone())
            .filter(|s| {
                let at = s.run.started_at.unwrap_or(s.run.created_at);
                since <= at && at < until
            })
            .collect())
    }
}

struct Fixed;

impl Clock for Fixed {
    fn now(&self) -> Timestamp {
        Timestamp(1_000)
    }
}

struct Fixture {
    state: FakeState,
    source: FakeSource,
    store: FakeMetrics,
    recipes: FakeRecipes,
    scope: StateScope,
}

impl Fixture {
    async fn new(with_project: bool) -> Self {
        let state = FakeState::default();
        let scope = StateScope::new("multica:test/acme").expect("scope");
        let runtime = state
            .insert_runtime(
                &scope,
                NewRuntime {
                    name: Name::from_str("host").unwrap(),
                    kind: RuntimeKind::Host,
                    remote_id: remote("rt"),
                },
            )
            .await
            .unwrap();
        state
            .insert_agent(
                &scope,
                NewAgent {
                    name: Name::from_str("dev").unwrap(),
                    role: Some(Role::Developer),
                    project: None,
                    provider: Provider::ClaudeCode,
                    runtime: runtime.id,
                    remote_id: remote("agent-dev"),
                },
            )
            .await
            .unwrap();
        if with_project {
            state
                .insert_project(
                    &scope,
                    NewProject {
                        name: Name::from_str("fogon").unwrap(),
                        home_repo: "https://github.com/o/r".into(),
                        team: vec![],
                        remote_id: remote("project"),
                    },
                )
                .await
                .unwrap();
        }
        Self {
            state,
            source: FakeSource::default(),
            store: FakeMetrics::default(),
            recipes: FakeRecipes::default(),
            scope,
        }
    }

    fn serve(&self, issues: Vec<RemoteIssue>, runs: Vec<RemoteRun>) {
        self.source
            .issues
            .lock()
            .unwrap()
            .insert("project".into(), issues);
        let mut by_issue: HashMap<String, Vec<RemoteRun>> = HashMap::new();
        for r in runs {
            by_issue.entry(r.issue.to_string()).or_default().push(r);
        }
        *self.source.runs.lock().unwrap() = by_issue;
    }

    async fn collect(&self, full: bool) -> Result<super::CollectSummary, MetricsError> {
        let ctx = CollectContext {
            state: &self.state,
            source: &self.source,
            recipes: &self.recipes,
            store: &self.store,
            scope: &self.scope,
            clock: &Fixed,
        };
        collect_usage(&ctx, full).await
    }

    fn run_requests(&self) -> usize {
        self.source.run_requests.lock().unwrap().len()
    }

    fn stored(&self) -> Vec<StoredRun> {
        let mut all: Vec<_> = self
            .store
            .issues
            .lock()
            .unwrap()
            .values()
            .flat_map(|(_, r)| r.clone())
            .collect();
        all.sort_by(|a, b| a.run.id.as_str().cmp(b.run.id.as_str()));
        all
    }
}

fn two_issues() -> (Vec<RemoteIssue>, Vec<RemoteRun>) {
    (
        vec![issue("i1", "FOGO-1", 10), issue("i2", "FOGO-2", 20)],
        vec![
            run("r1", "i1", (Some("agent-dev"), "completed"), 100, 10),
            run("r2", "i1", (None, "completed"), 200, 20),
            run("r3", "i2", (Some("agent-unknown"), "completed"), 300, 30),
        ],
    )
}

#[tokio::test]
async fn ac1_ac2_runs_are_stored_with_their_usage_and_roles() {
    let f = Fixture::new(true).await;
    let (issues, runs) = two_issues();
    f.serve(issues, runs);
    let summary = f.collect(false).await.expect("collect");
    assert_eq!(
        (
            summary.issues_seen,
            summary.issues_fetched,
            summary.runs_added
        ),
        (2, 2, 3)
    );
    let stored = f.stored();
    assert_eq!(stored.len(), 3);
    assert_eq!(
        stored[0].run.usage[0].tokens,
        TokenCounts {
            input: 10,
            output: 1,
            cache_read: 2,
            cache_write: 3
        }
    );
    assert_eq!(
        stored.iter().map(|s| s.role).collect::<Vec<_>>(),
        [Some(Role::Developer), None, None]
    );
}

#[tokio::test]
async fn ac2_adopting_an_agent_later_fixes_the_role_of_old_runs() {
    let f = Fixture::new(true).await;
    let (issues, runs) = two_issues();
    f.serve(issues, runs);
    f.collect(false).await.expect("collect");
    let runtime = f.state.runtimes(&f.scope).await.unwrap().remove(0);
    f.state
        .insert_agent(
            &f.scope,
            NewAgent {
                name: Name::from_str("arch").unwrap(),
                role: Some(Role::Architect),
                project: None,
                provider: Provider::ClaudeCode,
                runtime: runtime.id,
                remote_id: remote("agent-unknown"),
            },
        )
        .await
        .unwrap();
    f.collect(false).await.expect("collect again");
    assert_eq!(f.stored()[2].role, Some(Role::Architect));
}

#[tokio::test]
async fn ac3_a_project_without_issues_stores_nothing() {
    let f = Fixture::new(true).await;
    f.serve(vec![], vec![]);
    let summary = f.collect(false).await.expect("collect");
    assert_eq!((summary.issues_seen, f.stored().len()), (0, 0));
}

#[tokio::test]
async fn ac4_a_second_collection_fetches_nothing_and_changes_nothing() {
    let f = Fixture::new(true).await;
    let (issues, runs) = two_issues();
    f.serve(issues, runs);
    f.collect(false).await.expect("first");
    let before = (f.stored(), f.run_requests());
    let summary = f.collect(false).await.expect("second");
    assert_eq!((f.stored(), f.run_requests()), before);
    assert_eq!(
        (
            summary.issues_seen,
            summary.issues_fetched,
            summary.runs_added,
            summary.runs_updated
        ),
        (2, 0, 0, 0)
    );
}

#[tokio::test]
async fn ac5_changed_markers_or_an_in_flight_run_fetch_the_issue_again() {
    let f = Fixture::new(true).await;
    f.serve(
        vec![issue("i1", "FOGO-1", 10)],
        vec![run("r1", "i1", (None, "running"), 100, 10)],
    );
    f.collect(false).await.expect("first");
    // The run finished with more usage but the issue did not change: the in-flight run forces the fetch.
    f.serve(
        vec![issue("i1", "FOGO-1", 10)],
        vec![run("r1", "i1", (None, "completed"), 100, 99)],
    );
    let summary = f.collect(false).await.expect("second");
    assert_eq!(
        (
            summary.issues_fetched,
            summary.runs_added,
            summary.runs_updated
        ),
        (1, 0, 1)
    );
    assert_eq!(f.stored()[0].run.usage[0].tokens.input, 99);
    // Terminal now: only a change of the issue's markers fetches it again.
    f.collect(false).await.expect("third");
    assert_eq!(f.run_requests(), 2);
    f.serve(
        vec![issue("i1", "FOGO-1", 11)],
        vec![run("r1", "i1", (None, "completed"), 100, 99)],
    );
    assert_eq!(f.collect(false).await.expect("fourth").issues_fetched, 1);
}

#[tokio::test]
async fn ac6_full_fetches_everything_and_changes_nothing() {
    let f = Fixture::new(true).await;
    let (issues, runs) = two_issues();
    f.serve(issues, runs);
    f.collect(false).await.expect("first");
    let stored = f.stored();
    let summary = f.collect(true).await.expect("full");
    assert_eq!(
        (
            summary.issues_fetched,
            summary.runs_added,
            summary.runs_updated
        ),
        (2, 0, 0)
    );
    assert_eq!(f.stored(), stored);
}

#[tokio::test]
async fn ac9_no_project_is_an_error_before_any_request() {
    let f = Fixture::new(false).await;
    assert_eq!(f.collect(false).await, Err(MetricsError::NoProjects));
    assert_eq!(f.run_requests(), 0);
}

#[tokio::test]
async fn ac10_an_orchestrator_failure_stops_collection_and_keeps_earlier_issues() {
    let f = Fixture::new(true).await;
    let (issues, runs) = two_issues();
    f.serve(issues, runs);
    f.collect(false).await.expect("first");
    f.serve(
        vec![issue("i1", "FOGO-1", 11), issue("i2", "FOGO-2", 21)],
        vec![],
    );
    *f.source.broken.lock().unwrap() = Some(OrchestratorError::Unauthorized);
    assert_eq!(
        f.collect(false).await,
        Err(MetricsError::Orchestrator(OrchestratorError::Unauthorized))
    );
    assert_eq!(f.stored().len(), 3);
}

#[tokio::test]
async fn an_issue_deleted_after_it_was_listed_is_skipped_with_a_warning() {
    let f = Fixture::new(true).await;
    let (issues, runs) = two_issues();
    f.serve(issues, runs);
    f.source.gone.lock().unwrap().push("i1".into());
    let summary = f.collect(false).await.expect("collect");
    assert_eq!((summary.issues_fetched, f.stored().len()), (1, 1));
    assert!(summary.warnings[0].contains("i1"));
}

#[tokio::test]
async fn the_total_counts_runs_by_start_in_a_half_open_period() {
    let f = Fixture::new(true).await;
    let (issues, runs) = two_issues();
    f.serve(issues, runs);
    f.collect(false).await.expect("collect");
    let total = |since, until| usage_total(&f.store, &f.scope, Timestamp(since), Timestamp(until));
    let all = total(100, 301).await.expect("total");
    assert_eq!(
        (
            all.runs,
            all.tokens.input,
            all.tokens.output,
            all.tokens.cache_read,
            all.tokens.cache_write
        ),
        (3, 60, 3, 6, 9)
    );
    // `since` is in, `until` is out.
    assert_eq!(total(200, 300).await.expect("total").runs, 1);
    assert_eq!(total(100, 100).await.expect("empty").runs, 0);
}

#[tokio::test]
async fn a_total_that_overflows_is_an_error() {
    let f = Fixture::new(true).await;
    f.serve(
        vec![issue("i1", "FOGO-1", 10)],
        vec![
            run("r1", "i1", (None, "completed"), 100, u64::MAX),
            run("r2", "i1", (None, "completed"), 101, 1),
        ],
    );
    f.collect(false).await.expect("collect");
    assert_eq!(
        usage_total(&f.store, &f.scope, Timestamp(0), Timestamp(1000)).await,
        Err(MetricsError::Overflow)
    );
}

fn change(id: &str, at: i64, from: &str, to: &str) -> StatusChange {
    StatusChange {
        id: remote(id),
        at: Timestamp(at),
        from: StatusKey::new(from).expect("status"),
        to: StatusKey::new(to).expect("status"),
    }
}

fn serve_timeline(f: &Fixture, issue: &str, changes: Vec<StatusChange>, truncated: bool) {
    f.source.timelines.lock().unwrap().insert(
        issue.to_owned(),
        Timeline {
            changes,
            skipped: vec!["activity \"a9\" skipped: bad timestamp".into()],
            truncated,
            actors: vec![],
        },
    );
}

#[tokio::test]
async fn ac28_ac29_status_changes_are_stored_once_and_a_cut_timeline_is_flagged() {
    let f = Fixture::new(true).await;
    let (issues, runs) = two_issues();
    f.serve(issues, runs);
    let changes = vec![
        change("a1", 10, "todo", "spec_ready"),
        change("a2", 20, "spec_ready", "design_review"),
    ];
    serve_timeline(&f, "i1", changes, true);
    let first = f.collect(false).await.expect("collect");
    assert_eq!(first.changes_added, 2);
    assert!(first.warnings.iter().any(|w| w.contains("a9")));
    let timelines = f.store.timelines(&f.scope).await.expect("timelines");
    let cut: Vec<_> = timelines
        .iter()
        .filter(|t| t.truncated)
        .map(|t| t.key.as_str())
        .collect();
    assert_eq!(cut, ["FOGO-1"]);
    // The same log again (a full collection) stores nothing new.
    let again = f.collect(true).await.expect("collect");
    assert_eq!(again.changes_added, 0);
}

#[tokio::test]
async fn an_issue_whose_timeline_is_gone_is_skipped_with_its_runs() {
    let f = Fixture::new(true).await;
    let (issues, runs) = two_issues();
    f.serve(issues, runs);
    f.source.gone.lock().unwrap().push("i2".into());
    let summary = f.collect(false).await.expect("collect");
    assert_eq!(summary.issues_fetched, 1);
    assert!(summary.warnings.iter().any(|w| w.contains("i2")));
}

fn titled(mut issue: RemoteIssue, title: &str, created: i64) -> RemoteIssue {
    issue.title = Some(IssueTitle::new(title));
    issue.created_at = Some(Timestamp(created));
    issue
}

#[tokio::test]
async fn an_issue_stored_without_a_title_is_fetched_again_once_the_orchestrator_sends_one() {
    let f = Fixture::new(true).await;
    let (issues, runs) = two_issues();
    f.serve(issues.clone(), runs.clone());
    f.collect(false).await.expect("collect");
    assert_eq!(f.collect(false).await.expect("again").issues_fetched, 0);
    f.serve(
        vec![titled(issues[0].clone(), "First", 5), issues[1].clone()],
        runs,
    );
    assert_eq!(f.collect(false).await.expect("titles").issues_fetched, 1);
    // With the title stored, the issue is quiet again.
    assert_eq!(f.collect(false).await.expect("quiet").issues_fetched, 0);
}

#[tokio::test]
async fn ac16_the_service_board_is_built_from_the_collected_state() {
    let f = Fixture::new(true).await;
    let mut todo = titled(issue("i2", "FOGO-2", 20), "Second \u{202e}", 7);
    todo.status = StatusKey::new("todo").unwrap();
    f.serve(
        vec![titled(issue("i1", "FOGO-1", 10), "First", 5), todo],
        vec![run("r1", "i1", (Some("agent-dev"), "running"), 100, 10)],
    );
    f.collect(false).await.expect("collect");
    let ctx = BoardContext {
        state: &f.state,
        store: &f.store,
        scope: &f.scope,
        gates: &[],
        now: Timestamp(160_100),
        day: (Timestamp(0), Timestamp(1_000_000)),
    };
    let board = service_board(&ctx, None).await.expect("board");
    assert_eq!(board.rail.len(), 1);
    assert_eq!(
        board.rail[0].issue.title.as_deref(),
        Some("Second <U+202E>")
    );
    assert_eq!(board.rail[0].fired_at, Some(Timestamp(7)));
    assert_eq!(board.burners.len(), 1);
    assert_eq!(board.burners[0].state.id(), "cooking");
    assert_eq!(board.burners[0].on_burner_seconds, Some(160));
    let named = Name::from_str("fogon").unwrap();
    assert_eq!(
        service_board(&ctx, Some(&named)).await.expect("named"),
        board
    );
    let other = Name::from_str("other").unwrap();
    assert_eq!(
        service_board(&ctx, Some(&other)).await,
        Err(MetricsError::UnknownProject)
    );
}

// ---- Who moved and who wrote (D85) ----

fn comment(id: &str, issue: &str, at: i64, (kind, author): (ActorKind, &str)) -> RemoteComment {
    RemoteComment {
        id: remote(id),
        issue: remote(issue),
        at: Timestamp(at),
        author: Actor {
            kind,
            id: Some(remote(author)),
        },
        shape: (kind == ActorKind::Agent).then_some(MessageShape {
            state: crate::metrics::domain::HeaderState::Missing,
            kind: None,
            gate: None,
            result: None,
            transition: None,
        }),
    }
}

#[tokio::test]
async fn the_actors_of_the_changes_and_the_comments_with_their_roles_reach_the_store() {
    let f = Fixture::new(true).await;
    let (issues, runs) = two_issues();
    f.serve(issues, runs);
    let by_member = ChangeActor {
        change: remote("a1"),
        issue: remote("i1"),
        actor: Actor {
            kind: ActorKind::Member,
            id: Some(remote("andrew")),
        },
    };
    f.source.timelines.lock().unwrap().insert(
        "i1".to_owned(),
        Timeline {
            changes: vec![change("a1", 10, "todo", "spec_ready")],
            actors: vec![by_member.clone()],
            ..Timeline::default()
        },
    );
    f.source.comments.lock().unwrap().insert(
        "i1".to_owned(),
        vec![
            comment("c1", "i1", 50, (ActorKind::Agent, "agent-dev")),
            comment("c2", "i1", 60, (ActorKind::Member, "andrew")),
        ],
    );
    let summary = f.collect(false).await.expect("collect");
    assert_eq!(summary.issues_fetched, 2);
    assert_eq!(
        f.store.change_actors(&f.scope).await.expect("actors"),
        vec![by_member]
    );
    let comments = f
        .store
        .comments_between(&f.scope, Timestamp(0), Timestamp(1_000))
        .await
        .expect("comments");
    assert_eq!(comments.len(), 2);
    let roles: Vec<_> = comments.iter().map(|c| c.role).collect();
    assert_eq!(
        roles,
        vec![Some(Role::Developer), None],
        "an agent's comment gets its agent's role, a member's none"
    );
}

fn refusal(seq: u64) -> crate::metrics::domain::GuardRefusal {
    crate::metrics::domain::GuardRefusal {
        seq,
        tool: Some("Bash".into()),
        role: "developer".into(),
        reason: "developer has not posted a handoff".into(),
        rule: "<role> has not posted a handoff".into(),
    }
}

#[tokio::test]
async fn s6_the_messages_of_each_run_that_is_over_are_read_once_and_stored() {
    let f = Fixture::new(true).await;
    f.serve(
        vec![issue("i1", "FOGO-1", 10)],
        vec![
            run("r1", "i1", (Some("agent-dev"), "completed"), 100, 10),
            run("r2", "i1", (None, "running"), 200, 20),
        ],
    );
    f.source.messages.lock().unwrap().insert(
        "r1".into(),
        RunMessages {
            tool_calls: 5,
            refusals: vec![refusal(3)],
            ..RunMessages::summarize(remote("r1"), [])
        },
    );
    let summary = f.collect(false).await.expect("first");
    assert_eq!(summary.messages_read, 1);
    assert_eq!(*f.source.message_requests.lock().unwrap(), ["r1"]);
    {
        let stored = f.store.messages.lock().unwrap();
        assert_eq!(stored["r1"].tool_calls, 5);
        assert_eq!(stored["r1"].refusals, [refusal(3)]);
        assert!(!stored.contains_key("r2"), "an in-flight run is not read");
    }

    // A full collection fetches the issue again, never the messages of a run already stored.
    f.collect(true).await.expect("full");
    assert_eq!(*f.source.message_requests.lock().unwrap(), ["r1"]);

    // The run ends: only it is read.
    f.serve(
        vec![issue("i1", "FOGO-1", 11)],
        vec![
            run("r1", "i1", (Some("agent-dev"), "completed"), 100, 10),
            run("r2", "i1", (None, "completed"), 200, 20),
        ],
    );
    let summary = f.collect(false).await.expect("third");
    assert_eq!(summary.messages_read, 1);
    assert_eq!(*f.source.message_requests.lock().unwrap(), ["r1", "r2"]);
}

#[tokio::test]
async fn s6_a_run_whose_messages_are_gone_is_kept_unreadable_and_not_asked_again() {
    let f = Fixture::new(true).await;
    f.serve(
        vec![issue("i1", "FOGO-1", 10)],
        vec![run("r1", "i1", (None, "completed"), 100, 10)],
    );
    f.source
        .messages
        .lock()
        .unwrap()
        .insert("r1".into(), RunMessages::unreadable(remote("r1")));
    f.collect(false).await.expect("first");
    assert!(!f.store.messages.lock().unwrap()["r1"].readable);
    f.collect(true).await.expect("full");
    assert_eq!(f.source.message_requests.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn s6_runs_stored_before_messages_were_read_are_read_though_their_issue_is_unchanged() {
    let f = Fixture::new(true).await;
    f.serve(
        vec![issue("i1", "FOGO-1", 10)],
        vec![run("r1", "i1", (None, "completed"), 100, 10)],
    );
    f.collect(false).await.expect("first");
    // The state of an older version: the run is stored, its messages are not.
    f.store.messages.lock().unwrap().clear();
    f.source.message_requests.lock().unwrap().clear();
    let summary = f.collect(false).await.expect("second");
    assert_eq!((summary.issues_fetched, summary.messages_read), (1, 1));
    assert_eq!(*f.source.message_requests.lock().unwrap(), ["r1"]);
    // And once stored, an unchanged issue is not fetched again.
    let summary = f.collect(false).await.expect("third");
    assert_eq!((summary.issues_fetched, summary.messages_read), (0, 0));
}

fn recipe_of(commit: &str) -> Recipe {
    Recipe::new("developer", commit, (None, None), Some("sonnet"), "{}").expect("recipe")
}

#[tokio::test]
async fn s6_the_recipe_of_a_run_is_stored_when_the_run_is_first_stored() {
    let f = Fixture::new(true).await;
    f.serve(
        vec![issue("i1", "FOGO-1", 10)],
        vec![run("r1", "i1", (None, "completed"), 100, 10)],
    );
    f.recipes
        .files
        .lock()
        .unwrap()
        .insert("r1".into(), recipe_of("aaaaaaa"));
    let summary = f.collect(false).await.expect("collect");
    assert_eq!(summary.recipes_joined, 1);
    assert_eq!(f.store.recipes.lock().unwrap()["r1"], recipe_of("aaaaaaa"));
}

#[tokio::test]
async fn s6_a_run_without_a_readable_recipe_stays_unknown_and_never_stops_collection() {
    let f = Fixture::new(true).await;
    f.serve(
        vec![issue("i1", "FOGO-1", 10)],
        vec![run("r1", "i1", (None, "completed"), 100, 10)],
    );
    let summary = f.collect(false).await.expect("collect");
    assert_eq!(summary.recipes_joined, 0);
    assert!(f.store.recipes.lock().unwrap().is_empty());
    assert_eq!(summary.runs_added, 1);
}

#[tokio::test]
async fn s6_a_recipe_that_appears_later_is_joined_though_its_issue_is_unchanged() {
    let f = Fixture::new(true).await;
    f.serve(
        vec![issue("i1", "FOGO-1", 10)],
        vec![run("r1", "i1", (None, "completed"), 100, 10)],
    );
    f.collect(false).await.expect("first");
    assert!(f.store.recipes.lock().unwrap().is_empty());
    f.recipes
        .files
        .lock()
        .unwrap()
        .insert("r1".into(), recipe_of("bbbbbbb"));
    let summary = f.collect(false).await.expect("second");
    assert_eq!((summary.issues_fetched, summary.recipes_joined), (0, 1));
    assert_eq!(f.store.recipes.lock().unwrap()["r1"], recipe_of("bbbbbbb"));
    // Once stored it is never read again, nor replaced.
    f.recipes.lookups.lock().unwrap().clear();
    f.recipes
        .files
        .lock()
        .unwrap()
        .insert("r1".into(), recipe_of("ccccccc"));
    let summary = f.collect(true).await.expect("third");
    assert_eq!(summary.recipes_joined, 0);
    assert!(f.recipes.lookups.lock().unwrap().is_empty());
    assert_eq!(f.store.recipes.lock().unwrap()["r1"], recipe_of("bbbbbbb"));
}

#[tokio::test]
async fn s6_a_new_run_is_looked_up_whatever_its_age_and_an_old_unknown_one_is_not_looked_up_again()
{
    let f = Fixture::new(true).await;
    // The clock is at 1_000 ms: a run created 31 days earlier is out of the 30 days window.
    let day = 24 * 3_600_000_i64;
    let now = Fixed.now().0;
    let mut old = run("old", "i1", (None, "completed"), now - 31 * day, 1);
    old.created_at = Timestamp(now - 31 * day);
    let mut recent = run("new", "i1", (None, "completed"), now - 29 * day, 1);
    recent.created_at = Timestamp(now - 29 * day);
    f.serve(vec![issue("i1", "FOGO-1", 10)], vec![old, recent]);
    f.collect(false).await.expect("first");
    let mut first = f.recipes.lookups.lock().unwrap().clone();
    first.sort();
    assert_eq!(
        first,
        ["new", "old"],
        "a run just stored is looked up at any age"
    );

    f.recipes.lookups.lock().unwrap().clear();
    f.collect(true).await.expect("second");
    assert_eq!(*f.recipes.lookups.lock().unwrap(), ["new"]);
    // The file of the old run appears too late: it stays unknown.
    f.recipes
        .files
        .lock()
        .unwrap()
        .insert("old".into(), recipe_of("ccccccc"));
    f.collect(true).await.expect("third");
    assert!(!f.store.recipes.lock().unwrap().contains_key("old"));
}
