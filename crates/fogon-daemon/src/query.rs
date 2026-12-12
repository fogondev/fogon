//! The query parameters of `GET /v1/activity` and `GET /v1/stats`. Each value is percent-decoded
//! once (by the extractor), validated as the decoded text and used as exactly that text. A bad
//! parameter is named by a fixed message: the value is never echoed.

use fogon_core::factory::domain::Timestamp;
use fogon_core::metrics::application::ActivityFilter;
use fogon_core::metrics::domain::{ActivityCursor, ActivityStatus, IssueKey};
use fogon_core::shared::domain::{Name, parse_rfc3339};

/// The decoded `name=value` pairs of a query string, in order.
pub(crate) type Pairs = Vec<(String, String)>;

const DEFAULT_LIMIT: usize = 50;
const MAX_LIMIT: usize = 200;
const WEEK_MILLIS: i64 = 7 * 24 * 60 * 60 * 1000;

/// The first value of a parameter; unknown parameters are never looked at.
fn first<'a>(pairs: &'a Pairs, name: &str) -> Option<&'a str> {
    pairs
        .iter()
        .find(|(key, _)| key == name)
        .map(|(_, value)| value.as_str())
}

/// The `workspace` filter of `GET /v1/projects`: a workspace name, or none for every workspace.
///
/// # Errors
/// The fixed message when the value is not a workspace name.
pub(crate) fn workspace(pairs: &Pairs) -> Result<Option<String>, &'static str> {
    first(pairs, "workspace")
        .map(|text| {
            fogon_core::work::domain::WorkspaceName::new(text)
                .map(|name| name.to_string())
                .map_err(|_| "the workspace filter is not valid")
        })
        .transpose()
}

/// `^[A-Z][A-Z0-9]{0,9}-[0-9]{1,7}$`, the contract's pattern (stricter than [`IssueKey`]).
fn issue_key(text: &str) -> Option<IssueKey> {
    let (prefix, number) = text.split_once('-')?;
    let mut letters = prefix.bytes();
    let valid = letters.next().is_some_and(|b| b.is_ascii_uppercase())
        && prefix.len() <= 10
        && letters.all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
        && (1..=7).contains(&number.len())
        && number.bytes().all(|b| b.is_ascii_digit());
    if valid {
        IssueKey::new(text).ok()
    } else {
        None
    }
}

fn limit(text: &str) -> Option<usize> {
    let digits = (1..=3).contains(&text.len()) && text.bytes().all(|b| b.is_ascii_digit());
    digits
        .then(|| text.parse::<usize>().ok())
        .flatten()
        .filter(|value| (1..=MAX_LIMIT).contains(value))
}

/// The filters and the page of `GET /v1/activity`.
///
/// # Errors
/// The fixed message of the first parameter that is not valid.
pub(crate) fn activity(pairs: &Pairs) -> Result<ActivityFilter, &'static str> {
    let agent = first(pairs, "agent")
        .map(|text| {
            text.parse::<Name>()
                .map_err(|_| "the agent filter is not valid")
        })
        .transpose()?;
    let project = project(pairs)?;
    let issue = first(pairs, "issue")
        .map(|text| issue_key(text).ok_or("the issue filter is not valid"))
        .transpose()?;
    let status = first(pairs, "status")
        .map(|text| ActivityStatus::parse(text).ok_or("the status filter is not valid"))
        .transpose()?;
    let time = |name: &str, message: &'static str| {
        first(pairs, name)
            .map(|text| parse_rfc3339(text).map(Timestamp).ok_or(message))
            .transpose()
    };
    let since = time("since", "the since time is not valid")?;
    let until = time("until", "the until time is not valid")?;
    if since
        .zip(until)
        .is_some_and(|(since, until)| since >= until)
    {
        return Err("since must be before until");
    }
    let limit = first(pairs, "limit")
        .map(|text| limit(text).ok_or("the limit is not valid"))
        .transpose()?
        .unwrap_or(DEFAULT_LIMIT);
    let after = first(pairs, "cursor")
        .map(|text| ActivityCursor::parse(text).ok_or("the cursor is not valid"))
        .transpose()?;
    Ok(ActivityFilter {
        agent,
        project,
        issue,
        status,
        since,
        until,
        after,
        limit,
    })
}

/// The `project` filter of `GET /v1/activity` and `GET /v1/stats`: a project name, or none.
///
/// # Errors
/// The fixed message when the value is not a name.
pub(crate) fn project(pairs: &Pairs) -> Result<Option<Name>, &'static str> {
    first(pairs, "project")
        .map(|text| {
            text.parse::<Name>()
                .map_err(|_| "the project filter is not valid")
        })
        .transpose()
}

/// The period of `GET /v1/stats`: `since` defaults to a week before `now`, `until` to `now`.
///
/// # Errors
/// The fixed message when a value is not RFC 3339, `since` is before 1970 or not before `until`.
pub(crate) fn period(
    pairs: &Pairs,
    now: Timestamp,
) -> Result<(Timestamp, Timestamp), &'static str> {
    const BAD: &str = "the period is not valid";
    let time = |name: &str, default: i64| {
        first(pairs, name).map_or(Ok(default), |text| parse_rfc3339(text).ok_or(BAD))
    };
    let until = time("until", now.0)?;
    let since = time("since", now.0.saturating_sub(WEEK_MILLIS))?;
    if since < 0 || since >= until {
        return Err(BAD);
    }
    Ok((Timestamp(since), Timestamp(until)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pairs(query: &[(&str, &str)]) -> Pairs {
        query
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect()
    }

    const UUID: &str = "01a253e9-f3b4-7042-a50c-6c74af0994f7";

    #[test]
    fn ac27d_every_bad_parameter_has_a_fixed_message_that_never_echoes_it() {
        let long = "a".repeat(300);
        let cursor = format!("v2.1.{UUID}");
        let bad = [
            ("limit", "0"),
            ("limit", "201"),
            ("limit", "-1"),
            ("limit", "+5"),
            ("limit", "x"),
            ("limit", ""),
            ("limit", "99999999999999999999"),
            ("status", "cooking"),
            ("issue", "fogo-1"),
            ("issue", "FOGO-12345678"),
            ("issue", "ABCDEFGHIJK-1"),
            ("agent", ""),
            ("agent", "Not A Name"),
            ("since", "2026-12-01"),
            ("until", "yesterday"),
            ("cursor", "abc"),
            ("cursor", "v1.1.x"),
            ("cursor", cursor.as_str()),
            ("cursor", long.as_str()),
        ];
        for (name, value) in bad {
            let message = activity(&pairs(&[(name, value)])).expect_err(value);
            assert!(!message.contains(value) || value.is_empty(), "{message}");
        }
        let skewed = pairs(&[
            ("since", "2026-12-02T00:00:00Z"),
            ("until", "2026-12-01T00:00:00Z"),
        ]);
        assert_eq!(activity(&skewed), Err("since must be before until"));
        let equal = pairs(&[
            ("since", "2026-12-01T00:00:00Z"),
            ("until", "2026-12-01T00:00:00Z"),
        ]);
        assert!(activity(&equal).is_err());
    }

    #[test]
    fn valid_parameters_are_read_once_decoded_and_the_first_value_wins() {
        let filter = activity(&pairs(&[
            ("agent", "developer"),
            ("issue", "FOGO-91"),
            ("status", "waiting_on_you"),
            ("since", "2026-12-01T00:00:00+03:00"),
            ("limit", "200"),
            ("limit", "x"),
            ("unknown", "ignored"),
            ("cursor", &format!("v1.5.{UUID}")),
        ]))
        .expect("valid");
        assert_eq!(filter.limit, 200);
        assert_eq!(filter.status, Some(ActivityStatus::WaitingOnYou));
        assert_eq!(filter.since, Some(Timestamp(1_796_072_400_000)));
        assert!(filter.after.is_some() && filter.until.is_none());
        let none = activity(&pairs(&[])).expect("no parameters");
        assert_eq!(none.limit, 50);
        assert!(none.agent.is_none() && none.after.is_none());
    }

    #[test]
    fn the_stats_period_defaults_to_a_week_and_refuses_what_is_not_a_period() {
        let now = Timestamp(1_796_000_000_000);
        let (since, until) = period(&pairs(&[]), now).expect("default");
        assert_eq!((until, since.0), (now, now.0 - WEEK_MILLIS));
        let given = pairs(&[
            ("since", "2026-12-01T00:00:00Z"),
            ("until", "2026-12-02T00:00:00Z"),
        ]);
        assert_eq!(
            period(&given, now).expect("given").0,
            Timestamp(1_796_083_200_000)
        );
        for bad in [
            pairs(&[("since", "7d")]),
            pairs(&[("since", "2026-12-01")]),
            pairs(&[("since", "x")]),
            pairs(&[("until", "")]),
            pairs(&[("since", "1969-12-31T23:59:59Z")]),
            pairs(&[
                ("since", "2026-12-01T00:00:00Z"),
                ("until", "2026-12-01T00:00:00Z"),
            ]),
        ] {
            assert_eq!(period(&bad, now), Err("the period is not valid"), "{bad:?}");
        }
    }
}
