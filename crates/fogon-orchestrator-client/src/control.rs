//! [`ControlApi`] over HTTP (remote mode): `fogond` points at a deployed orchestrator and reads
//! and writes through [`UserClient`]. The stream reopens by itself with `Last-Event-ID` when the
//! connection breaks, and tells the reader to resync when the server cannot honor the resume. A failed reconnect is an
//! error: the reader decides how long to wait before it asks again.

use std::sync::Arc;

use async_trait::async_trait;
use fogon_core::chat::control::{ControlApi, ControlEvent, ControlEvents};
use fogon_core::work::application::{
    CreateTicket, DomainEvent, PostMessage, Posted, TicketFilter, WorkError,
};
use fogon_core::work::domain::{
    Message, Project, Run, RunEvent, RunId, RunStatus, Ticket, TicketKey, TicketStatus,
    WorkspaceName,
};
use serde_json::Value;

use crate::{EventStream, StreamEvent, UserClient};

/// The control plane of a remote orchestrator.
#[derive(Debug, Clone)]
pub struct RemoteControl {
    client: Arc<UserClient>,
}

impl RemoteControl {
    /// Wraps a client.
    #[must_use]
    pub fn new(client: UserClient) -> Self {
        Self {
            client: Arc::new(client),
        }
    }
}

#[async_trait]
impl ControlApi for RemoteControl {
    async fn projects(&self) -> Result<Vec<Project>, WorkError> {
        self.client.projects().await
    }

    async fn apply_project(&self, project: Project) -> Result<(), WorkError> {
        self.client.apply_project(&project).await.map(|_| ())
    }

    async fn create_ticket(&self, create: CreateTicket) -> Result<Posted, WorkError> {
        self.client.create_ticket(&create).await
    }

    async fn post_message(&self, post: PostMessage) -> Result<Posted, WorkError> {
        self.client.post_message(&post).await
    }

    async fn tickets(&self, filter: &TicketFilter, limit: u32) -> Result<Vec<Ticket>, WorkError> {
        let names = match &filter.project {
            Some(name) => vec![name.clone()],
            None => self
                .client
                .projects()
                .await?
                .into_iter()
                .map(|project| project.name)
                .collect(),
        };
        let mut all = Vec::new();
        for name in names {
            all.extend(self.client.tickets(&name, filter.status, limit).await?);
        }
        all.sort_by_key(|ticket| std::cmp::Reverse(ticket.created_at));
        all.truncate(limit as usize);
        Ok(all)
    }

    async fn ticket(&self, key: &TicketKey) -> Result<Ticket, WorkError> {
        self.client.ticket(key).await
    }

    async fn move_ticket(&self, key: &TicketKey, to: TicketStatus) -> Result<Ticket, WorkError> {
        self.client.move_ticket(key, to).await
    }

    async fn cancel_ticket(&self, key: &TicketKey) -> Result<Ticket, WorkError> {
        self.client.cancel_ticket(key).await
    }

    async fn thread(
        &self,
        key: &TicketKey,
        after: u32,
        limit: u32,
    ) -> Result<Vec<Message>, WorkError> {
        self.client.thread(key, after, limit).await
    }

    async fn runs(&self, key: &TicketKey) -> Result<Vec<Run>, WorkError> {
        self.client.runs(key).await
    }

    async fn run_events(
        &self,
        run: &RunId,
        after: u64,
        limit: u32,
    ) -> Result<Vec<RunEvent>, WorkError> {
        self.client.run_events(run, after, limit).await
    }

    async fn events(
        &self,
        last_event_id: Option<&str>,
    ) -> Result<Box<dyn ControlEvents>, WorkError> {
        let stream = self.client.events(last_event_id).await?;
        Ok(Box::new(Remote {
            client: self.client.clone(),
            stream: Some(stream),
            last_id: last_event_id.map(str::to_owned),
        }))
    }
}

struct Remote {
    client: Arc<UserClient>,
    stream: Option<EventStream>,
    last_id: Option<String>,
}

#[async_trait]
impl ControlEvents for Remote {
    async fn next(&mut self) -> Result<Option<ControlEvent>, WorkError> {
        loop {
            let Some(stream) = self.stream.as_mut() else {
                self.stream = Some(self.client.events(self.last_id.as_deref()).await?);
                // What happened while the stream was down is unknown: the reader reads again.
                return Ok(Some(ControlEvent::Resync));
            };
            match stream.next().await {
                Ok(Some(frame)) => {
                    if frame.event == "resync" {
                        self.last_id = Some(frame.id);
                        return Ok(Some(ControlEvent::Resync));
                    }
                    self.last_id = Some(frame.id.clone());
                    if let Some(event) = domain_event(&frame) {
                        return Ok(Some(ControlEvent::Domain {
                            id: Some(frame.id),
                            event,
                        }));
                    }
                }
                Ok(None) | Err(_) => self.stream = None,
            }
        }
    }
}

/// The domain event a frame carries; `None` for `hello` and for what this version does not know.
fn domain_event(frame: &StreamEvent) -> Option<DomainEvent> {
    let text = |name: &str| frame.data.get(name).and_then(Value::as_str);
    let key = |name: &str| text(name).and_then(|value| value.parse::<TicketKey>().ok());
    let run = || text("run").map(|id| RunId::new(id.to_owned()));
    // An older server names no workspace: it has only `default`.
    let workspace = || {
        text("workspace")
            .and_then(|name| WorkspaceName::new(name).ok())
            .unwrap_or_default()
    };
    Some(match frame.event.as_str() {
        "ticket.created" => DomainEvent::TicketCreated {
            ticket: key("ticket")?,
        },
        "ticket.status_changed" => DomainEvent::TicketStatusChanged {
            ticket: key("ticket")?,
            from: text("from")?.parse().ok()?,
            to: text("to")?.parse().ok()?,
        },
        "message.added" => DomainEvent::MessageAdded {
            ticket: key("ticket")?,
            seq: u32::try_from(frame.data.get("seq")?.as_u64()?).ok()?,
        },
        "run.queued" => DomainEvent::RunQueued {
            run: run()?,
            ticket: key("ticket")?,
        },
        "run.started" => DomainEvent::RunStarted { run: run()? },
        "run.finished" => DomainEvent::RunFinished {
            run: run()?,
            status: RunStatus::parse(text("status")?).ok()?,
        },
        "problem.reported" => DomainEvent::ProblemReported { run: run()? },
        "runtime.online" => DomainEvent::RuntimeOnline {
            runtime: text("runtime")?.to_owned(),
            workspace: workspace(),
        },
        "runtime.offline" => DomainEvent::RuntimeOffline {
            runtime: text("runtime")?.to_owned(),
            workspace: workspace(),
        },
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn frame(event: &str, data: Value) -> StreamEvent {
        StreamEvent {
            id: "0badcafe-1".to_owned(),
            event: event.to_owned(),
            data,
        }
    }

    #[test]
    fn a_frame_becomes_its_domain_event() {
        let status = frame(
            "ticket.status_changed",
            json!({"ticket": "FOGO-3", "from": "todo", "to": "in_progress"}),
        );
        assert_eq!(
            domain_event(&status),
            Some(DomainEvent::TicketStatusChanged {
                ticket: "FOGO-3".parse().expect("key"),
                from: TicketStatus::Todo,
                to: TicketStatus::InProgress,
            })
        );
        let finished = frame("run.finished", json!({"run": "r1", "status": "failed"}));
        assert_eq!(
            domain_event(&finished),
            Some(DomainEvent::RunFinished {
                run: RunId::new("r1".to_owned()),
                status: RunStatus::Failed,
            })
        );
    }

    #[test]
    fn what_this_version_does_not_know_is_skipped() {
        assert_eq!(
            domain_event(&frame("hello", json!({"epoch": "0badcafe"}))),
            None
        );
        assert_eq!(
            domain_event(&frame("run.finished", json!({"run": "r1"}))),
            None
        );
        assert_eq!(domain_event(&frame("future.thing", json!({}))), None);
    }
}
