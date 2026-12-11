//! What the pass and the approval cards read of a ticket: its pull requests (the result the agent
//! delivered and the ones it linked), its status, and the guard refusals in its runs' events. The
//! orchestrator holds them; GitHub stays the truth about a pull request's state.

use std::sync::Arc;

use async_trait::async_trait;
use fogon_core::approval::application::{GuardRefusal, RefusalRead, RefusalSource};
use fogon_core::chat::control::ControlApi;
use fogon_core::factory::application::OrchestratorError;
use fogon_core::factory::domain::RemoteId;
use fogon_core::line::application::LineError;
use fogon_core::pass::application::{IssueDone, LinkedList, LinkedPrs, LinkedPrsError};
use fogon_core::pass::domain::LinkedRow;
use fogon_core::work::application::WorkError;
use fogon_core::work::domain::{EventKind, RunId, TicketKey, TicketStatus};
use serde_json::Value;

use crate::work::board_status;

/// Events read per call when a run is scanned.
const PAGE: u32 = 200;

/// The ticket reads and writes of the pass, over the control port.
pub(crate) struct TicketPrs {
    control: Arc<dyn ControlApi>,
}

impl TicketPrs {
    pub(crate) fn new(control: Arc<dyn ControlApi>) -> Self {
        Self { control }
    }

    /// The ticket's status as the app names it, read now.
    pub(crate) async fn issue_status(&self, id: &RemoteId) -> Result<String, OrchestratorError> {
        let key = key_of(id).ok_or(OrchestratorError::NotFound)?;
        let ticket = self
            .control
            .ticket(&key)
            .await
            .map_err(orchestrator_error)?;
        Ok(board_status(ticket.status).to_owned())
    }
}

fn key_of(id: &RemoteId) -> Option<TicketKey> {
    id.as_str().parse().ok()
}

fn orchestrator_error(error: WorkError) -> OrchestratorError {
    match error {
        WorkError::NotFound { .. } => OrchestratorError::NotFound,
        other => OrchestratorError::Unreachable(other.to_string()),
    }
}

/// `https://github.com/<owner>/<name>/pull/<number>` as a row; anything else is not a pull
/// request of GitHub and is left out.
fn row_of(url: &str, state: &str) -> Option<LinkedRow> {
    let rest = url.strip_prefix("https://github.com/")?;
    let mut parts = rest.split('/');
    let (owner, name, pull, number) = (parts.next()?, parts.next()?, parts.next()?, parts.next()?);
    if pull != "pull" || parts.next().is_some() {
        return None;
    }
    Some(LinkedRow {
        provider: "github".to_owned(),
        owner: owner.to_owned(),
        name: name.to_owned(),
        number: number.parse().ok()?,
        state: state.to_owned(),
    })
}

#[async_trait]
impl LinkedPrs for TicketPrs {
    async fn linked(&self, issue: &RemoteId) -> Result<LinkedList, LinkedPrsError> {
        let key = key_of(issue).ok_or(LinkedPrsError::NotFound)?;
        let ticket = self
            .control
            .ticket(&key)
            .await
            .map_err(|error| match error {
                WorkError::NotFound { .. } => LinkedPrsError::NotFound,
                _ => LinkedPrsError::Failed,
            })?;
        // A ticket the human closed after merging says "merged"; GitHub still has the last word.
        let state = if ticket.status == TicketStatus::Done {
            "merged"
        } else {
            "open"
        };
        let urls = ticket.result.map_or_default(|result| result.pull_requests);
        let total = urls.len();
        let mut rows: Vec<LinkedRow> = urls.iter().filter_map(|url| row_of(url, state)).collect();
        rows.dedup();
        let dropped = total - rows.len().min(total);
        Ok(LinkedList { rows, dropped })
    }
}

#[async_trait]
impl IssueDone for TicketPrs {
    async fn mark_done(&self, issue: &RemoteId) -> Result<(), OrchestratorError> {
        let key = key_of(issue).ok_or(OrchestratorError::NotFound)?;
        let ticket = self
            .control
            .ticket(&key)
            .await
            .map_err(orchestrator_error)?;
        if ticket.status == TicketStatus::Done {
            return Ok(());
        }
        self.control
            .move_ticket(&key, TicketStatus::Done)
            .await
            .map(|_| ())
            .map_err(orchestrator_error)
    }
}

/// The guard refusals of a run, read from its `refusal` events. The payload the runtime sends is
/// a JSON object with the `command` the agent tried and the `output` the guard answered with.
pub(crate) struct RunRefusals {
    control: Arc<dyn ControlApi>,
}

impl RunRefusals {
    pub(crate) fn new(control: Arc<dyn ControlApi>) -> Self {
        Self { control }
    }
}

#[async_trait]
impl RefusalSource for RunRefusals {
    async fn guard_refusals(&self, run: &RemoteId, after: u64) -> Result<RefusalRead, LineError> {
        let id = RunId::new(run.as_str());
        let mut read = RefusalRead::default();
        let mut cursor = after;
        loop {
            let events = self
                .control
                .run_events(&id, cursor, PAGE)
                .await
                .map_err(|error| match error {
                    WorkError::NotFound { .. } => LineError::NotFound,
                    _ => LineError::Failed,
                })?;
            let count = events.len();
            for event in events {
                cursor = cursor.max(event.seq);
                read.last_seq = Some(cursor);
                if event.kind != EventKind::Refusal {
                    continue;
                }
                let Ok(payload) = serde_json::from_str::<Value>(&event.payload) else {
                    continue;
                };
                let text =
                    |name: &str| payload.get(name).and_then(Value::as_str).map(str::to_owned);
                if let (Some(command), Some(output)) = (text("command"), text("output")) {
                    read.refusals.push(GuardRefusal {
                        seq: event.seq,
                        output,
                        command,
                    });
                }
            }
            if count < PAGE as usize {
                return Ok(read);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_github_pull_request_url_is_a_row() {
        let row = row_of("https://github.com/fogondev/fogon/pull/12", "open").expect("row");
        assert_eq!(
            (row.owner.as_str(), row.name.as_str(), row.number),
            ("fogondev", "fogon", 12)
        );
        for bad in [
            "https://github.com/fogondev/fogon/issues/12",
            "https://gitlab.com/a/b/pull/1",
            "https://github.com/a/b/pull/x",
            "https://github.com/a/b/pull/1/files",
            "not a url",
        ] {
            assert!(row_of(bad, "open").is_none(), "{bad}");
        }
    }

    #[tokio::test]
    async fn the_pull_requests_of_a_ticket_and_the_refusals_of_its_runs_come_from_the_orchestrator()
    {
        let rig = crate::testing::Rig::new(&[("demo", "DEMO")]).await;
        let control = rig.control();
        control
            .create_ticket(fogon_core::work::application::CreateTicket {
                project: "demo".to_owned(),
                title: "t".to_owned(),
                description: String::new(),
                origin: fogon_core::work::domain::Origin::Api,
                send_to_work: true,
            })
            .await
            .unwrap();
        let task = rig.claim().await;
        let run = task.run.id.clone();
        rig.report(
            &run,
            1,
            &[
                (EventKind::Text, "trying"),
                (
                    EventKind::Refusal,
                    r#"{"command":"git push --force","output":"refused: force push"}"#,
                ),
                (EventKind::Refusal, "not json"),
            ],
        )
        .await;
        rig.succeed(&run, (1, 1), &["https://github.com/example/demo/pull/7"])
            .await;

        let refusals = RunRefusals::new(control.clone())
            .guard_refusals(&RemoteId::new(run.as_str()).unwrap(), 0)
            .await
            .unwrap();
        assert_eq!(refusals.refusals.len(), 1);
        assert_eq!(refusals.refusals[0].command, "git push --force");
        assert_eq!(refusals.refusals[0].seq, 2);
        assert_eq!(refusals.last_seq, Some(3));

        let prs = TicketPrs::new(control);
        let key = RemoteId::new("DEMO-1").unwrap();
        let linked = prs.linked(&key).await.unwrap();
        assert_eq!(linked.rows.len(), 1);
        assert_eq!(linked.rows[0].number, 7);
        assert_eq!(linked.rows[0].state, "open");
        assert_eq!(prs.issue_status(&key).await.unwrap(), "ready_for_human");
        prs.mark_done(&key).await.unwrap();
        assert_eq!(prs.issue_status(&key).await.unwrap(), "done");
        assert_eq!(prs.linked(&key).await.unwrap().rows[0].state, "merged");
    }
}
