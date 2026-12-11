//! Contract tests of `ChatPort` against a simulated Multica that follows
//! `.fogon/contracts/multica.yaml` 1.6.1 (the chat routes). Never a real Multica.

#![allow(clippy::expect_used, clippy::unwrap_used)] // test code may panic

mod support;

use fogon_core::chat::application::{AgentState, ChatError, ChatPort, PageToken};
use fogon_core::chat::domain::RemoteRole;
use fogon_core::factory::domain::RemoteId;
use fogon_multica::MulticaOrchestrator;
use support::{Reply, Server};

const TOKEN: &str = "mul_s3cr3t_t0k3n";
const SESSION: &str = "0190f2a4-1b2c-7d3e-8f40-0123456789ab";
const AGENT: &str = "0190f2a4-1b2c-7d3e-8f40-0123456789ac";
const PROJECT: &str = "0190f2a4-1b2c-7d3e-8f40-0123456789ad";
const M1: &str = "0190f2a4-1b2c-7d3e-8f40-000000000001";
const M2: &str = "0190f2a4-1b2c-7d3e-8f40-000000000002";

fn adapter(url: &str) -> MulticaOrchestrator {
    MulticaOrchestrator::new(url, TOKEN, "fogondev").expect("valid configuration")
}

fn id(value: &str) -> RemoteId {
    RemoteId::new(value).expect("valid ID")
}

fn session_json(status: &str) -> String {
    format!(
        "{{\"id\":\"{SESSION}\",\"agent_id\":\"{AGENT}\",\"created_at\":\"2026-12-08T10:00:00Z\",\
         \"status\":\"{status}\",\"creator_id\":\"u1\",\"extra\":1}}"
    )
}

#[tokio::test]
async fn create_sends_the_agent_title_and_project_and_reads_the_session() {
    let server = Server::start(|_| Reply::json(201, &session_json("active")));
    let session = adapter(&server.url)
        .create_session(&id(AGENT), "Fogón · demo", &id(PROJECT))
        .await
        .expect("created");
    assert_eq!(session.id.as_str(), SESSION);
    assert!(session.active);
    assert_eq!(session.creator.as_deref(), Some("u1"));
    let sent = &server.requests()[0];
    assert_eq!(
        (sent.method.as_str(), sent.path.as_str()),
        ("POST", "/api/chat/sessions")
    );
    assert_eq!(sent.header("x-workspace-slug"), Some("fogondev"));
    assert_eq!(
        sent.header("authorization"),
        Some(format!("Bearer {TOKEN}").as_str())
    );
    let body: serde_json::Value = serde_json::from_str(&sent.body).expect("json");
    assert_eq!(body["agent_id"], AGENT);
    assert_eq!(body["title"], "Fogón · demo");
    assert_eq!(body["project_id"], PROJECT);
}

#[tokio::test]
async fn create_maps_statuses_without_copying_the_body() {
    for (status, expected) in [
        (400, ChatError::Rejected),
        (403, ChatError::Rejected),
        (404, ChatError::Rejected),
        (401, ChatError::Unauthorized),
        (500, ChatError::Unavailable),
        (502, ChatError::Unavailable),
    ] {
        let server = Server::start(move |_| Reply::json(status, "{\"error\":\"PRIVATE-MARKER\"}"));
        let error = adapter(&server.url)
            .create_session(&id(AGENT), "t", &id(PROJECT))
            .await
            .expect_err("refused");
        assert_eq!(error, expected, "status {status}");
        assert!(!format!("{error:?} {error}").contains("PRIVATE-MARKER"));
    }
    let down = adapter("http://127.0.0.1:1")
        .create_session(&id(AGENT), "t", &id(PROJECT))
        .await;
    assert_eq!(down, Err(ChatError::Unavailable));
}

#[tokio::test]
async fn sessions_ask_for_all_and_read_the_status() {
    let server = Server::start(|_| {
        Reply::json(
            200,
            &format!(
                "[{},{}]",
                session_json("active"),
                session_json("archived").replace(SESSION, "other-1")
            ),
        )
    });
    let sessions = adapter(&server.url).sessions().await.expect("listed");
    assert_eq!(server.requests()[0].path, "/api/chat/sessions?status=all");
    assert_eq!(sessions.len(), 2);
    assert!(sessions[0].active);
    assert!(!sessions[1].active);
}

#[tokio::test]
async fn a_session_list_over_one_mib_is_refused() {
    let server = Server::start(|_| Reply::json(200, &format!("[\"{}\"]", "a".repeat(1_100_000))));
    assert_eq!(
        adapter(&server.url).sessions().await,
        Err(ChatError::Unavailable)
    );
}

fn message(id: &str, role: &str, at: &str, extra: &str) -> String {
    format!(
        "{{\"id\":\"{id}\",\"role\":\"{role}\",\"content\":\"hi\",\"created_at\":\"{at}\",\
         \"quick_actions\":[{{\"label\":\"Yes\",\"prompt\":\"SECRET-PROMPT\",\"primary\":true}}]{extra}}}"
    )
}

#[tokio::test]
async fn the_first_page_has_no_cursor_and_keeps_only_the_fields_it_reads() {
    let bad_id = message("not-a-uuid", "user", "2026-12-08T10:00:03Z", "");
    let bad_time = message(M2, "user", "yesterday", "");
    let body = format!(
        "{{\"messages\":[{},{},{},{}],\"limit\":50,\"has_more\":true,\
         \"next_cursor\":{{\"created_at\":\"2026-12-08T10:00:01.123456789Z\",\"id\":\"{M1}\"}}}}",
        message(
            M1,
            "assistant",
            "2026-12-08T10:00:01Z",
            ",\"failure_reason\":\"boom\""
        ),
        message(
            "0190f2a4-1b2c-7d3e-8f40-000000000009",
            "system",
            "2026-12-08T10:00:02Z",
            ""
        ),
        bad_id,
        bad_time,
    );
    let server = Server::start(move |_| Reply::json(200, &body));
    let page = adapter(&server.url)
        .messages_page(&id(SESSION), None, 50)
        .await
        .expect("page");
    assert_eq!(
        server.requests()[0].path,
        format!("/api/chat/sessions/{SESSION}/messages/page?limit=50")
    );
    assert_eq!(page.messages.len(), 2, "bad id and bad time are dropped");
    assert_eq!(page.messages[0].role, RemoteRole::Assistant);
    assert_eq!(page.messages[0].quick_actions, vec!["Yes"]);
    assert_eq!(page.messages[0].failure_reason.as_deref(), Some("boom"));
    assert_eq!(page.messages[1].role, RemoteRole::Other);
    assert!(page.older.is_some());
}

#[tokio::test]
async fn an_older_page_sends_the_cursor_back_exactly_and_the_last_page_has_none() {
    let first = Server::start(|_| {
        Reply::json(
            200,
            &format!(
                "{{\"messages\":[],\"has_more\":true,\"next_cursor\":\
                 {{\"created_at\":\"2026-12-08T10:00:01.5+00:00\",\"id\":\"{M1}\"}}}}"
            ),
        )
    });
    let token = adapter(&first.url)
        .messages_page(&id(SESSION), None, 10)
        .await
        .expect("page")
        .older
        .expect("older");
    let last = Server::start(|_| Reply::json(200, "{\"messages\":[],\"has_more\":false}"));
    let page = adapter(&last.url)
        .messages_page(&id(SESSION), Some(&token), 10)
        .await
        .expect("page");
    let path = &last.requests()[0].path;
    assert!(
        path.contains("before_created_at=2026-12-08T10%3A00%3A01.5%2B00%3A00"),
        "{path}"
    );
    assert!(path.contains(&format!("before_id={M1}")), "{path}");
    assert_eq!(page.older, None);
    let bad = adapter(&last.url)
        .messages_page(&id(SESSION), Some(&PageToken("no-separator".into())), 10)
        .await;
    assert_eq!(bad, Err(ChatError::Unavailable));
}

#[tokio::test]
async fn a_403_or_404_on_a_session_path_is_a_gone_session() {
    for status in [403, 404] {
        let server = Server::start(move |_| Reply::status(status));
        let chat = adapter(&server.url);
        assert_eq!(
            chat.messages_page(&id(SESSION), None, 10).await,
            Err(ChatError::SessionGone)
        );
        assert_eq!(
            chat.pending_task(&id(SESSION)).await,
            Err(ChatError::SessionGone)
        );
    }
    // An id that is not plain never reaches a path.
    let server = Server::start(|_| Reply::json(200, "{}"));
    assert_eq!(
        adapter(&server.url).pending_task(&id("../admin")).await,
        Err(ChatError::SessionGone)
    );
    assert!(server.requests().is_empty());
}

#[tokio::test]
async fn a_page_over_four_mib_is_refused() {
    let server = Server::start(|_| {
        Reply::json(
            200,
            &format!("{{\"messages\":[],\"pad\":\"{}\"}}", "a".repeat(4_300_000)),
        )
    });
    assert_eq!(
        adapter(&server.url)
            .messages_page(&id(SESSION), None, 10)
            .await,
        Err(ChatError::Unavailable)
    );
}

#[tokio::test]
async fn pending_task_is_thinking_only_with_a_task_id_and_a_status() {
    let busy = Server::start(|_| {
        Reply::json(
            200,
            "{\"task_id\":\"t1\",\"status\":\"running\",\"supports_queue\":true}",
        )
    });
    let pending = adapter(&busy.url)
        .pending_task(&id(SESSION))
        .await
        .expect("pending");
    assert_eq!(pending.state, AgentState::Thinking);
    assert_eq!(pending.task, Some(id("t1")));
    for idle in [
        "{\"supports_queue\":true,\"can_supplement\":false}",
        "null",
        "{\"task_id\":\"t1\"}",
    ] {
        let server = Server::start(move |_| Reply::json(200, idle));
        let pending = adapter(&server.url)
            .pending_task(&id(SESSION))
            .await
            .expect("pending");
        assert_eq!((pending.state, pending.task), (AgentState::Idle, None));
    }
    assert_eq!(
        busy.requests()[0].path,
        format!("/api/chat/sessions/{SESSION}/pending-task")
    );
}

#[tokio::test]
async fn the_guard_reads_the_user_every_runtime_owner_and_each_agents_runtime() {
    let server = Server::start(|request| match request.path.as_str() {
        "/api/me" => Reply::json(200, "{\"id\":\"human-1\",\"email\":\"x@y.z\"}"),
        "/api/runtimes" => Reply::json(
            200,
            "[{\"id\":\"r1\",\"owner_id\":\"bot-1\",\"name\":\"a\"},\
              {\"id\":\"r2\",\"owner_id\":null},{\"id\":\"r3\",\"owner_id\":\"human-1\"}]",
        ),
        "/api/agents" => Reply::json(
            200,
            "[{\"id\":\"a1\",\"name\":\"agent-one\",\"runtime_id\":\"r1\",\"archived_at\":null},\
              {\"id\":\"a2\",\"name\":\"ghost\",\"runtime_id\":\"missing\",\"archived_at\":null},\
              {\"id\":\"a3\",\"name\":\"old\",\"runtime_id\":\"r3\",\"archived_at\":\"2026-01-01T00:00:00Z\"}]",
        ),
        _ => Reply::status(404),
    });
    let seen = adapter(&server.url)
        .workspace_runtimes()
        .await
        .expect("read");
    assert_eq!(seen.current_user, "human-1");
    assert_eq!(
        seen.runtime_owners,
        vec![Some("bot-1".to_owned()), None, Some("human-1".to_owned())]
    );
    let owners: Vec<_> = seen
        .agents
        .iter()
        .map(|a| (a.name.as_str(), a.runtime_owner.as_deref()))
        .collect();
    assert_eq!(owners, vec![("agent-one", Some("bot-1")), ("ghost", None)]);
}

#[tokio::test]
async fn a_failed_or_capped_guard_read_is_an_error_never_a_short_list() {
    let failing = Server::start(|request| match request.path.as_str() {
        "/api/me" => Reply::json(200, "{\"id\":\"u\"}"),
        _ => Reply::status(500),
    });
    assert_eq!(
        adapter(&failing.url).workspace_runtimes().await,
        Err(ChatError::Unavailable)
    );
    let capped = Server::start(|request| match request.path.as_str() {
        "/api/me" => Reply::json(200, "{\"id\":\"u\"}"),
        "/api/runtimes" => Reply::json(200, &format!("[\"{}\"]", "a".repeat(1_100_000))),
        _ => Reply::json(200, "[]"),
    });
    assert_eq!(
        adapter(&capped.url).workspace_runtimes().await,
        Err(ChatError::Unavailable)
    );
}

const SUBMISSION: &str = "0190f2a4-1b2c-8d3e-8f40-0123456789ee";

#[tokio::test]
async fn send_posts_the_content_steer_and_submission_id_and_reads_the_message_and_task_ids() {
    let server = Server::start(|_| {
        Reply::json(
            201,
            &format!("{{\"message_id\":\"{M1}\",\"task_id\":\"t\",\"queued\":true,\"extra\":[1]}}"),
        )
    });
    let accepted = adapter(&server.url)
        .send(
            &id(SESSION),
            "```yaml\nfogon: note\n```\nhola",
            true,
            SUBMISSION,
        )
        .await
        .expect("sent");
    assert_eq!(accepted.message.as_str(), M1);
    assert_eq!(accepted.task, Some(id("t")));
    let sent = &server.requests()[0];
    assert_eq!(
        (sent.method.as_str(), sent.path.as_str()),
        (
            "POST",
            format!("/api/chat/sessions/{SESSION}/messages").as_str()
        )
    );
    assert_eq!(sent.header("x-workspace-slug"), Some("fogondev"));
    let body: serde_json::Value = serde_json::from_str(&sent.body).expect("json");
    assert_eq!(body["content"], "```yaml\nfogon: note\n```\nhola");
    assert_eq!(body["steer"], true);
    assert_eq!(body["submission_id"], SUBMISSION);
    assert_eq!(body.as_object().unwrap().len(), 3, "no attachment_ids");
}

#[tokio::test]
async fn send_maps_statuses_without_copying_the_body() {
    for (status, expected) in [
        (400, ChatError::Rejected),
        (403, ChatError::SessionGone),
        (404, ChatError::SessionGone),
        (409, ChatError::Conflict),
        (401, ChatError::Unauthorized),
        (500, ChatError::Unavailable),
    ] {
        let server = Server::start(move |_| Reply::json(status, "{\"error\":\"PRIVATE-MARKER\"}"));
        let error = adapter(&server.url)
            .send(&id(SESSION), "x", false, SUBMISSION)
            .await
            .expect_err("refused");
        assert_eq!(error, expected, "status {status}");
        assert!(!format!("{error:?} {error}").contains("PRIVATE-MARKER"));
    }
    // An acceptance without a usable message id cannot be used.
    let odd = Server::start(|_| Reply::json(201, "{\"message_id\":\"../x\"}"));
    assert_eq!(
        adapter(&odd.url)
            .send(&id(SESSION), "x", false, SUBMISSION)
            .await,
        Err(ChatError::Unavailable)
    );
    let down = adapter("http://127.0.0.1:1")
        .send(&id(SESSION), "x", false, SUBMISSION)
        .await;
    assert_eq!(down, Err(ChatError::Unavailable));
}
