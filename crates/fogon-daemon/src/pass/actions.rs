//! The human's writes at the pass: send back (W2, FOGO-103) and merge (W4, FOGO-105).
//!
//! Both read the issue's live status first and act only when it is the status the human saw
//! (`expected_status`), under one lock per issue, so two requests never race. A repeated
//! `Idempotency-Key` returns the stored answer and acts once. The send-back's target status comes
//! from the workflow, never from the request; the merge acts only on the issue's own linked pull
//! requests, only at the head the human saw, only from `ready_for_human`, and never bypasses the
//! repository's rules.

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use fogon_core::factory::application::OrchestratorError;
use fogon_core::metrics::domain::{IssueRef, Snapshot};
use fogon_core::pass::application::{IssueDone, LinkedPrs, LinkedPrsError, PullMerger};
use fogon_core::pass::domain::{
    MAX_SHOWN, filter_linked, is_same_repo, pull_url, send_back_comment_ok, send_back_text,
};
use fogon_core::workflow::application::{Forge, GateIssues};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::sync::Mutex as AsyncMutex;

use super::{Access, Deadline, PassHub, blocking, forge, issue_json, key_of};

/// The step a merge may be made from.
const MERGE_FROM: &str = "ready_for_human";
/// How long a stored answer of an `Idempotency-Key` lasts, and how many are kept.
const REPLAY_FOR: Duration = Duration::from_hours(24);
const REPLAYS_KEPT: usize = 1_000;
/// The most pull requests one merge names (the contract's `maxItems`).
const MAX_PRS: usize = 20;

/// Why a write at the pass did not happen.
pub(crate) enum ActionFailure {
    /// No such issue, or its project is not the factory's.
    NotFound,
    /// `400 invalid_body`, with a fixed line.
    InvalidBody(&'static str),
    /// `400 invalid_comment`.
    InvalidComment,
    /// `409 conflict`: the issue moved, or the pull requests are not what the human saw. `status`
    /// is the issue's current status when it is what differs.
    Conflict {
        message: &'static str,
        status: Option<String>,
    },
    /// `409 not_allowed`, with a fixed line.
    NotAllowed(&'static str),
    /// `502 orchestrator_unavailable`, with a fixed line.
    Orchestrator(&'static str),
    /// `502 github_unavailable`, with a fixed line.
    Github(&'static str),
    /// `500`: the state could not be read.
    State,
}

fn orchestrator_failed(error: &OrchestratorError) -> ActionFailure {
    match error {
        OrchestratorError::NotFound => ActionFailure::NotFound,
        _ => ActionFailure::Orchestrator("the orchestrator did not do it"),
    }
}

/// A status key as the orchestrator spells it.
fn status_ok(text: &str) -> bool {
    (1..=64).contains(&text.len())
        && text
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SendBackBody {
    expected_status: String,
    comment: String,
}

/// A parsed `POST /v1/issues/{key}/send-back`.
pub(crate) struct SendBackRequest {
    expected: String,
    comment: String,
}

impl SendBackRequest {
    pub(crate) fn parse(body: &[u8]) -> Result<Self, ActionFailure> {
        let body: SendBackBody = serde_json::from_slice(body).map_err(|_| {
            ActionFailure::InvalidBody("the body must be {expected_status, comment} and no more")
        })?;
        if !status_ok(&body.expected_status) {
            return Err(ActionFailure::InvalidBody(
                "expected_status is not a status key",
            ));
        }
        if !send_back_comment_ok(&body.comment) {
            return Err(ActionFailure::InvalidComment);
        }
        Ok(Self {
            expected: body.expected_status,
            comment: body.comment,
        })
    }

    fn payload(&self) -> String {
        format!("{}\u{0}{}", self.expected, self.comment)
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MergeBody {
    expected_status: String,
    prs: Vec<MergePr>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MergePr {
    url: String,
    head_sha: String,
}

/// A parsed `POST /v1/issues/{key}/merge`.
pub(crate) struct MergeRequest {
    expected: String,
    /// The URL and head SHA of each pull request the human saw, in the order shown.
    prs: Vec<(String, String)>,
}

impl MergeRequest {
    pub(crate) fn parse(body: &[u8]) -> Result<Self, ActionFailure> {
        let body: MergeBody = serde_json::from_slice(body).map_err(|_| {
            ActionFailure::InvalidBody("the body must be {expected_status, prs} and no more")
        })?;
        let sha_ok = |sha: &str| {
            sha.len() == 40 && sha.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
        };
        if !status_ok(&body.expected_status) {
            return Err(ActionFailure::InvalidBody(
                "expected_status is not a status key",
            ));
        }
        if !(1..=MAX_PRS).contains(&body.prs.len())
            || body
                .prs
                .iter()
                .any(|pr| pr.url.len() > 512 || !sha_ok(&pr.head_sha))
        {
            return Err(ActionFailure::InvalidBody(
                "prs must hold 1 to 20 items with a url and a 40-character head_sha",
            ));
        }
        Ok(Self {
            expected: body.expected_status,
            prs: body
                .prs
                .into_iter()
                .map(|pr| (pr.url, pr.head_sha))
                .collect(),
        })
    }

    fn payload(&self) -> String {
        let prs: Vec<String> = self
            .prs
            .iter()
            .map(|(url, sha)| format!("{url}\u{0}{sha}"))
            .collect();
        format!("{}\u{0}{}", self.expected, prs.join("\u{1}"))
    }
}

/// An answer kept for an `Idempotency-Key`.
struct Replay {
    operation: &'static str,
    issue: String,
    key: String,
    payload: String,
    answer: (u16, Value),
    at: Instant,
}

/// What every write at the pass shares: one lock per issue and the stored answers.
#[derive(Default)]
pub(super) struct Writes {
    locks: Mutex<HashMap<String, Arc<AsyncMutex<()>>>>,
    replays: Mutex<VecDeque<Replay>>,
}

impl Writes {
    /// The lock of `issue`; locks nobody holds are dropped on the way.
    fn lock_of(&self, issue: &str) -> Arc<AsyncMutex<()>> {
        let mut locks = self.locks.lock().unwrap_or_else(PoisonError::into_inner);
        locks.retain(|_, lock| Arc::strong_count(lock) > 1);
        locks.entry(issue.to_owned()).or_default().clone()
    }

    /// The stored answer of `key`, `Ok(None)` when it is new, or a conflict when the key was used
    /// for another request.
    fn repeated(
        &self,
        (operation, issue): (&'static str, &str),
        key: &str,
        payload: &str,
    ) -> Result<Option<(u16, Value)>, ActionFailure> {
        let mut replays = self.replays.lock().unwrap_or_else(PoisonError::into_inner);
        replays.retain(|replay| replay.at.elapsed() < REPLAY_FOR);
        let found = replays
            .iter()
            .find(|r| r.operation == operation && r.issue == issue && r.key == key);
        match found {
            None => Ok(None),
            Some(replay) if replay.payload == payload => Ok(Some(replay.answer.clone())),
            Some(_) => Err(ActionFailure::Conflict {
                message: "this Idempotency-Key was already used for another request",
                status: None,
            }),
        }
    }

    fn remember(
        &self,
        (operation, issue): (&'static str, &str),
        key: &str,
        payload: String,
        answer: &(u16, Value),
    ) {
        let mut replays = self.replays.lock().unwrap_or_else(PoisonError::into_inner);
        replays.push_back(Replay {
            operation,
            issue: issue.to_owned(),
            key: key.to_owned(),
            payload,
            answer: answer.clone(),
            at: Instant::now(),
        });
        while replays.len() > REPLAYS_KEPT {
            replays.pop_front();
        }
    }
}

/// A pull request as GitHub shows it right now.
struct Seen {
    repo: String,
    number: u64,
    head_sha: String,
    merged: bool,
    open: bool,
}

impl PassHub {
    /// The issue of `key` and its project's repositories, or `NotFound`.
    fn target<'a>(
        &'a self,
        snapshot: &'a Snapshot,
        key: &str,
    ) -> Result<
        (
            &'a IssueRef,
            &'a fogon_core::factory::domain::RemoteId,
            &'a [String],
        ),
        ActionFailure,
    > {
        let (issue, remote) = snapshot.issue(key).ok_or(ActionFailure::NotFound)?;
        let repos = self
            .setup
            .repos
            .get(&issue.project)
            .ok_or(ActionFailure::NotFound)?;
        Ok((issue, remote, repos))
    }

    /// `POST /v1/issues/{key}/send-back`: the human's comment, then the issue to the return
    /// status of its current step. Answers `(200, {issue, from, to})`.
    pub(crate) async fn send_back(
        &self,
        snapshot: &Snapshot,
        key: &str,
        request: SendBackRequest,
        idempotency: Option<&str>,
    ) -> Result<(u16, Value), ActionFailure> {
        let (issue, remote, _) = self.target(snapshot, key)?;
        let lock = self.writes.lock_of(key);
        let _one_at_a_time = lock.lock().await;
        let payload = request.payload();
        let scope = ("send-back", key);
        if let Some(idempotency) = idempotency
            && let Some(answer) = self.writes.repeated(scope, idempotency, &payload)?
        {
            return Ok(answer);
        }
        let live = self
            .orchestrator
            .issue(remote)
            .await
            .map_err(|error| orchestrator_failed(&error))?;
        if live.status != request.expected {
            return Err(ActionFailure::Conflict {
                message: "the issue is no longer at the status you saw",
                status: Some(live.status),
            });
        }
        let Some(back) = self.setup.backs.get(&live.status) else {
            return Err(ActionFailure::NotAllowed(
                "this step of the workflow has no return status",
            ));
        };
        let text = send_back_text(&issue.key, &live.status, back, &request.comment);
        self.orchestrator
            .post_comment(remote, &text)
            .await
            .map_err(|error| orchestrator_failed(&error))?;
        self.orchestrator
            .set_status(remote, back)
            .await
            .map_err(|error| orchestrator_failed(&error))?;
        let moved = IssueRef {
            status: back.clone(),
            ..issue.clone()
        };
        self.events.append(
            "issue.sent_back",
            &json!({"issue": issue_json(&moved), "from": live.status, "to": back}),
        );
        let answer = (
            200,
            json!({"issue": issue.key, "from": live.status, "to": back}),
        );
        if let Some(idempotency) = idempotency {
            self.writes.remember(scope, idempotency, payload, &answer);
        }
        Ok(answer)
    }

    /// `POST /v1/issues/{key}/merge`: every linked pull request, in order, at the head the human
    /// saw; the issue to `done` when all are merged. Answers `(200 | 207, MergeResult)`.
    pub(crate) async fn merge(
        &self,
        snapshot: &Snapshot,
        key: &str,
        request: MergeRequest,
        idempotency: Option<&str>,
    ) -> Result<(u16, Value), ActionFailure> {
        let (issue, remote, repos) = self.target(snapshot, key)?;
        let lock = self.writes.lock_of(key);
        let _one_at_a_time = lock.lock().await;
        let payload = request.payload();
        let scope = ("merge", key);
        if let Some(idempotency) = idempotency
            && let Some(answer) = self.writes.repeated(scope, idempotency, &payload)?
        {
            return Ok(answer);
        }
        let live = self
            .orchestrator
            .issue(remote)
            .await
            .map_err(|error| orchestrator_failed(&error))?;
        if live.status != request.expected {
            return Err(ActionFailure::Conflict {
                message: "the issue is no longer at the status you saw",
                status: Some(live.status),
            });
        }
        if live.status != MERGE_FROM {
            return Err(ActionFailure::NotAllowed(
                "only an issue at ready_for_human can be merged",
            ));
        }
        let Access::Ready(gh) = self.access().await else {
            return Err(ActionFailure::Github("GitHub is not available through gh"));
        };
        let linked = self
            .orchestrator
            .linked(remote)
            .await
            .map_err(|error| match error {
                LinkedPrsError::NotFound => ActionFailure::NotFound,
                LinkedPrsError::Failed => {
                    ActionFailure::Orchestrator("the linked pull requests could not be read")
                }
            })?;
        let candidates = filter_linked(&linked.rows, repos).list;
        let seen = self.read_heads(&gh, candidates).await?;
        check_request(&seen, &request)?;
        let results = self.merge_all(&gh, seen).await?;
        let all_merged = results.iter().all(Outcome::ok);
        {
            let mut inner = self.inner();
            for result in results.iter().filter(|result| result.tried) {
                inner.cache.remove(&key_of(&result.repo, result.number));
            }
        }
        let prs: Vec<Value> = results.iter().map(Outcome::json).collect();
        let answer = if all_merged {
            self.finish_merged(issue, remote, &results).await?;
            (
                200,
                json!({"issue": issue.key, "status": "done", "prs": prs}),
            )
        } else {
            (
                207,
                json!({"issue": issue.key, "status": live.status, "prs": prs}),
            )
        };
        if let Some(idempotency) = idempotency {
            self.writes.remember(scope, idempotency, payload, &answer);
        }
        Ok(answer)
    }

    /// Every pull request is merged: the issue goes to `done` and `pr.shipped` is announced once
    /// (the collector's own announcement of the same issue is then skipped).
    async fn finish_merged(
        &self,
        issue: &IssueRef,
        remote: &fogon_core::factory::domain::RemoteId,
        results: &[Outcome],
    ) -> Result<(), ActionFailure> {
        self.orchestrator.mark_done(remote).await.map_err(|_| {
            ActionFailure::Orchestrator(
                "the pull requests are merged but the orchestrator did not move the issue; \
                 send the merge again",
            )
        })?;
        let urls: Vec<String> = results
            .iter()
            .map(|result| pull_url(&result.repo, result.number))
            .collect();
        let shipped = IssueRef {
            status: "done".to_owned(),
            ..issue.clone()
        };
        let first = {
            let mut inner = self.inner();
            inner.pending.remove(&issue.key);
            inner.shipped.insert(&issue.key)
        };
        if first {
            self.events.append(
                "pr.shipped",
                &json!({"issue": issue_json(&shipped), "prs": urls}),
            );
        }
        Ok(())
    }

    /// What GitHub shows now for each candidate, in order, skipping the ones that are not the
    /// project's own (a fork) and stopping at 20. Any failed read gives no answer at all.
    async fn read_heads(
        &self,
        gh: &std::path::Path,
        candidates: Vec<fogon_core::pass::domain::Candidate>,
    ) -> Result<Vec<Seen>, ActionFailure> {
        let (path, deadline) = (gh.to_owned(), Deadline::after(self.tuning.deadline));
        let unavailable = || ActionFailure::Github("GitHub could not be read");
        blocking(move |handle| {
            let mut seen = Vec::new();
            for candidate in candidates {
                if seen.len() == MAX_SHOWN {
                    break;
                }
                let reader = forge(&path, deadline).ok_or(())?;
                let pull = handle
                    .block_on(reader.pull(&candidate.repo, candidate.number))
                    .map_err(|_| ())?;
                if let Some(pull) = pull
                    && is_same_repo(&pull, &candidate.repo)
                {
                    seen.push(Seen {
                        repo: candidate.repo,
                        number: candidate.number,
                        merged: pull.merged,
                        open: pull.state == "open",
                        head_sha: pull.head_sha,
                    });
                }
            }
            Ok::<_, ()>(seen)
        })
        .await
        .ok_or_else(unavailable)?
        .map_err(|()| unavailable())
    }

    /// Merges each pull request in order at its head; stops at the first one that fails.
    async fn merge_all(
        &self,
        gh: &std::path::Path,
        seen: Vec<Seen>,
    ) -> Result<Vec<Outcome>, ActionFailure> {
        let (path, deadline) = (gh.to_owned(), Deadline::after(self.tuning.deadline));
        blocking(move |handle| {
            let mut outcomes = Vec::new();
            let mut stopped = false;
            for pr in seen {
                let (result, message) = if stopped {
                    ("not_tried", None)
                } else if pr.merged {
                    ("already_merged", None)
                } else if !pr.open {
                    ("failed", Some("the pull request is closed"))
                } else if let Some(merger) = forge(&path, deadline) {
                    match handle.block_on(merger.merge(&pr.repo, pr.number, &pr.head_sha)) {
                        // `gh` exiting 0 is not enough (a merge queue accepts and waits): the
                        // pull request must read back as merged.
                        Ok(()) if read_merged(handle, &path, deadline, &pr) => ("merged", None),
                        Ok(()) => ("failed", Some("queued, not merged yet")),
                        Err(_) => (
                            "failed",
                            Some(
                                "GitHub did not merge it: the head moved or a rule of the \
                                 repository blocks it",
                            ),
                        ),
                    }
                } else {
                    ("failed", Some("GitHub did not answer in time"))
                };
                stopped |= result == "failed";
                outcomes.push(Outcome {
                    tried: result != "not_tried" && result != "already_merged",
                    repo: pr.repo,
                    number: pr.number,
                    result,
                    message,
                });
            }
            outcomes
        })
        .await
        .ok_or(ActionFailure::Github("GitHub could not be reached"))
    }
}

/// Whether GitHub now shows the pull request as merged (one fresh read).
fn read_merged(
    handle: &tokio::runtime::Handle,
    gh: &std::path::Path,
    deadline: Deadline,
    pr: &Seen,
) -> bool {
    let Some(reader) = forge(gh, deadline) else {
        return false;
    };
    matches!(
        handle.block_on(reader.pull(&pr.repo, pr.number)),
        Ok(Some(pull)) if pull.merged
    )
}

/// The pull requests the human saw are the issue's own, in order, each at the head they saw.
fn check_request(seen: &[Seen], request: &MergeRequest) -> Result<(), ActionFailure> {
    let same_prs = seen.len() == request.prs.len()
        && seen
            .iter()
            .zip(&request.prs)
            .all(|(seen, (url, _))| pull_url(&seen.repo, seen.number) == *url);
    if !same_prs {
        return Err(ActionFailure::Conflict {
            message: "the pull requests are not the ones linked to the issue",
            status: None,
        });
    }
    if seen
        .iter()
        .zip(&request.prs)
        .any(|(seen, (_, sha))| seen.head_sha != *sha)
    {
        return Err(ActionFailure::Conflict {
            message: "a pull request has a newer head than the one you saw",
            status: None,
        });
    }
    Ok(())
}

/// What happened to one pull request of a merge.
struct Outcome {
    repo: String,
    number: u64,
    /// `merged`, `already_merged`, `failed` or `not_tried`.
    result: &'static str,
    message: Option<&'static str>,
    /// A merge was asked of GitHub.
    tried: bool,
}

impl Outcome {
    fn ok(&self) -> bool {
        matches!(self.result, "merged" | "already_merged")
    }

    fn json(&self) -> Value {
        json!({
            "url": pull_url(&self.repo, self.number),
            "result": self.result,
            "message": self.message,
        })
    }
}
