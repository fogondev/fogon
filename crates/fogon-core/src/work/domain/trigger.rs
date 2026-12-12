//! Triggers (S13, D159): the rule that wakes an agent when something happens outside Fogón. One
//! `Trigger` port with several adapters: an orchestrator with a public URL receives signed GitHub
//! webhooks, a local one polls GitHub with the user's `gh`. Every adapter turns what it sees into a
//! [`TriggerEvent`] and the use case does the rest, so the two paths make the same ticket.

use std::fmt;

use super::agent::AgentName;
use super::error::DomainError;
use super::workspace::{WorkspaceName, is_valid_name};

/// The most repositories and the most events one trigger lists.
pub const MAX_TRIGGER_LIST: usize = 50;
/// The longest a title or a body template is, in characters.
pub const MAX_TEMPLATE_CHARS: usize = 2000;
/// The longest title an event gives a ticket, in characters.
const MAX_EVENT_TITLE_CHARS: usize = 200;
/// The longest text of an event a ticket carries, in characters.
const MAX_EVENT_TEXT_CHARS: usize = 8000;
/// The longest a delivery id is, in bytes.
pub const MAX_DELIVERY_BYTES: usize = 128;

/// The title a trigger gives its tickets when it names none.
pub const DEFAULT_TITLE_TEMPLATE: &str = "{{repo}}: {{title}}";
/// The body a trigger gives its tickets when it names none.
pub const DEFAULT_BODY_TEMPLATE: &str =
    "GitHub {{event}} on {{repo}} by {{sender}}\n{{url}}\n\n{{text}}";

/// The placeholders a template may use.
const PLACEHOLDERS: [&str; 7] = ["repo", "event", "title", "url", "number", "sender", "text"];

/// The name of a trigger, unique within its workspace: the rule of a workspace's name.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TriggerName(String);

impl TriggerName {
    /// Checks a name.
    ///
    /// # Errors
    /// [`DomainError::Invalid`] unless it is 1 to 32 characters of `a-z0-9-` that start with a
    /// letter.
    pub fn new(text: &str) -> Result<Self, DomainError> {
        if is_valid_name(text) {
            Ok(Self(text.to_owned()))
        } else {
            Err(DomainError::Invalid(format!(
                "invalid trigger name: it is 1 to 32 characters of a-z0-9- that start with a letter, got {}",
                crate::shared::domain::quote(text)
            )))
        }
    }

    /// The name as text.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for TriggerName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Where the events of a trigger come from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TriggerSource {
    /// GitHub: a signed webhook, or polling with `gh`.
    Github,
}

impl TriggerSource {
    /// The name stored and written in YAML.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Github => "github",
        }
    }

    /// Reads a name.
    ///
    /// # Errors
    /// [`DomainError::Unknown`] for any other.
    pub fn parse(name: &str) -> Result<Self, DomainError> {
        match name {
            "github" => Ok(Self::Github),
            other => Err(DomainError::Unknown {
                kind: "trigger source",
                name: crate::shared::domain::quote(other),
            }),
        }
    }
}

/// Something that happened outside Fogón, in the shape every adapter produces.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TriggerEvent {
    /// The id of the delivery: the same one never makes two tickets (GitHub's
    /// `X-GitHub-Delivery`, or the id of the event a poll saw).
    pub delivery: String,
    /// The kind, as the source names it (`issues`, `pull_request`, `issue_comment`).
    pub kind: String,
    /// The action within the kind (`opened`, `created`), when it has one.
    pub action: Option<String>,
    /// The repository, `owner/name`.
    pub repo: String,
    /// The title of the issue or pull request.
    pub title: String,
    /// The page of the event.
    pub url: String,
    /// The number of the issue or pull request.
    pub number: Option<u64>,
    /// Who did it.
    pub sender: String,
    /// The text the event carries (the body of the issue, the comment). Untrusted: anybody who can
    /// open an issue wrote it.
    pub text: String,
}

impl TriggerEvent {
    /// `kind` or `kind.action`.
    #[must_use]
    pub fn name(&self) -> String {
        self.action.as_ref().map_or_else(
            || self.kind.clone(),
            |action| format!("{}.{action}", self.kind),
        )
    }

    /// Fills a template with this event. A placeholder is `{{name}}`; the templates a trigger keeps
    /// only use the known ones (see [`Trigger::new`]).
    #[must_use]
    pub fn render(&self, template: &str) -> String {
        let number = self.number.map_or_else(String::new, |n| n.to_string());
        let value = |name: &str| -> Option<String> {
            Some(match name {
                "repo" => self.repo.clone(),
                "event" => self.name(),
                "title" => one_line(&self.title, MAX_EVENT_TITLE_CHARS),
                "url" => self.url.clone(),
                "number" => number.clone(),
                "sender" => self.sender.clone(),
                "text" => clipped(&self.text, MAX_EVENT_TEXT_CHARS),
                _ => return None,
            })
        };
        // One pass: a value that looks like a placeholder is never expanded again.
        let mut out = String::new();
        let mut rest = template;
        while let Some(start) = rest.find("{{") {
            out.push_str(&rest[..start]);
            let after = &rest[start + 2..];
            if let Some((end, filled)) = after
                .find("}}")
                .and_then(|end| value(&after[..end]).map(|v| (end, v)))
            {
                out.push_str(&filled);
                rest = &after[end + 2..];
            } else {
                out.push_str("{{");
                rest = after;
            }
        }
        out.push_str(rest);
        out
    }
}

fn clipped(text: &str, max: usize) -> String {
    text.chars().take(max).collect()
}

fn one_line(text: &str, max: usize) -> String {
    clipped(text.lines().next().unwrap_or_default().trim(), max)
}

/// Whether `text` is a delivery id that is safe to keep: 1 to 128 printable ASCII bytes.
#[must_use]
pub fn is_delivery_id(text: &str) -> bool {
    (1..=MAX_DELIVERY_BYTES).contains(&text.len()) && text.bytes().all(|b| b.is_ascii_graphic())
}

/// A rule that wakes an agent: when `events` happen in `repos`, a ticket is made in `project` for
/// `agent`, with a title and a body filled from the event.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Trigger {
    /// The workspace.
    pub workspace: WorkspaceName,
    /// The name.
    pub name: TriggerName,
    /// Where the events come from.
    pub source: TriggerSource,
    /// The agent that takes the ticket.
    pub agent: AgentName,
    /// The project the ticket belongs to.
    pub project: String,
    /// The repositories it listens to, `owner/name` in lowercase; none means every repository the
    /// source sends.
    pub repos: Vec<String>,
    /// The events it reacts to: a kind (`issues`) or a kind and an action (`issues.opened`). An
    /// event that is not listed is ignored.
    pub events: Vec<String>,
    /// The ticket title, with `{{placeholders}}`.
    pub title: String,
    /// The ticket description, with `{{placeholders}}`.
    pub body: String,
    /// When it was created, Unix milliseconds.
    pub created_at: i64,
}

impl Trigger {
    /// Checks and normalizes a trigger: repositories are lowercased, an empty title or body takes the
    /// default.
    ///
    /// # Errors
    /// [`DomainError::Invalid`] for no events, a malformed event or repository, too many entries, a
    /// template that is too long or names a placeholder that does not exist.
    #[allow(clippy::too_many_arguments)] // the fields of a trigger, set once
    pub fn new(
        workspace: WorkspaceName,
        name: TriggerName,
        source: TriggerSource,
        agent: AgentName,
        project: &str,
        repos: &[String],
        events: &[String],
        title: &str,
        body: &str,
        created_at: i64,
    ) -> Result<Self, DomainError> {
        if events.is_empty() {
            return Err(DomainError::Invalid(
                "a trigger needs at least one event, for example issues.opened".to_owned(),
            ));
        }
        if events.len() > MAX_TRIGGER_LIST || repos.len() > MAX_TRIGGER_LIST {
            return Err(DomainError::Invalid(format!(
                "a trigger lists at most {MAX_TRIGGER_LIST} events and {MAX_TRIGGER_LIST} repositories"
            )));
        }
        let mut events: Vec<String> = events.iter().map(|e| e.trim().to_owned()).collect();
        for event in &events {
            check_event(event)?;
        }
        events.sort();
        events.dedup();
        let mut repos: Vec<String> = repos.iter().map(|r| r.trim().to_lowercase()).collect();
        for repo in &repos {
            check_repo(repo)?;
        }
        repos.sort();
        repos.dedup();
        let title = if title.trim().is_empty() {
            DEFAULT_TITLE_TEMPLATE
        } else {
            title
        };
        let body = if body.trim().is_empty() {
            DEFAULT_BODY_TEMPLATE
        } else {
            body
        };
        check_template("title", title)?;
        check_template("body", body)?;
        if project.trim().is_empty() {
            return Err(DomainError::Invalid("a trigger needs a project".to_owned()));
        }
        Ok(Self {
            workspace,
            name,
            source,
            agent,
            project: project.to_owned(),
            repos,
            events,
            title: title.to_owned(),
            body: body.to_owned(),
            created_at,
        })
    }

    /// Whether the trigger reacts to this event: its repository is listed (or none is) and its kind,
    /// or kind and action, is.
    #[must_use]
    pub fn matches(&self, event: &TriggerEvent) -> bool {
        let repo = event.repo.to_lowercase();
        (self.repos.is_empty() || self.repos.contains(&repo))
            && self
                .events
                .iter()
                .any(|listed| *listed == event.kind || *listed == event.name())
    }
}

fn check_event(event: &str) -> Result<(), DomainError> {
    let word = |part: &str| {
        !part.is_empty()
            && part
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
    };
    let mut parts = event.split('.');
    let ok =
        parts.next().is_some_and(word) && parts.next().is_none_or(word) && parts.next().is_none();
    if ok {
        Ok(())
    } else {
        Err(DomainError::Invalid(format!(
            "invalid event {}: write a kind or a kind and an action, like issues or issues.opened",
            crate::shared::domain::quote(event)
        )))
    }
}

fn check_repo(repo: &str) -> Result<(), DomainError> {
    let part = |p: &str| {
        !p.is_empty()
            && p.len() <= 100
            // `.` and `..` would walk the API path the poller builds.
            && !p.bytes().all(|b| b == b'.')
            && p.bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
    };
    let mut parts = repo.split('/');
    let ok =
        parts.next().is_some_and(part) && parts.next().is_some_and(part) && parts.next().is_none();
    if ok {
        Ok(())
    } else {
        Err(DomainError::Invalid(format!(
            "invalid repository {}: write owner/name",
            crate::shared::domain::quote(repo)
        )))
    }
}

fn check_template(what: &str, template: &str) -> Result<(), DomainError> {
    if template.chars().count() > MAX_TEMPLATE_CHARS {
        return Err(DomainError::Invalid(format!(
            "the {what} template is at most {MAX_TEMPLATE_CHARS} characters"
        )));
    }
    let mut rest = template;
    while let Some(start) = rest.find("{{") {
        let after = &rest[start + 2..];
        let Some(end) = after.find("}}") else {
            return Err(DomainError::Invalid(format!(
                "the {what} template has an unclosed {{{{"
            )));
        };
        let name = &after[..end];
        if !PLACEHOLDERS.contains(&name) {
            return Err(DomainError::Invalid(format!(
                "the {what} template names {{{{{name}}}}}: use one of {}",
                PLACEHOLDERS.join(", ")
            )));
        }
        rest = &after[end + 2..];
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn trigger(repos: &[&str], events: &[&str]) -> Trigger {
        Trigger::new(
            WorkspaceName::default(),
            TriggerName::new("issues").expect("name"),
            TriggerSource::Github,
            AgentName::new("dev").expect("agent"),
            "chk",
            &repos.iter().map(|r| (*r).to_owned()).collect::<Vec<_>>(),
            &events.iter().map(|e| (*e).to_owned()).collect::<Vec<_>>(),
            "",
            "",
            1,
        )
        .expect("trigger")
    }

    #[test]
    fn a_repository_part_made_only_of_dots_is_refused() {
        for repo in ["../x", "acme/..", "./x", "acme/...", "acme/.x/y"] {
            let made = Trigger::new(
                WorkspaceName::default(),
                TriggerName::new("issues").expect("name"),
                TriggerSource::Github,
                AgentName::new("dev").expect("agent"),
                "chk",
                &[repo.to_owned()],
                &["issues".to_owned()],
                "",
                "",
                1,
            );
            assert!(made.is_err(), "{repo}");
        }
        // A name with dots inside is a real repository name.
        let _ = trigger(&["acme/site.io", "acme/.github"], &["issues"]);
    }

    fn event(repo: &str, kind: &str, action: Option<&str>) -> TriggerEvent {
        TriggerEvent {
            delivery: "d1".to_owned(),
            kind: kind.to_owned(),
            action: action.map(str::to_owned),
            repo: repo.to_owned(),
            title: "It breaks\nsecond line".to_owned(),
            url: "https://github.com/acme/web/issues/7".to_owned(),
            number: Some(7),
            sender: "ana".to_owned(),
            text: "steps".to_owned(),
        }
    }

    #[test]
    fn a_trigger_reacts_to_the_listed_kind_or_kind_and_action_in_the_listed_repos() {
        let t = trigger(&["Acme/Web"], &["issues.opened", "pull_request"]);
        assert_eq!(t.repos, vec!["acme/web".to_owned()]);
        assert!(t.matches(&event("acme/web", "issues", Some("opened"))));
        assert!(t.matches(&event("ACME/web", "pull_request", Some("closed"))));
        assert!(!t.matches(&event("acme/web", "issues", Some("closed"))));
        assert!(!t.matches(&event("acme/api", "issues", Some("opened"))));
        assert!(trigger(&[], &["issues"]).matches(&event("any/repo", "issues", None)));
    }

    #[test]
    fn a_trigger_without_events_or_with_a_bad_event_repo_or_template_is_refused() {
        let make = |repos: &[&str], events: &[&str], title: &str| {
            Trigger::new(
                WorkspaceName::default(),
                TriggerName::new("t").expect("name"),
                TriggerSource::Github,
                AgentName::new("dev").expect("agent"),
                "chk",
                &repos.iter().map(|r| (*r).to_owned()).collect::<Vec<_>>(),
                &events.iter().map(|e| (*e).to_owned()).collect::<Vec<_>>(),
                title,
                "",
                1,
            )
        };
        assert!(make(&[], &[], "").is_err());
        assert!(make(&[], &["Issues"], "").is_err());
        assert!(make(&[], &["issues.opened.x"], "").is_err());
        assert!(make(&["no-slash"], &["issues"], "").is_err());
        assert!(make(&["a/b/c"], &["issues"], "").is_err());
        assert!(make(&[], &["issues"], "{{nope}}").is_err());
        assert!(make(&[], &["issues"], "{{title").is_err());
        assert!(make(&[], &["issues"], "{{repo}} {{number}}").is_ok());
    }

    #[test]
    fn rendering_fills_the_placeholders_and_keeps_the_title_to_one_line() {
        let e = event("acme/web", "issues", Some("opened"));
        assert_eq!(e.render("{{repo}}: {{title}}"), "acme/web: It breaks");
        assert_eq!(
            e.render("{{event}} #{{number}} by {{sender}} {{url}} {{text}}"),
            "issues.opened #7 by ana https://github.com/acme/web/issues/7 steps"
        );
    }

    #[test]
    fn a_delivery_id_is_short_printable_ascii() {
        assert!(is_delivery_id("72d3162e-cc78-11e3-81ab-4c9367dc0958"));
        assert!(!is_delivery_id(""));
        assert!(!is_delivery_id("has space"));
        assert!(!is_delivery_id(&"a".repeat(129)));
    }
}
