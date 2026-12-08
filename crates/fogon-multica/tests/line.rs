//! Contract tests of `RunMessageSource` against a simulated Multica that follows
//! `.fogon/contracts/multica.yaml` 1.6.0 (`listTaskMessages`, `work_dir` of `listIssueRuns`).
//! Never a real Multica.

#![allow(clippy::expect_used, clippy::unwrap_used)] // test code may panic

mod support;

use std::time::{Duration, Instant};

use fogon_core::factory::domain::RemoteId;
use fogon_core::line::application::{LineError, RunMessageSource};
use fogon_multica::MulticaOrchestrator;
use support::{Body, Reply, Server};

const WORKSPACE: &str = "fogondev";
const RUN: &str = "cccccccc-cccc-4ccc-8ccc-cccccccccccc";
const OTHER_RUN: &str = "dddddddd-dddd-4ddd-8ddd-dddddddddddd";
const ISSUE: &str = "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa";

fn adapter(url: &str) -> MulticaOrchestrator {
    MulticaOrchestrator::new(url, "a-token", WORKSPACE).expect("valid configuration")
}

fn id(value: &str) -> RemoteId {
    RemoteId::new(value).expect("valid ID")
}

#[tokio::test]
async fn ac29a_a_full_payload_gives_only_the_listed_fields() {
    let server = Server::start(|_| {
        Reply::json(
            200,
            r#"[
              {"task_id":"t","issue_id":"i","seq":2,"type":"tool_use","tool":"Edit","call_id":"call-1",
               "content":"CONTENT-MARKER","output":"OUTPUT-MARKER","output_truncated":false,
               "created_at":"2026-12-08T06:00:00.123456789Z",
               "input":{"file_path":"src/a.rs","old_string":"INPUT-MARKER","command":"cargo test"}},
              {"task_id":"t","seq":1,"type":"text","content":"CONTENT-MARKER"},
              {"task_id":"t","seq":3,"type":"error","content":"CONTENT-MARKER"}
            ]"#,
        )
    });
    let messages = adapter(&server.url)
        .run_messages(&id(RUN), 0)
        .await
        .expect("messages");
    let seqs: Vec<u64> = messages.iter().map(|m| m.seq).collect();
    assert_eq!(seqs, [1, 2, 3]);
    let edit = &messages[1];
    assert_eq!(edit.kind, "tool_use");
    assert_eq!(edit.tool.as_deref(), Some("Edit"));
    assert!(edit.at.is_some());
    assert_eq!(
        edit.path.as_ref().map(|f| f.text.as_str()),
        Some("src/a.rs")
    );
    assert_eq!(
        edit.command.as_ref().map(|f| f.text.as_str()),
        Some("cargo test")
    );
    let shown = format!("{messages:?}");
    for marker in ["CONTENT-MARKER", "OUTPUT-MARKER", "INPUT-MARKER", "call-1"] {
        assert!(!shown.contains(marker), "{marker}");
    }
    let sent = &server.requests()[0];
    assert_eq!(sent.method, "GET");
    assert_eq!(sent.path, format!("/api/tasks/{RUN}/messages?since=0"));
    assert_eq!(sent.header("x-workspace-slug"), Some(WORKSPACE));
}

#[tokio::test]
async fn ac31b_since_is_sent_and_out_of_order_or_repeated_messages_come_back_sorted_once() {
    let server = Server::start(|_| {
        Reply::json(
            200,
            r#"[{"seq":9,"type":"text"},{"seq":4,"type":"text"},{"seq":9,"type":"text"},
                {"seq":5,"type":"text"},{"seq":8,"type":"text"}]"#,
        )
    });
    let messages = adapter(&server.url)
        .run_messages(&id(RUN), 4)
        .await
        .expect("messages");
    let seqs: Vec<u64> = messages.iter().map(|m| m.seq).collect();
    assert_eq!(seqs, [5, 8, 9]);
    assert_eq!(
        server.requests()[0].path,
        format!("/api/tasks/{RUN}/messages?since=4")
    );
}

#[tokio::test]
async fn ac31b_big_texts_are_read_within_the_cap_and_not_kept() {
    let big = "x".repeat(4 * 1024 * 1024);
    let body = format!(
        r#"[{{"seq":1,"type":"tool_use","tool":"Read","content":"{big}","output":"{big}","input":{{"file_path":"a.rs"}}}}]"#
    );
    let server = Server::start(move |_| Reply::json(200, &body));
    let messages = adapter(&server.url)
        .run_messages(&id(RUN), 0)
        .await
        .expect("messages");
    assert_eq!(messages.len(), 1);
    assert!(format!("{messages:?}").len() < 1024);
}

#[tokio::test]
async fn ac31b_a_404_is_not_found_and_other_failures_are_failed() {
    let server = Server::start(|request| {
        if request.path.contains(OTHER_RUN) {
            Reply::json(500, "{\"error\":\"boom\"}")
        } else {
            Reply::json(404, "{\"error\":\"task not found\"}")
        }
    });
    let orchestrator = adapter(&server.url);
    assert_eq!(
        orchestrator.run_messages(&id(RUN), 0).await,
        Err(LineError::NotFound)
    );
    assert_eq!(
        orchestrator.run_messages(&id(OTHER_RUN), 0).await,
        Err(LineError::Failed)
    );
    assert_eq!(
        orchestrator.run_messages(&id("not-a-uuid"), 0).await,
        Err(LineError::Failed)
    );
    assert_eq!(server.requests().len(), 2, "a bad run ID sends nothing");
}

#[tokio::test]
async fn ac31b_a_body_that_never_ends_is_an_error_once_the_cap_is_read() {
    // 40 MiB in 1 MiB chunks, no length: the adapter stops at 32 MiB and drops the connection.
    let chunk = vec![b' '; 1024 * 1024];
    let server = Server::start(move |_| Reply {
        status: 200,
        headers: vec![("Content-Type".into(), "application/json".into())],
        body: Body::Chunked(vec![chunk.clone(); 40]),
        delay: Duration::ZERO,
    });
    let started = Instant::now();
    let result = adapter(&server.url).run_messages(&id(RUN), 0).await;
    assert_eq!(result, Err(LineError::Failed));
    assert!(started.elapsed() < Duration::from_secs(8));
}

#[tokio::test]
async fn the_work_directory_is_the_top_level_one_of_the_matching_run() {
    let server = Server::start(|request| {
        assert_eq!(request.path, format!("/api/issues/{ISSUE}/task-runs"));
        Reply::json(
            200,
            &format!(
                r#"[{{"id":"{OTHER_RUN}","issue_id":"{ISSUE}","work_dir":"/other"}},
                    {{"id":"{RUN}","issue_id":"{ISSUE}","work_dir":"/w/r/x",
                      "result":{{"work_dir":"/from/result"}}}}]"#
            ),
        )
    });
    let orchestrator = adapter(&server.url);
    assert_eq!(
        orchestrator.run_work_dir(&id(ISSUE), &id(RUN)).await,
        Ok(Some("/w/r/x".to_owned()))
    );
    assert_eq!(
        orchestrator
            .run_work_dir(&id(ISSUE), &id("eeeeeeee-eeee-4eee-8eee-eeeeeeeeeeee"))
            .await,
        Ok(None)
    );
}

#[tokio::test]
async fn a_run_without_a_work_directory_has_none_and_a_gone_issue_is_not_found() {
    let server = Server::start(|request| {
        if request.path.contains(ISSUE) {
            Reply::json(
                200,
                &format!(r#"[{{"id":"{RUN}","issue_id":"{ISSUE}","work_dir":null}}]"#),
            )
        } else {
            Reply::json(404, "{\"error\":\"issue not found\"}")
        }
    });
    let orchestrator = adapter(&server.url);
    assert_eq!(
        orchestrator.run_work_dir(&id(ISSUE), &id(RUN)).await,
        Ok(None)
    );
    assert_eq!(
        orchestrator
            .run_work_dir(&id("ffffffff-ffff-4fff-8fff-ffffffffffff"), &id(RUN))
            .await,
        Err(LineError::NotFound)
    );
}
