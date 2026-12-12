//! What a GitHub webhook says, as the [`TriggerEvent`] every adapter of the `Trigger` port
//! produces (D159). Only the kinds the docs list are mapped; any other kind is not an event of
//! Fogón and the route answers `202`.

use fogon_core::work::domain::TriggerEvent;
use serde_json::Value;

fn text(payload: &Value, pointer: &str) -> String {
    payload
        .pointer(pointer)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned()
}

/// The event of a delivery of kind `kind` (the `X-GitHub-Event` header) with this payload, or none
/// for a kind or a payload that does not map: no repository, no action.
pub(crate) fn github_event(kind: &str, delivery: &str, payload: &Value) -> Option<TriggerEvent> {
    let (subject, comment) = match kind {
        "issues" => ("/issue", false),
        "pull_request" => ("/pull_request", false),
        "issue_comment" => ("/issue", true),
        _ => return None,
    };
    let repo = text(payload, "/repository/full_name");
    let action = text(payload, "/action");
    if repo.is_empty() || action.is_empty() {
        return None;
    }
    let (url, body) = if comment {
        (
            text(payload, "/comment/html_url"),
            text(payload, "/comment/body"),
        )
    } else {
        (
            text(payload, &format!("{subject}/html_url")),
            text(payload, &format!("{subject}/body")),
        )
    };
    Some(TriggerEvent {
        delivery: delivery.to_owned(),
        kind: kind.to_owned(),
        action: Some(action),
        repo,
        title: text(payload, &format!("{subject}/title")),
        url,
        number: payload
            .pointer(&format!("{subject}/number"))
            .and_then(Value::as_u64),
        sender: text(payload, "/sender/login"),
        text: body,
    })
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn issues_pull_requests_and_comments_map_and_anything_else_does_not() {
        let issue = json!({
            "action": "opened",
            "issue": {"number": 7, "title": "T", "body": "B", "html_url": "https://x/7"},
            "repository": {"full_name": "acme/web"},
            "sender": {"login": "ana"}
        });
        let event = github_event("issues", "d", &issue).expect("event");
        assert_eq!(event.name(), "issues.opened");
        assert_eq!((event.number, event.text.as_str()), (Some(7), "B"));
        let pr = json!({
            "action": "opened",
            "pull_request": {"number": 9, "title": "P", "body": "PB", "html_url": "https://x/pull/9"},
            "repository": {"full_name": "acme/web"},
            "sender": {"login": "ana"}
        });
        assert_eq!(
            github_event("pull_request", "d", &pr).expect("pr").number,
            Some(9)
        );
        let comment = json!({
            "action": "created",
            "issue": {"number": 7, "title": "T", "html_url": "https://x/7"},
            "comment": {"body": "C", "html_url": "https://x/7#c"},
            "repository": {"full_name": "acme/web"},
            "sender": {"login": "bo"}
        });
        let event = github_event("issue_comment", "d", &comment).expect("comment");
        assert_eq!(
            (event.text.as_str(), event.url.as_str()),
            ("C", "https://x/7#c")
        );
        assert!(github_event("push", "d", &issue).is_none());
        assert!(github_event("issues", "d", &json!({"action": "opened"})).is_none());
        assert!(
            github_event("issues", "d", &json!({"repository": {"full_name": "a/b"}})).is_none()
        );
    }
}
