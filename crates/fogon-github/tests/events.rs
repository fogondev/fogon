//! The poll of a local orchestrator (S13, D159) against a `gh` stand-in: conditional requests with
//! the etag, the events of the feed as trigger events. Nothing here reaches GitHub.

#![allow(clippy::expect_used, clippy::unwrap_used)] // test code may panic

use std::os::unix::fs::PermissionsExt;
use std::path::Path;

use fogon_core::work::application::{RepoEventSource, RepoEvents};
use fogon_github::GhForge;

fn gh(dir: &Path, script: &str) -> GhForge {
    let path = dir.join("gh");
    std::fs::write(&path, format!("#!/bin/sh\n{script}\n")).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    GhForge::new(path).unwrap()
}

const FEED: &str = r#"[
{"id":"102","type":"IssueCommentEvent","actor":{"login":"bo"},"payload":{"action":"created",
 "issue":{"number":7,"title":"It breaks","html_url":"https://github.com/o/r/issues/7","body":"b"},
 "comment":{"html_url":"https://github.com/o/r/issues/7#c1","body":"me too"}}},
{"id":"101","type":"IssuesEvent","actor":{"login":"ana"},"payload":{"action":"opened",
 "issue":{"number":7,"title":"It breaks","html_url":"https://github.com/o/r/issues/7","body":"steps"}}},
{"id":"100","type":"PushEvent","actor":{"login":"ana"},"payload":{}}]"#;

#[tokio::test]
async fn a_fresh_answer_gives_events_and_the_etag_and_a_304_gives_not_modified() {
    let dir = tempfile::tempdir().unwrap();
    let log = dir.path().join("log");
    let script = format!(
        "echo \"$@\" >> {log}\n\
         case \"$*\" in\n\
         *'If-None-Match: \"e1\"'*) echo 'HTTP/2.0 304 Not Modified'; echo 'Etag: \"e1\"'; echo; echo 'gh: HTTP 304' >&2; exit 1;;\n\
         esac\n\
         printf 'HTTP/2.0 200 OK\\r\\nEtag: \"e1\"\\r\\nContent-Type: application/json\\r\\n\\r\\n'\n\
         cat <<'EOF'\n{FEED}\nEOF",
        log = log.display()
    );
    let forge = gh(dir.path(), &script);
    let RepoEvents::Fresh { etag, events } = forge.events("O/r", None).await.unwrap() else {
        panic!("expected events");
    };
    assert_eq!(etag.as_deref(), Some("\"e1\""));
    // The push is not an event of Fogón; the others carry what the webhook would.
    assert_eq!(events.len(), 2);
    let (id, comment) = &events[0];
    assert_eq!((*id, comment.kind.as_str()), (102, "issue_comment"));
    assert_eq!(comment.delivery, "gh-event-102");
    assert_eq!(comment.action.as_deref(), Some("created"));
    assert_eq!(comment.text, "me too");
    assert_eq!(comment.url, "https://github.com/o/r/issues/7#c1");
    let (_, issue) = &events[1];
    assert_eq!(
        (issue.kind.as_str(), issue.sender.as_str(), issue.number),
        ("issues", "ana", Some(7))
    );
    assert_eq!(issue.repo, "o/r");

    let same = forge.events("o/r", etag.as_deref()).await.unwrap();
    assert_eq!(same, RepoEvents::NotModified);
    let text = std::fs::read_to_string(&log).unwrap();
    assert!(
        text.contains("api --method GET -i repos/O/r/events?per_page=100\n"),
        "{text}"
    );
    assert!(
        text.contains("-H If-None-Match: \"e1\" repos/o/r/events?per_page=100\n"),
        "{text}"
    );
}

#[tokio::test]
async fn a_failure_or_a_bad_repository_is_an_error_and_gh_does_not_run_for_the_latter() {
    let dir = tempfile::tempdir().unwrap();
    let marker = dir.path().join("ran");
    let forge = gh(
        dir.path(),
        &format!(
            "touch {}\necho 'gh: HTTP 500' >&2\nexit 1",
            marker.display()
        ),
    );
    assert!(forge.events("o/r", None).await.is_err());
    assert!(marker.exists());
    std::fs::remove_file(&marker).unwrap();
    assert!(forge.events("../r", None).await.is_err());
    assert!(!marker.exists());
}
