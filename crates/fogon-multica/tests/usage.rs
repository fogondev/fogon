//! Contract tests of `UsageSource` against a simulated Multica that follows
//! `.fogon/contracts/multica.yaml` 1.2.0 (`listIssues`, `listIssueRuns`). Never a real Multica.

#![allow(clippy::expect_used, clippy::unwrap_used)] // test code may panic
#![allow(clippy::assert_is_empty)] // `skipped` is a list of warnings, `is_empty` reads best

mod support;

use fogon_core::factory::application::OrchestratorError;
use fogon_core::factory::domain::{RemoteId, Timestamp};
use fogon_core::metrics::application::UsageSource;
use fogon_core::metrics::domain::TokenCounts;
use fogon_multica::MulticaOrchestrator;
use support::{Reply, Server};

const TOKEN: &str = "mul_s3cr3t_t0k3n";
const WORKSPACE: &str = "fogondev";
const WS_ID: &str = "11111111-1111-4111-8111-111111111111";
const PROJECT: &str = "55555555-5555-4555-8555-555555555555";
const ISSUE_1: &str = "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa";
const ISSUE_2: &str = "bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb";
const MARKER: &str = "PRIVATE-MARKER-9f3";

fn adapter(url: &str) -> MulticaOrchestrator {
    MulticaOrchestrator::new(url, TOKEN, WORKSPACE).expect("valid configuration")
}

fn id(value: &str) -> RemoteId {
    RemoteId::new(value).expect("valid ID")
}

fn workspaces() -> Reply {
    Reply::json(
        200,
        &format!("[{{\"id\":\"{WS_ID}\",\"slug\":\"{WORKSPACE}\"}}]"),
    )
}

fn issue_json(issue: &str, key: &str, project: &str) -> String {
    format!(
        "{{\"id\":\"{issue}\",\"identifier\":\"{key}\",\"project_id\":\"{project}\",\"status\":\"in_dev\",\
         \"title\":\"{MARKER}\",\"description\":\"{MARKER}\",\"updated_at\":\"2026-12-06T10:00:00Z\",\
         \"last_activity_at\":null}}"
    )
}

fn run_json(run: &str, issue: &str, usage: &str) -> String {
    format!(
        "{{\"id\":\"{run}\",\"issue_id\":\"{issue}\",\"agent_id\":null,\"status\":\"completed\",\
         \"created_at\":\"2026-12-06T10:00:00Z\",\"started_at\":\"2026-12-06T10:00:01.500Z\",\
         \"completed_at\":null,\"result\":{{\"output\":\"{MARKER}\"}},\
         \"attribution\":{{\"email\":\"{MARKER}@example.com\"}},\"trigger_summary\":\"{MARKER}\",\
         \"usage\":{usage}}}"
    )
}

const USAGE: &str = "[{\"provider\":\"claude\",\"model\":\"claude-sonnet-5-5\",\"input_tokens\":10,\
                     \"output_tokens\":20,\"cache_read_tokens\":30,\"cache_write_tokens\":40,\"cost\":1.5}]";

#[tokio::test]
async fn ac3_issues_are_read_page_after_page_with_the_documented_query() {
    let server = Server::start(|request| {
        if request.path == "/api/workspaces" {
            return workspaces();
        }
        let page = |issues: Vec<String>| {
            Reply::json(
                200,
                &format!("{{\"issues\":[{}],\"total\":3}}", issues.join(",")),
            )
        };
        let query =
            format!("/api/issues?workspace_id={WS_ID}&project_id={PROJECT}&limit=100&offset=");
        match request.path.strip_prefix(query.as_str()) {
            Some("0") => page(vec![
                issue_json(ISSUE_1, "FOGO-1", PROJECT),
                issue_json(ISSUE_2, "FOGO-2", PROJECT),
            ]),
            Some("2") => page(vec![issue_json(
                "cccccccc-cccc-4ccc-8ccc-cccccccccccc",
                "FOGO-3",
                "99999999-9999-4999-8999-999999999999",
            )]),
            _ => Reply::status(404),
        }
    });
    let issues = adapter(&server.url)
        .issues(&id(PROJECT))
        .await
        .expect("issues");
    // The third issue belongs to another project and is ignored.
    let keys: Vec<_> = issues.items.iter().map(|i| i.key.to_string()).collect();
    assert_eq!(keys, ["FOGO-1", "FOGO-2"]);
    assert!(issues.skipped.is_empty());
    // `last_activity_at: null` is stored as `updated_at`.
    assert_eq!(issues.items[0].last_activity_at, issues.items[0].updated_at);
    assert_eq!(issues.items[0].updated_at, Timestamp(1_796_551_200_000));
    let requests = server.requests();
    assert_eq!(
        requests
            .iter()
            .filter(|r| r.path == "/api/workspaces")
            .count(),
        1
    );
    assert!(requests.iter().all(|r| r.method == "GET"));
    assert!(
        requests
            .iter()
            .all(|r| r.header("authorization") == Some(&format!("Bearer {TOKEN}")))
    );
    assert!(
        requests
            .iter()
            .all(|r| r.header("x-workspace-slug") == Some(WORKSPACE))
    );
}

/// Multica's `GET /api/issues` answers `{"issues": [...], "total": N}` and no `has_more`: only its
/// CLI adds `has_more`, `limit` and `offset` to what it prints (FOGO-147 rollout, 2026-12-08).
#[tokio::test]
async fn issues_are_read_from_the_server_shape_without_has_more() {
    let server = Server::start(|request| {
        if request.path == "/api/workspaces" {
            return workspaces();
        }
        let query =
            format!("/api/issues?workspace_id={WS_ID}&project_id={PROJECT}&limit=100&offset=");
        let full: Vec<String> = (0..100)
            .map(|n| {
                issue_json(
                    &format!("aaaaaaaa-aaaa-4aaa-8aaa-{n:012}"),
                    &format!("FOGO-{n}"),
                    PROJECT,
                )
            })
            .collect();
        match request.path.strip_prefix(query.as_str()) {
            // A full first page whose total is larger: more pages follow.
            Some("0") => Reply::json(
                200,
                &format!(
                    "{{\"created_by_user_id\":\"\",\"issues\":[{}],\"total\":150}}",
                    full.join(",")
                ),
            ),
            // The total is trusted only when it is larger than the page, so a full page whose total
            // equals its own length (a failed count) still asks for the next one.
            Some("100") => Reply::json(
                200,
                &format!("{{\"issues\":[{}],\"total\":100}}", full.join(",")),
            ),
            // An empty page ends the walk.
            Some("200") => Reply::json(200, "{\"issues\":[],\"total\":0}"),
            _ => Reply::status(404),
        }
    });
    let issues = adapter(&server.url)
        .issues(&id(PROJECT))
        .await
        .expect("issues");
    assert_eq!(issues.items.len(), 200);
    assert!(issues.skipped.is_empty());
    let offsets: Vec<String> = server
        .requests()
        .iter()
        .filter_map(|r| r.path.split("offset=").nth(1).map(str::to_owned))
        .collect();
    assert_eq!(offsets, ["0", "100", "200"]);
}

#[tokio::test]
async fn a_short_page_without_a_total_ends_the_walk() {
    let server = Server::start(|request| match request.path.as_str() {
        "/api/workspaces" => workspaces(),
        _ => Reply::json(
            200,
            &format!(
                "{{\"issues\":[{}]}}",
                issue_json(ISSUE_1, "FOGO-1", PROJECT)
            ),
        ),
    });
    let issues = adapter(&server.url)
        .issues(&id(PROJECT))
        .await
        .expect("issues");
    assert_eq!(issues.items.len(), 1);
    assert_eq!(
        server
            .requests()
            .iter()
            .filter(|r| r.path.starts_with("/api/issues"))
            .count(),
        1
    );
}

#[tokio::test]
async fn ac3_a_project_without_issues_is_not_an_error() {
    let server = Server::start(|request| match request.path.as_str() {
        "/api/workspaces" => workspaces(),
        _ => Reply::json(200, "{\"issues\":[],\"total\":0}"),
    });
    let issues = adapter(&server.url)
        .issues(&id(PROJECT))
        .await
        .expect("issues");
    assert!(issues.items.is_empty() && issues.skipped.is_empty());
}

#[tokio::test]
async fn more_than_a_thousand_pages_is_an_error() {
    let server = Server::start(|request| match request.path.as_str() {
        "/api/workspaces" => workspaces(),
        _ => Reply::json(
            200,
            &format!(
                "{{\"issues\":[{}],\"total\":1000000000}}",
                issue_json(ISSUE_1, "FOGO-1", PROJECT)
            ),
        ),
    });
    let error = adapter(&server.url)
        .issues(&id(PROJECT))
        .await
        .expect_err("endless");
    assert!(
        matches!(error, OrchestratorError::UnexpectedResponse(ref why) if why.contains("1000 pages")),
        "{error}"
    );
}

#[tokio::test]
async fn ac1_ac7_runs_carry_usage_and_nothing_private() {
    let server = Server::start(|request| {
        if request.path == format!("/api/issues/{ISSUE_1}/task-runs") {
            Reply::json(
                200,
                &format!(
                    "[{}]",
                    run_json("r1111111-1111-4111-8111-111111111111", ISSUE_1, USAGE)
                ),
            )
        } else {
            Reply::status(404)
        }
    });
    let runs = adapter(&server.url).runs(&id(ISSUE_1)).await.expect("runs");
    assert!(runs.skipped.is_empty());
    let run = &runs.items[0];
    assert_eq!(
        run.usage[0].tokens,
        TokenCounts {
            input: 10,
            output: 20,
            cache_read: 30,
            cache_write: 40
        }
    );
    assert_eq!(run.started_at, Some(Timestamp(1_796_551_201_500)));
    assert_eq!(run.completed_at, None);
    assert!(
        !format!("{runs:?}").contains(MARKER),
        "no private field reaches the domain"
    );
}

#[tokio::test]
async fn ac8_invalid_records_are_skipped_with_their_id_and_the_rest_is_kept() {
    let bad_usage = USAGE.replace("\"input_tokens\":10", "\"input_tokens\":-5");
    let huge = USAGE.replace(
        "\"input_tokens\":10",
        "\"input_tokens\":9223372036854775808",
    );
    let server = Server::start(move |_| {
        let bad_time = run_json("r3333333-3333-4333-8333-333333333333", ISSUE_1, USAGE)
            .replace("2026-12-06T10:00:00Z", "yesterday");
        let body = [
            run_json("r1111111-1111-4111-8111-111111111111", ISSUE_1, USAGE),
            run_json("r2222222-2222-4222-8222-222222222222", ISSUE_1, &bad_usage),
            bad_time,
            run_json("r4444444-4444-4444-8444-444444444444", ISSUE_1, &huge),
            run_json("r5555555-5555-4555-8555-555555555555", ISSUE_2, USAGE),
            "{\"nonsense\":true}".to_owned(),
        ];
        Reply::json(200, &format!("[{}]", body.join(",")))
    });
    let runs = adapter(&server.url).runs(&id(ISSUE_1)).await.expect("runs");
    assert_eq!(runs.items.len(), 1);
    assert_eq!(runs.skipped.len(), 5, "{:?}", runs.skipped);
    for needle in ["r2222222", "r3333333", "r4444444", "r5555555", "#5"] {
        assert!(
            runs.skipped.iter().any(|s| s.contains(needle)),
            "{needle} in {:?}",
            runs.skipped
        );
    }
}

#[tokio::test]
async fn an_issue_with_a_control_character_in_its_key_is_skipped() {
    let server = Server::start(|request| match request.path.as_str() {
        "/api/workspaces" => workspaces(),
        _ => Reply::json(
            200,
            &format!(
                "{{\"issues\":[{},{}],\"total\":2}}",
                issue_json(ISSUE_1, "FOGO-1\\u001b[2J", PROJECT),
                issue_json(ISSUE_2, "FOGO-2", PROJECT)
            ),
        ),
    });
    let issues = adapter(&server.url)
        .issues(&id(PROJECT))
        .await
        .expect("issues");
    assert_eq!(issues.items.len(), 1);
    assert_eq!(issues.skipped.len(), 1);
    assert!(!issues.skipped[0].contains('\u{1b}'));
}

#[tokio::test]
async fn ac20_titles_are_escaped_and_cut_and_creation_times_are_read() {
    let hostile = format!("a\\u202eb\\u200bc{}", "x".repeat(300));
    let line = |issue: &str, key: &str, title: &str, created: &str| {
        format!(
            "{{\"id\":\"{issue}\",\"identifier\":\"{key}\",\"project_id\":\"{PROJECT}\",\"status\":\"todo\",\
             \"title\":{title},\"created_at\":{created},\"updated_at\":\"2026-12-06T10:00:00Z\"}}"
        )
    };
    let server = Server::start(move |request| match request.path.as_str() {
        "/api/workspaces" => workspaces(),
        _ => Reply::json(
            200,
            &format!(
                "{{\"issues\":[{},{},{}],\"total\":3}}",
                line(
                    ISSUE_1,
                    "FOGO-1",
                    &format!("\"{hostile}\""),
                    "\"2026-12-06T09:00:00Z\""
                ),
                line(ISSUE_2, "FOGO-2", "null", "null"),
                line(
                    "cccccccc-cccc-4ccc-8ccc-cccccccccccc",
                    "FOGO-3",
                    "\"t\"",
                    "\"yesterday\""
                )
            ),
        ),
    });
    let issues = adapter(&server.url)
        .issues(&id(PROJECT))
        .await
        .expect("issues");
    let title = issues.items[0].title.as_ref().expect("title").as_str();
    assert!(title.starts_with("a<U+202E>b<U+200B>c"));
    assert_eq!(title.chars().count(), 200);
    assert_eq!(
        issues.items[0].created_at,
        Some(Timestamp(1_796_547_600_000))
    );
    assert!(issues.items[1].title.is_none() && issues.items[1].created_at.is_none());
    // A malformed creation time skips that one issue, by its ID, without its title.
    assert_eq!(issues.items.len(), 2);
    assert_eq!(issues.skipped.len(), 1);
    assert!(!issues.skipped[0].contains("\"t\""));
}

#[tokio::test]
async fn repeated_provider_and_model_lines_are_summed() {
    let twice = "[{\"provider\":\"claude\",\"model\":\"m\",\"input_tokens\":1,\"output_tokens\":2,\"cache_read_tokens\":3,\"cache_write_tokens\":4},\
                  {\"provider\":\"claude\",\"model\":\"m\",\"input_tokens\":10,\"output_tokens\":20,\"cache_read_tokens\":30,\"cache_write_tokens\":40}]";
    let server = Server::start(move |_| {
        Reply::json(
            200,
            &format!(
                "[{}]",
                run_json("r1111111-1111-4111-8111-111111111111", ISSUE_1, twice)
            ),
        )
    });
    let runs = adapter(&server.url).runs(&id(ISSUE_1)).await.expect("runs");
    assert_eq!(runs.items[0].usage.len(), 1);
    assert_eq!(
        runs.items[0].usage[0].tokens,
        TokenCounts {
            input: 11,
            output: 22,
            cache_read: 33,
            cache_write: 44
        }
    );
}

#[tokio::test]
async fn null_or_missing_usage_means_no_usage_yet() {
    let server = Server::start(|_| {
        let none = run_json("r1111111-1111-4111-8111-111111111111", ISSUE_1, "null");
        let missing = run_json("r2222222-2222-4222-8222-222222222222", ISSUE_1, "null")
            .replace(",\"usage\":null", "");
        Reply::json(200, &format!("[{none},{missing}]"))
    });
    let runs = adapter(&server.url).runs(&id(ISSUE_1)).await.expect("runs");
    assert_eq!(runs.items.len(), 2);
    assert!(runs.items.iter().all(|r| r.usage.is_empty()));
}

#[tokio::test]
async fn ac10_a_401_is_unauthorized_and_the_token_is_not_in_the_error() {
    let server = Server::start(|_| Reply::status(401));
    let error = adapter(&server.url)
        .runs(&id(ISSUE_1))
        .await
        .expect_err("401");
    assert_eq!(error, OrchestratorError::Unauthorized);
    assert!(!format!("{error:?}").contains(TOKEN));
}

#[tokio::test]
async fn a_404_on_the_runs_of_an_issue_is_not_found() {
    let server = Server::start(|_| Reply::status(404));
    assert_eq!(
        adapter(&server.url).runs(&id(ISSUE_1)).await,
        Err(OrchestratorError::NotFound)
    );
}

#[tokio::test]
async fn an_id_that_is_not_a_uuid_is_refused_before_any_request() {
    let server = Server::start(|_| Reply::status(500));
    let adapter = adapter(&server.url);
    assert!(adapter.runs(&id("../../etc")).await.is_err());
    assert!(adapter.issues(&id("not-a-uuid&x=1")).await.is_err());
    assert!(
        server.requests().is_empty()
            || server
                .requests()
                .iter()
                .all(|r| r.path == "/api/workspaces")
    );
}

#[tokio::test]
async fn a_response_over_8_mib_is_refused() {
    let server =
        Server::start(|_| Reply::json(200, &format!("[\"{}\"]", "x".repeat(9 * 1024 * 1024))));
    let error = adapter(&server.url)
        .runs(&id(ISSUE_1))
        .await
        .expect_err("too large");
    assert!(error.to_string().contains("8 MiB"), "{error}");
}

fn entry(id: &str, action: &str, at: &str, from: &str, to: &str) -> String {
    format!(
        "{{\"id\":\"{id}\",\"type\":\"activity\",\"action\":\"{action}\",\"created_at\":\"{at}\",\
         \"actor_type\":\"agent\",\"actor_id\":\"agent-7\",\
         \"details\":{{\"from\":\"{from}\",\"to\":\"{to}\",\"handoff_note\":\"{MARKER}\"}}}}"
    )
}

fn timeline(truncated: Option<&'static str>, body: String) -> impl Fn(&support::Recorded) -> Reply {
    move |request| {
        assert_eq!(request.path, format!("/api/issues/{ISSUE_1}/timeline"));
        let mut reply = Reply::json(200, &body);
        if let Some(value) = truncated {
            reply
                .headers
                .push(("X-Timeline-Truncated".into(), value.into()));
        }
        reply
    }
}

#[tokio::test]
async fn ac23_ac28_only_status_changes_are_read_and_the_header_says_if_the_log_was_cut() {
    let body = format!(
        "[{},{},{},{{\"id\":\"c1\",\"type\":\"comment\",\"content\":\"{MARKER}\",\"created_at\":\"2026-12-06T10:00:00Z\"}}]",
        entry(
            "a1",
            "status_changed",
            "2026-12-06T10:00:00Z",
            "todo",
            "spec_ready"
        ),
        entry(
            "a2",
            "priority_changed",
            "2026-12-06T10:00:01Z",
            "low",
            "high"
        ),
        entry(
            "a3",
            "status_changed",
            "2026-12-06T10:00:02.250Z",
            "spec_ready",
            "in_dev"
        ),
    );
    let server = Server::start(timeline(None, body.clone()));
    let read = adapter(&server.url)
        .status_changes(&id(ISSUE_1))
        .await
        .expect("timeline");
    assert!(!read.truncated && read.skipped.is_empty());
    let moves: Vec<_> = read
        .changes
        .iter()
        .map(|c| {
            (
                c.id.as_str(),
                c.at.0 % 100_000,
                c.from.as_str(),
                c.to.as_str(),
            )
        })
        .collect();
    assert_eq!(
        moves,
        [
            ("a1", 0, "todo", "spec_ready"),
            ("a3", 2_250, "spec_ready", "in_dev")
        ]
    );
    assert_eq!(
        server.requests().len(),
        1,
        "no query and no workspace lookup"
    );
    assert_eq!(
        server.requests()[0].header("x-workspace-slug"),
        Some(WORKSPACE)
    );
    for (header, cut) in [
        ("activity", true),
        ("activity,comment", true),
        ("comment, activity", true),
        ("comment", false),
        ("", false),
    ] {
        let server = Server::start(timeline(Some(header), body.clone()));
        let read = adapter(&server.url)
            .status_changes(&id(ISSUE_1))
            .await
            .expect("timeline");
        assert_eq!(read.truncated, cut, "{header:?}");
    }
}

#[tokio::test]
async fn invalid_activities_are_skipped_with_their_id_and_private_text_is_never_kept() {
    let body = format!(
        "[{},{},{},{{\"id\":\"a4\",\"type\":\"activity\",\"action\":\"status_changed\",\"created_at\":\"x\"}}]",
        entry("a1", "status_changed", "not a time", "todo", "spec_ready"),
        entry(
            "a2",
            "status_changed",
            "2026-12-06T10:00:00Z",
            "to do",
            "spec_ready"
        ),
        entry(
            "a3",
            "status_changed",
            "2026-12-06T10:00:00Z",
            "todo",
            "spec_ready"
        ),
    );
    let server = Server::start(timeline(None, body));
    let read = adapter(&server.url)
        .status_changes(&id(ISSUE_1))
        .await
        .expect("timeline");
    assert_eq!(read.changes.len(), 1);
    assert_eq!(read.skipped.len(), 3);
    for id in ["a1", "a2", "a4"] {
        assert!(read.skipped.iter().any(|w| w.contains(id)), "{id}");
    }
    assert!(!format!("{read:?}").contains(MARKER));
}

#[tokio::test]
async fn the_timeline_maps_401_404_bad_ids_and_oversized_bodies() {
    let server = Server::start(|_| Reply::status(401));
    assert_eq!(
        adapter(&server.url).status_changes(&id(ISSUE_1)).await,
        Err(OrchestratorError::Unauthorized)
    );
    let server = Server::start(|_| Reply::status(404));
    assert_eq!(
        adapter(&server.url).status_changes(&id(ISSUE_1)).await,
        Err(OrchestratorError::NotFound)
    );
    let server = Server::start(|_| Reply::status(500));
    assert!(
        adapter(&server.url)
            .status_changes(&id("../x"))
            .await
            .is_err()
    );
    assert!(server.requests().is_empty());
}

#[tokio::test]
async fn an_oversized_timeline_skips_that_issue_with_a_warning_and_marks_it_incomplete() {
    let server =
        Server::start(|_| Reply::json(200, &format!("[\"{}\"]", "x".repeat(9 * 1024 * 1024))));
    let read = adapter(&server.url)
        .status_changes(&id(ISSUE_1))
        .await
        .expect("an oversized timeline is not an error");
    assert!(read.changes.is_empty());
    assert!(read.truncated, "the issue is listed as incomplete");
    assert_eq!(read.skipped.len(), 1);
    assert!(read.skipped[0].contains("8 MiB") && read.skipped[0].contains(ISSUE_1));
}

#[tokio::test]
async fn a_skipped_activity_with_escape_sequences_in_its_id_is_printed_escaped() {
    let long = "a".repeat(129);
    let body = format!(
        "[{},{},{}]",
        entry(
            "\\u001b]0;pwned\\u0007\\u202e",
            "status_changed",
            "2026-12-06T10:00:00Z",
            "todo",
            "spec_ready"
        ),
        entry(
            &long,
            "status_changed",
            "2026-12-06T10:00:00Z",
            "todo",
            "spec_ready"
        ),
        entry(
            "0197c3a2-1b2c-7d3e-8f40-516273849abc",
            "status_changed",
            "2026-12-06T10:00:00Z",
            "todo",
            "spec_ready"
        ),
    );
    let server = Server::start(timeline(None, body));
    let read = adapter(&server.url)
        .status_changes(&id(ISSUE_1))
        .await
        .expect("timeline");
    assert_eq!(read.changes.len(), 1, "only the UUID id is kept");
    assert_eq!(read.skipped.len(), 2);
    for warning in &read.skipped {
        assert!(
            !warning.chars().any(|c| c.is_control() || c == '\u{202e}'),
            "{warning:?}"
        );
    }
}

// ---- Who moved and who wrote (D85) ----

#[tokio::test]
async fn the_actor_of_a_status_change_is_kept_and_a_system_move_may_carry_no_id() {
    let body = |id: &str, kind: &str, actor: &str| {
        format!(
            "{{\"id\":\"{id}\",\"type\":\"activity\",\"action\":\"status_changed\",\
             \"created_at\":\"2026-12-06T10:00:00Z\",{actor}\
             \"details\":{{\"from\":\"a\",\"to\":\"b\"}},\"kind\":\"{kind}\"}}"
        )
    };
    let rows = [
        body(
            "a1",
            "x",
            "\"actor_type\":\"member\",\"actor_id\":\"andrew\",",
        ),
        body("a2", "x", "\"actor_type\":\"system\","),
        body("a3", "x", ""),
    ];
    let server = Server::start(timeline(None, format!("[{}]", rows.join(","))));
    let found = adapter(&server.url)
        .status_changes(&id(ISSUE_1))
        .await
        .expect("timeline");
    assert_eq!(
        found.changes.len(),
        3,
        "an unknown actor still counts as a change"
    );
    let kinds: Vec<_> = found
        .actors
        .iter()
        .map(|a| {
            (
                a.change.as_str(),
                a.actor.kind.as_str(),
                a.actor.id.is_some(),
            )
        })
        .collect();
    assert_eq!(kinds, vec![("a1", "member", true), ("a2", "system", false)]);
}

#[tokio::test]
async fn comments_come_as_author_time_and_header_shape_and_never_as_text() {
    let comment = |id: &str, kind: &str, at: &str, content: &str| {
        format!(
            "{{\"id\":\"{id}\",\"author_type\":\"{kind}\",\"author_id\":\"who\",\
             \"content\":\"{content}\",\"created_at\":\"{at}\"}}"
        )
    };
    let fenced = format!("```yaml\\nfogon: handoff\\ntask: FOGO-1\\n```\\n{MARKER}");
    let rows = [
        comment("c1", "agent", "2026-12-06T10:00:00Z", &fenced),
        comment("c2", "agent", "2026-12-06T11:00:00Z", MARKER),
        comment("c3", "member", "2026-12-06T12:00:00Z", MARKER),
    ];
    let server = Server::start(move |request| {
        if request.path.ends_with("/comments?fold=false") {
            return Reply::json(200, &format!("[{}]", rows.join(",")));
        }
        Reply::status(404)
    });
    let found = adapter(&server.url)
        .comments(&id(ISSUE_1))
        .await
        .expect("comments");
    assert!(found.skipped.is_empty(), "{:?}", found.skipped);
    let shapes: Vec<_> = found
        .items
        .iter()
        .map(|c| {
            (
                c.author.kind.as_str(),
                c.shape.as_ref().map(|s| s.state.as_str()),
            )
        })
        .collect();
    assert_eq!(
        shapes,
        vec![
            ("agent", Some("valid")),
            ("agent", Some("missing")),
            ("member", None)
        ]
    );
    assert!(!format!("{found:?}").contains(MARKER), "no text is kept");
}

#[tokio::test]
async fn an_issue_without_a_comment_list_has_no_comments_and_a_cut_list_is_a_warning() {
    let server = Server::start(|_| Reply::status(404));
    let none = adapter(&server.url)
        .comments(&id(ISSUE_1))
        .await
        .expect("comments");
    assert!(none.items.is_empty() && none.skipped.is_empty());
    let cut = Server::start(|_| {
        let mut reply = Reply::json(200, "[]");
        reply
            .headers
            .push(("X-Comments-Truncated".into(), "true".into()));
        reply
    });
    let found = adapter(&cut.url)
        .comments(&id(ISSUE_1))
        .await
        .expect("comments");
    assert_eq!(found.skipped.len(), 1, "{:?}", found.skipped);
    assert!(found.skipped[0].contains("cut"));
}

const RUN_1: &str = "cccccccc-cccc-4ccc-8ccc-cccccccccccc";
const REFUSAL: &str = "PreToolUse:Bash hook error: [/opt/fogon/bin/fogon guard --policy /home/agent/.fogon/roles/chief-of-staff/policy.json]: fogon policy (chief-of-staff): chief-of-staff has not posted a handoff for todo -> spec_ready in this visit of todo";

#[tokio::test]
async fn the_messages_of_a_run_give_counts_and_the_guards_refusals_and_nothing_else() {
    let rows = serde_json::json!([
        {"task_id": RUN_1, "seq": 1, "type": "text", "content": MARKER},
        {"task_id": RUN_1, "seq": 2, "type": "tool_use", "tool": "Bash", "call_id": "c1",
         "input": {"command": MARKER}},
        {"task_id": RUN_1, "seq": 3, "type": "tool_result", "tool": "Bash", "call_id": "c1",
         "output": format!("AWS_SECRET_ACCESS_KEY={MARKER}")},
        {"task_id": RUN_1, "seq": 4, "type": "thinking", "content": MARKER},
        {"task_id": RUN_1, "seq": 5, "type": "tool_use", "tool": "Bash", "call_id": "c2"},
        {"task_id": RUN_1, "seq": 6, "type": "tool_result", "tool": "Bash", "call_id": "c2",
         "output": format!("\"{REFUSAL}\"")},
        {"task_id": RUN_1, "seq": 7, "type": "tool_result", "output": {"not": "a string"}},
    ])
    .to_string();
    let server = Server::start(move |request| {
        if request.path == format!("/api/tasks/{RUN_1}/messages?since=0") {
            return Reply::json(200, &rows);
        }
        Reply::status(404)
    });
    let stats = adapter(&server.url)
        .run_message_stats(&id(RUN_1))
        .await
        .expect("stats");
    assert!(stats.readable);
    assert_eq!((stats.tool_calls, stats.text_messages), (2, 1));
    assert_eq!(stats.refusals.len(), 1);
    let refusal = &stats.refusals[0];
    assert_eq!((refusal.seq, refusal.role.as_str()), (6, "chief-of-staff"));
    assert_eq!(
        refusal.rule,
        "<role> has not posted a handoff for <status> -> <status> in this visit of <status>"
    );
    assert!(
        !format!("{stats:?}").contains(MARKER),
        "no other output is kept"
    );
}

#[tokio::test]
async fn a_run_whose_messages_are_gone_or_whose_id_is_not_a_uuid_is_unreadable() {
    let server = Server::start(|_| Reply::status(404));
    let gone = adapter(&server.url)
        .run_message_stats(&id(RUN_1))
        .await
        .expect("stats");
    assert!(!gone.readable);
    let before = server.requests().len();
    let odd = adapter(&server.url)
        .run_message_stats(&id("not-a-uuid"))
        .await
        .expect("stats");
    assert!(!odd.readable);
    assert_eq!(server.requests().len(), before, "nothing was sent");
}

#[tokio::test]
async fn the_messages_of_a_run_map_401_to_unauthorized_without_the_token() {
    let server = Server::start(|_| Reply::status(401));
    let error = adapter(&server.url)
        .run_message_stats(&id(RUN_1))
        .await
        .expect_err("401");
    assert_eq!(error, OrchestratorError::Unauthorized);
    assert!(!error.to_string().contains(TOKEN));
}
