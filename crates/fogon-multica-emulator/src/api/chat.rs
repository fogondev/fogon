//! The chat operations of `multica.yaml` 1.5.1 and the scripted Chief of Staff (emulator 1.4.0).

use std::collections::HashMap;

use serde_json::{Map, Value, json};

use super::{Failure, Outcome, Request, State, refuse};
use crate::ids::is_uuid;

/// What the emulator keeps about chat turns, outside the seed's document: lost on a reseed.
#[derive(Default)]
pub(super) struct ChatRuntime {
    /// Session ID → its queued or running task.
    tasks: HashMap<String, Task>,
    /// (session, `submission_id`) → payload and the acceptance first answered.
    submissions: HashMap<(String, String), (String, Value)>,
    /// Message ID → chips that arrive at the next read of its page.
    late: HashMap<String, Value>,
    /// Agent ID → how many script steps it has used.
    used: HashMap<String, usize>,
    /// Counter that keeps the messages the emulator stamps in order.
    stamp: u32,
}

struct Task {
    id: String,
    running: bool,
    /// Messages arrived during the turn: they form the next input batch.
    waiting: bool,
}

/// `(seconds, nanoseconds)` of an RFC 3339 date-time.
fn instant(text: &str) -> Option<(i64, u32)> {
    let b = text.as_bytes();
    let num = |from: usize, to: usize| -> Option<i64> { text.get(from..to)?.parse().ok() };
    if b.len() < 20 || b[4] != b'-' || b[7] != b'-' || !matches!(b[10], b'T' | b't') {
        return None;
    }
    let (year, month, day) = (num(0, 4)?, num(5, 7)?, num(8, 10)?);
    let (hour, minute, second) = (num(11, 13)?, num(14, 16)?, num(17, 19)?);
    let mut at = 19;
    let mut nanos = 0_u32;
    if b[at] == b'.' {
        let start = at + 1;
        at = start;
        while at < b.len() && b[at].is_ascii_digit() {
            at += 1;
        }
        let digits = text.get(start..at)?;
        nanos = format!("{digits:0<9}").get(..9)?.parse().ok()?;
    }
    let offset = match text.get(at..)? {
        "Z" | "z" => 0,
        zone if zone.len() == 6 => {
            let sign = if zone.starts_with('-') { -1 } else { 1 };
            sign * (zone.get(1..3)?.parse::<i64>().ok()? * 3600
                + zone.get(4..6)?.parse::<i64>().ok()? * 60)
        }
        _ => return None,
    };
    // Days since 1970-01-01 (Howard Hinnant's civil-from-days, inverted).
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (month + if month > 2 { -3 } else { 9 }) + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    Some((
        days * 86_400 + hour * 3600 + minute * 60 + second - offset,
        nanos,
    ))
}

/// Percent-decodes a query value.
fn decode(text: &str) -> Option<String> {
    let mut out = Vec::new();
    let bytes = text.as_bytes();
    let mut at = 0;
    while at < bytes.len() {
        match bytes[at] {
            b'%' => {
                let hex = text.get(at + 1..at + 3)?;
                out.push(u8::from_str_radix(hex, 16).ok()?);
                at += 3;
            }
            b'+' => {
                out.push(b' ');
                at += 1;
            }
            byte => {
                out.push(byte);
                at += 1;
            }
        }
    }
    String::from_utf8(out).ok()
}

fn pairs(query: &str) -> Option<HashMap<String, String>> {
    let mut found = HashMap::new();
    for pair in query.split('&').filter(|pair| !pair.is_empty()) {
        let (name, value) = pair.split_once('=')?;
        if found.insert(decode(name)?, decode(value)?).is_some() {
            return None;
        }
    }
    Some(found)
}

fn json_body(request: &Request) -> Result<Map<String, Value>, Failure> {
    match serde_json::from_slice::<Value>(&request.body) {
        Ok(Value::Object(map)) => Ok(map),
        _ => Err(refuse(400, "the body is not a JSON object")),
    }
}

fn gone() -> Failure {
    refuse(404, "chat session not found")
}

impl State {
    /// The next `created_at` for a message the emulator makes: the clock, a nanosecond apart.
    fn chat_stamp(&mut self) -> String {
        self.chat.stamp += 1;
        let clock = self.doc["clock"].as_str().unwrap_or_default().to_owned();
        match clock.strip_suffix('Z') {
            Some(base) if !base.contains('.') => format!("{base}.{:09}Z", self.chat.stamp),
            _ => clock,
        }
    }

    fn session_at(&self, id: &str) -> Option<usize> {
        self.doc["chat_sessions"]
            .as_array()?
            .iter()
            .position(|s| s["id"] == id)
    }

    fn session_view(&self, session: &Value) -> Value {
        json!({
            "id": session["id"], "agent_id": session["agent_id"],
            "project_id": session["project_id"], "title": session["title"],
            "created_at": session["created_at"], "status": session["status"],
            "creator_id": self.doc["current_user_id"],
        })
    }

    /// The operations that need a workspace: the user, and the five chat routes.
    pub(super) fn chat_op(
        &mut self,
        operation: &str,
        ids: &[&str],
        query: Option<&str>,
        request: &Request,
    ) -> Outcome {
        // A queued task becomes running at the first request after it was queued.
        for task in self.chat.tasks.values_mut() {
            task.running = true;
        }
        let id = ids.first().copied().unwrap_or_default();
        match operation {
            "getCurrentUser" => Ok((200, json!({"id": self.doc["current_user_id"]}))),
            "createChatSession" => self.create_chat_session(request),
            "listChatSessions" => self.list_chat_sessions(query),
            "sendChatMessage" => self.send_chat_message(id, request),
            "listChatMessagesPage" => self.chat_page(id, query.unwrap_or_default()),
            _ => self.pending_task(id),
        }
    }

    fn create_chat_session(&mut self, request: &Request) -> Outcome {
        let body = json_body(request)?;
        let Some(agent) = body
            .get("agent_id")
            .and_then(Value::as_str)
            .filter(|id| is_uuid(id))
        else {
            return Err(refuse(400, "agent_id is required"));
        };
        let known = self.doc["agents"]
            .as_array()
            .and_then(|agents| agents.iter().find(|a| a["id"] == agent));
        match known {
            None => return Err(refuse(404, "agent not found")),
            Some(row) if !row["archived_at"].is_null() => {
                return Err(refuse(400, "the agent is archived"));
            }
            Some(_) => {}
        }
        let project = match body.get("project_id") {
            None | Some(Value::Null) => Value::Null,
            Some(Value::String(id)) if self.has("projects", id) => json!(id),
            Some(_) => return Err(refuse(404, "project not found")),
        };
        let title = body
            .get("title")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let session = json!({
            "id": self.ids.next_id(), "agent_id": agent, "project_id": project,
            "title": title, "created_at": self.chat_stamp(), "status": "active", "messages": [],
        });
        let view = self.session_view(&session);
        self.rows("chat_sessions")?.push(session);
        Ok((201, view))
    }

    fn list_chat_sessions(&self, query: Option<&str>) -> Outcome {
        let all = match query {
            None => false,
            Some("status=all") => true,
            Some(_) => {
                return Err(refuse(400, "the query does not follow listChatSessions"));
            }
        };
        let sessions = self.doc["chat_sessions"].as_array().into_iter().flatten();
        let listed: Vec<Value> = sessions
            .filter(|s| all || s["status"] == "active")
            .map(|s| self.session_view(s))
            .collect();
        Ok((200, Value::Array(listed)))
    }

    fn send_chat_message(&mut self, id: &str, request: &Request) -> Outcome {
        let at = self.session_at(id).ok_or_else(gone)?;
        let body = json_body(request)?;
        let content = body
            .get("content")
            .and_then(Value::as_str)
            .filter(|c| !c.is_empty())
            .ok_or_else(|| refuse(400, "content is required"))?
            .to_owned();
        let submission = body
            .get("submission_id")
            .and_then(Value::as_str)
            .filter(|s| is_uuid(s))
            .ok_or_else(|| refuse(400, "submission_id must be a UUID"))?
            .to_owned();
        let steer = body.get("steer").and_then(Value::as_bool).unwrap_or(false);
        if self.doc["chat_sessions"][at]["status"] != "active" {
            return Err(refuse(409, "the session is archived"));
        }
        let payload = format!("{content}\u{0}{steer}");
        let key = (id.to_owned(), submission);
        if let Some((first, acceptance)) = self.chat.submissions.get(&key) {
            return if *first == payload {
                Ok((201, acceptance.clone()))
            } else {
                Err(refuse(409, "the submission_id came with another payload"))
            };
        }
        let message_id = self.ids.next_id();
        let created_at = self.chat_stamp();
        let message = json!({"id": message_id, "role": "user", "content": content,
            "quick_actions": [], "failure_reason": null, "created_at": created_at});
        self.rows("chat_sessions")?;
        self.doc["chat_sessions"][at]["messages"]
            .as_array_mut()
            .ok_or_else(|| refuse(500, "the state is malformed"))?
            .push(message);
        let running = self.chat.tasks.get(id).is_some_and(|task| task.running);
        let (task_id, queued, steered) = if running && steer {
            self.finish_turn(id)?;
            (self.queue_task(id, false), false, true)
        } else if let Some(task) = self.chat.tasks.get_mut(id) {
            task.waiting = true;
            (task.id.clone(), true, false)
        } else {
            (self.queue_task(id, false), false, false)
        };
        let mut acceptance = json!({
            "message_id": message_id, "task_id": task_id, "supports_queue": true,
            "queued": queued, "created_at": created_at, "attachment_ids": [],
        });
        if steered {
            acceptance["steered"] = json!(true);
        }
        self.chat
            .submissions
            .insert(key, (payload, acceptance.clone()));
        Ok((201, acceptance))
    }

    fn queue_task(&mut self, session: &str, running: bool) -> String {
        let id = self.ids.next_id();
        self.chat.tasks.insert(
            session.to_owned(),
            Task {
                id: id.clone(),
                running,
                waiting: false,
            },
        );
        id
    }

    fn pending_task(&self, id: &str) -> Outcome {
        self.session_at(id).ok_or_else(gone)?;
        let body = match self.chat.tasks.get(id) {
            Some(task) => json!({
                "task_id": task.id, "status": if task.running { "running" } else { "queued" },
                "created_at": self.doc["clock"], "supports_queue": true, "can_supplement": false,
            }),
            None => json!({"supports_queue": true, "can_supplement": false}),
        };
        Ok((200, body))
    }

    fn chat_page(&mut self, id: &str, query: &str) -> Outcome {
        let at = self.session_at(id).ok_or_else(gone)?;
        let bad = || refuse(400, "the query does not follow listChatMessagesPage");
        let query = pairs(query).ok_or_else(bad)?;
        if query
            .keys()
            .any(|k| !matches!(k.as_str(), "limit" | "before_created_at" | "before_id"))
        {
            return Err(bad());
        }
        let limit = match query.get("limit") {
            None => 50,
            Some(text) => text
                .parse::<usize>()
                .ok()
                .filter(|n| (1..=100).contains(n))
                .ok_or_else(|| refuse(400, "invalid limit"))?,
        };
        let cursor = match (query.get("before_created_at"), query.get("before_id")) {
            (None, None) => None,
            (Some(created), Some(before)) => Some((
                instant(created).ok_or_else(|| refuse(400, "invalid cursor"))?,
                before.clone(),
            )),
            _ => return Err(refuse(400, "invalid cursor")),
        };
        // Chips that arrive late are set at the first read after the reply.
        let late = std::mem::take(&mut self.chat.late);
        let messages = self.doc["chat_sessions"][at]["messages"]
            .as_array_mut()
            .ok_or_else(|| refuse(500, "the state is malformed"))?;
        let mut kept = HashMap::new();
        for (message_id, chips) in late {
            match messages.iter_mut().find(|m| m["id"] == message_id.as_str()) {
                Some(message) => message["quick_actions"] = chips,
                None => {
                    kept.insert(message_id, chips);
                }
            }
        }
        self.chat.late = kept;
        let mut rows: Vec<((i64, u32), String, Value)> = self.doc["chat_sessions"][at]["messages"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|m| {
                let when = instant(m["created_at"].as_str()?)?;
                Some((when, m["id"].as_str()?.to_owned(), m.clone()))
            })
            .collect();
        rows.sort_by(|a, b| (b.0, &b.1).cmp(&(a.0, &a.1)));
        if let Some((when, before)) = &cursor {
            rows.retain(|(at, id, _)| (*at, id) < (*when, before));
        }
        let has_more = rows.len() > limit;
        rows.truncate(limit);
        let next = rows
            .last()
            .filter(|_| has_more)
            .map(|(_, id, m)| json!({"created_at": m["created_at"], "id": id}));
        rows.reverse();
        let page: Vec<Value> = rows.into_iter().map(|(_, _, m)| m).collect();
        let mut body = json!({"messages": page, "limit": limit, "has_more": has_more});
        if let Some(next) = next {
            body["next_cursor"] = next;
        }
        Ok((200, body))
    }

    /// Ends the running turn of `session` with the agent's next scripted reply.
    fn finish_turn(&mut self, session: &str) -> Result<Value, Failure> {
        let at = self.session_at(session).ok_or_else(gone)?;
        if !self
            .chat
            .tasks
            .get(session)
            .is_some_and(|task| task.running)
        {
            return Err(refuse(409, "no running turn"));
        }
        let agent = self.doc["chat_sessions"][at]["agent_id"]
            .as_str()
            .unwrap_or_default()
            .to_owned();
        let used = self.chat.used.entry(agent.clone()).or_insert(0);
        let step = self.doc["chat_scripts"][&agent]
            .as_array()
            .and_then(|steps| steps.get(*used))
            .cloned();
        *used += 1;
        let step =
            step.unwrap_or_else(|| json!({"content": "", "failure_reason": "script exhausted"}));
        let message_id = self.ids.next_id();
        let message = json!({
            "id": message_id, "role": "assistant", "content": step["content"],
            "quick_actions": step.get("quick_actions").cloned().unwrap_or_else(|| json!([])),
            "failure_reason": step.get("failure_reason").cloned().unwrap_or(Value::Null),
            "created_at": self.chat_stamp(),
        });
        if let Some(after) = step.get("quick_actions_after") {
            self.chat.late.insert(message_id, after.clone());
        }
        self.doc["chat_sessions"][at]["messages"]
            .as_array_mut()
            .ok_or_else(|| refuse(500, "the state is malformed"))?
            .push(message.clone());
        let waiting = self
            .chat
            .tasks
            .remove(session)
            .is_some_and(|task| task.waiting);
        if waiting {
            self.queue_task(session, false);
        }
        Ok(message)
    }

    /// `POST /_emulator/chat/sessions/{id}/finish`.
    pub(super) fn finish_chat_turn(&mut self, session: &str) -> Outcome {
        // A queued task becomes running at the first request after it was queued.
        for task in self.chat.tasks.values_mut() {
            task.running = true;
        }
        Ok((200, self.finish_turn(session)?))
    }

    /// `POST /_emulator/runtimes/{id}/owner`.
    pub(super) fn set_runtime_owner(&mut self, id: &str, request: &Request) -> Outcome {
        let body = json_body(request)?;
        let owner = match body.get("owner_id") {
            Some(Value::Null) => Value::Null,
            Some(Value::String(owner)) if is_uuid(owner) => json!(owner),
            _ => return Err(refuse(400, "owner_id must be a UUID or null")),
        };
        let runtime = self
            .row("runtimes", id)
            .ok_or_else(|| refuse(404, "runtime not found"))?;
        runtime["owner_id"] = owner;
        Ok((200, runtime.clone()))
    }
}

#[cfg(test)]
mod tests {
    use super::{decode, instant};

    #[test]
    fn instants_compare_across_fractions_and_zones() {
        assert!(instant("2026-12-08T10:00:00Z") < instant("2026-12-08T10:00:00.000000001Z"));
        assert_eq!(
            instant("2026-12-08T10:00:00Z"),
            instant("2026-12-08T11:00:00+01:00")
        );
        assert_eq!(instant("1970-01-01T00:00:00Z"), Some((0, 0)));
        assert_eq!(instant("2000-03-01T00:00:00Z"), Some((951_868_800, 0)));
        assert_eq!(instant("not a time"), None);
    }

    #[test]
    fn query_values_are_percent_decoded() {
        assert_eq!(
            decode("2026-12-08T10%3A00%3A01.5%2B00%3A00").as_deref(),
            Some("2026-12-08T10:00:01.5+00:00")
        );
        assert_eq!(decode("%zz"), None);
    }
}
