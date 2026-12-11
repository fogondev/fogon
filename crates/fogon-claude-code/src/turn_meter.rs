//! The turn meter hook (E-002): after each tool call, one line of context with the number of the
//! call, the tokens used so far and the time since the run started.
//!
//! The numbers come from the session transcript Claude Code points to (`transcript_path` of the
//! hook event), read with the same meter the evals use, so the tokens of a message that appears in
//! several lines count once. A meter must never break a turn: whatever cannot be read gives
//! `None`, and the command prints nothing.

use fogon_core::evals::domain::{MAX_LINE_BYTES, TurnMeter};
use fogon_core::factory::domain::Limits;
use serde_json::Value;

use crate::provider::event_of;

/// The largest transcript read; a bigger one is not measured.
pub const MAX_TRANSCRIPT_BYTES: u64 = 256 * 1024 * 1024;

/// The `transcript_path` of a `PostToolUse` event, when the event is JSON and has one.
#[must_use]
pub fn transcript_path(event: &str) -> Option<String> {
    let value: Value = serde_json::from_str(event).ok()?;
    let path = value.get("transcript_path")?.as_str()?;
    (!path.is_empty()).then(|| path.to_owned())
}

/// With limits, the meter speaks on the first call, on every tenth, and on every call once either
/// number is at [`NEAR_PERCENT`] of its limit: a line after every call is noise the agent learns to
/// skip, and the numbers only matter when they are moving toward a limit. Without limits (the
/// legacy meter of the evals) it speaks after every call.
const CADENCE: u64 = 10;
const NEAR_PERCENT: u64 = 90;
/// Past this share of a limit the run is stopped (`continue: false`): the limit the agent sees is
/// the one it plans around, and the hard stop is only the backstop behind it (D103).
const BACKSTOP_PERCENT: u64 = 120;

/// What the transcript says about a run so far.
struct Used {
    calls: u64,
    tokens: u64,
    seconds: u64,
}

/// The JSON a `PostToolUse` hook prints to add the meter's line to the agent's context, from the
/// text of the transcript, the clock (seconds since the Unix epoch) and the limits of the run. With
/// limits it can also carry `continue: false`, the backstop. `None` when the transcript has no
/// timestamp or no tool call yet, or when the meter has nothing to say on this call.
#[must_use]
pub fn hook_output(transcript: &str, now: u64, limits: Option<Limits>) -> Option<String> {
    let used = measure(transcript, now)?;
    let mut output = serde_json::Map::new();
    let line = match limits {
        None => legacy_line(&used),
        Some(limits) => {
            let percent = percent_of(&used, limits);
            if used.calls != 1 && !used.calls.is_multiple_of(CADENCE) && percent < NEAR_PERCENT {
                return None;
            }
            if percent >= BACKSTOP_PERCENT {
                let reason = format!(
                    "Fogón stopped the run: it is over its limit ({}). The work done so far is kept.",
                    figures(&used, limits)
                );
                output.insert("continue".into(), false.into());
                output.insert("stopReason".into(), reason.into());
            }
            limits_line(&used, limits, percent)
        }
    };
    output.insert(
        "hookSpecificOutput".into(),
        serde_json::json!({"hookEventName": "PostToolUse", "additionalContext": line}),
    );
    serde_json::to_string(&output).ok()
}

fn measure(transcript: &str, now: u64) -> Option<Used> {
    let mut meter = TurnMeter::new("claude");
    let mut started = None;
    for line in transcript.lines().filter(|l| l.len() <= MAX_LINE_BYTES) {
        let Ok(value) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        if started.is_none() {
            started = value
                .get("timestamp")
                .and_then(Value::as_str)
                .and_then(epoch_seconds);
        }
        if let Some(event) = event_of(&value) {
            meter.feed(event);
        }
    }
    let calls = u64::try_from(meter.tool_calls().len())
        .ok()?
        .saturating_add(u64::from(meter.tool_calls_omitted()));
    if calls == 0 {
        return None;
    }
    Some(Used {
        calls,
        tokens: meter.total(),
        seconds: now.saturating_sub(started?),
    })
}

/// The line of the meter without limits.
fn legacy_line(used: &Used) -> String {
    format!(
        "turn meter: tool call {}, {} tokens so far, {} since the run started",
        used.calls,
        grouped(used.tokens),
        duration(used.seconds)
    )
}

/// The highest share of a limit used, in percent.
fn percent_of(used: &Used, limits: Limits) -> u64 {
    let share =
        |used: u64, limit: u64| (limit > 0).then(|| u128::from(used) * 100 / u128::from(limit));
    let tokens = limits.tokens.and_then(|limit| share(used.tokens, limit));
    let time = limits
        .minutes
        .and_then(|minutes| share(used.seconds, minutes.saturating_mul(60)));
    let highest = tokens.max(time).unwrap_or(0);
    u64::try_from(highest).unwrap_or(u64::MAX)
}

/// `tokens 41k of 400k · 12 min of 60`: a number with no limit has no `of`.
fn figures(used: &Used, limits: Limits) -> String {
    let tokens = match limits.tokens {
        Some(limit) => format!("tokens {} of {}", compact(used.tokens), compact(limit)),
        None => format!("tokens {}", compact(used.tokens)),
    };
    let minutes = used.seconds / 60;
    let time = match limits.minutes {
        Some(limit) => format!("{minutes} min of {limit}"),
        None => format!("{minutes} min"),
    };
    format!("{tokens} · {time}")
}

fn limits_line(used: &Used, limits: Limits, percent: u64) -> String {
    let mut line = format!(
        "turn meter: call {} · {}",
        used.calls,
        figures(used, limits)
    );
    if percent >= 100 {
        line.push_str(" · limit reached: wrap up now and say what is done and what is left");
    }
    line
}

/// `41234` as `41k`, `1500` as `1.5k`, `2340000` as `2.3M`.
fn compact(n: u64) -> String {
    let tenths = |unit: u64, suffix: &str| {
        let t = n.saturating_mul(10) / unit;
        if t >= 100 || t.is_multiple_of(10) {
            format!("{}{suffix}", t / 10)
        } else {
            format!("{}.{}{suffix}", t / 10, t % 10)
        }
    };
    match n {
        0..=999 => n.to_string(),
        1_000..=999_999 => tenths(1_000, "k"),
        _ => tenths(1_000_000, "M"),
    }
}

/// `184302` as `184,302`.
fn grouped(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// `45s`, `3m 12s`, `1h 2m 3s`.
fn duration(seconds: u64) -> String {
    let (h, m, s) = (seconds / 3600, seconds % 3600 / 60, seconds % 60);
    match (h, m) {
        (0, 0) => format!("{s}s"),
        (0, _) => format!("{m}m {s}s"),
        _ => format!("{h}h {m}m {s}s"),
    }
}

/// Seconds since the Unix epoch of `YYYY-MM-DDTHH:MM:SS[.fraction]Z`, the timestamps of a transcript.
fn epoch_seconds(text: &str) -> Option<u64> {
    let (date, time) = text.strip_suffix('Z')?.split_once('T')?;
    let mut d = date.split('-').map(|p| p.parse::<i64>().ok());
    let (year, month, day) = (d.next()??, d.next()??, d.next()??);
    let time = time.split_once('.').map_or(time, |(whole, _)| whole);
    let mut t = time.split(':').map(|p| p.parse::<i64>().ok());
    let (hour, minute, second) = (t.next()??, t.next()??, t.next()??);
    if !(1..=12).contains(&month)
        || !(1..=31).contains(&day)
        || hour > 23
        || minute > 59
        || second > 60
    {
        return None;
    }
    // Days from the civil date (Howard Hinnant's algorithm).
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let yoe = year - era * 400;
    let doy = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    u64::try_from(days * 86_400 + hour * 3600 + minute * 60 + second).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `2025-01-02T03:04:05Z`.
    const START: u64 = 1_735_787_045;

    fn assistant(id: &str, tool: &str, input: u64, output: u64, at: &str) -> String {
        serde_json::json!({
            "type": "assistant", "timestamp": at,
            "message": {"id": id, "model": "m", "usage": {
                "input_tokens": input, "output_tokens": output,
                "cache_read_input_tokens": 1000, "cache_creation_input_tokens": 0},
                "content": [{"type": "tool_use", "id": format!("toolu_{tool}"), "name": "Read", "input": {}}]}
        })
        .to_string()
    }

    fn said(output: Option<String>) -> String {
        let value: Value = serde_json::from_str(&output.unwrap()).unwrap();
        assert_eq!(value["hookSpecificOutput"]["hookEventName"], "PostToolUse");
        value["hookSpecificOutput"]["additionalContext"]
            .as_str()
            .unwrap()
            .to_owned()
    }

    #[test]
    fn the_line_has_the_call_the_tokens_and_the_time_since_the_first_entry() {
        let transcript = [
            r#"{"type":"user","timestamp":"2025-01-02T03:04:05.123Z","message":{"content":"hi"}}"#
                .to_owned(),
            assistant("msg_a", "1", 100, 20, "2025-01-02T03:04:10Z"),
            // The same message again with its final output, and another call in it.
            assistant("msg_a", "2", 100, 50, "2025-01-02T03:04:11Z"),
            assistant("msg_b", "3", 10, 5, "2025-01-02T03:05:00Z"),
            "not json".to_owned(),
        ]
        .join("\n");
        // msg_a counts once at its highest (100 + 50 + 1000), msg_b once (10 + 5 + 1000).
        assert_eq!(
            said(hook_output(&transcript, START + 192, None)),
            "turn meter: tool call 3, 2,165 tokens so far, 3m 12s since the run started"
        );
    }

    #[test]
    fn a_transcript_without_a_tool_call_or_a_timestamp_says_nothing() {
        assert_eq!(hook_output("", START, None), None);
        assert_eq!(hook_output("not json\n{}\n", START, None), None);
        let no_calls =
            r#"{"type":"user","timestamp":"2025-01-02T03:04:05Z","message":{"content":"hi"}}"#;
        assert_eq!(hook_output(no_calls, START, None), None);
        let mut no_time = assistant("msg_a", "1", 1, 1, "x");
        no_time = no_time.replace("\"timestamp\":\"x\",", "");
        assert_eq!(hook_output(&no_time, START, None), None);
    }

    #[test]
    fn a_clock_before_the_start_is_zero_seconds() {
        let transcript = assistant("msg_a", "1", 1, 1, "2025-01-02T03:04:05Z");
        assert!(
            said(hook_output(&transcript, 5, None))
                .ends_with("1,002 tokens so far, 0s since the run started")
        );
    }

    /// A session of `calls` tool calls, each message `per_call` tokens, started at `START`.
    fn session(calls: u64, per_call: u64) -> String {
        (1..=calls)
            .map(|n| {
                assistant(
                    &format!("msg_{n}"),
                    &n.to_string(),
                    per_call,
                    0,
                    "2025-01-02T03:04:05Z",
                )
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    #[allow(clippy::unnecessary_wraps)] // the argument of `hook_output` is an option
    fn limits(tokens: Option<u64>, minutes: Option<u64>) -> Option<Limits> {
        Some(Limits { tokens, minutes })
    }

    #[test]
    fn with_limits_the_line_shows_what_was_used_against_them() {
        // One call: 41,000 + 1,000 of cache read = 42,000 tokens; 12 minutes in.
        let line = said(hook_output(
            &session(1, 41_000),
            START + 12 * 60 + 5,
            limits(Some(400_000), Some(60)),
        ));
        assert_eq!(
            line,
            "turn meter: call 1 · tokens 42k of 400k · 12 min of 60"
        );
    }

    #[test]
    fn with_one_limit_the_other_number_is_still_shown_without_a_limit() {
        let tokens_only = said(hook_output(
            &session(1, 500),
            START + 90,
            limits(Some(100_000), None),
        ));
        assert_eq!(
            tokens_only,
            "turn meter: call 1 · tokens 1.5k of 100k · 1 min"
        );
        let time_only = said(hook_output(
            &session(1, 500),
            START + 90,
            limits(None, Some(30)),
        ));
        assert_eq!(time_only, "turn meter: call 1 · tokens 1.5k · 1 min of 30");
    }

    #[test]
    fn it_speaks_on_the_first_call_every_tenth_and_every_call_near_a_limit() {
        let now = START + 60;
        let at = |calls| hook_output(&session(calls, 100), now, limits(Some(400_000), Some(60)));
        assert!(at(1).is_some() && at(10).is_some() && at(20).is_some());
        for quiet in [2, 5, 9, 11, 19] {
            assert_eq!(at(quiet), None, "call {quiet}");
        }
        // 90% of the tokens (360k), or of the minutes (54), makes every call speak.
        let near_tokens = hook_output(&session(3, 119_500), now, limits(Some(400_000), None));
        assert!(said(near_tokens).contains("tokens 361k of 400k"));
        assert!(hook_output(&session(3, 100), START + 55 * 60, limits(None, Some(60))).is_some());
    }

    #[test]
    fn past_a_limit_the_line_says_to_wrap_up_and_a_long_way_past_it_stops_the_run() {
        let over = said(hook_output(
            &session(1, 100_000),
            START + 60,
            limits(Some(100_000), None),
        ));
        assert!(over.contains("limit reached"), "{over}");
        // Over the limit by less than a fifth: the agent is told, nothing is stopped.
        let json = hook_output(
            &session(1, 100_000),
            START + 60,
            limits(Some(100_000), None),
        )
        .unwrap();
        assert!(!json.contains("\"continue\""), "{json}");
        // Over it by a fifth or more: the hard backstop (`continue: false`) with a reason.
        let json: Value = serde_json::from_str(
            &hook_output(
                &session(1, 120_000),
                START + 60,
                limits(Some(100_000), None),
            )
            .unwrap(),
        )
        .unwrap();
        assert_eq!(json["continue"], false);
        let reason = json["stopReason"].as_str().unwrap();
        assert!(reason.contains("tokens 121k of 100k"), "{reason}");
        // The deadline is a backstop too.
        let json: Value = serde_json::from_str(
            &hook_output(&session(1, 10), START + 37 * 60, limits(None, Some(30))).unwrap(),
        )
        .unwrap();
        assert_eq!(json["continue"], false);
        assert!(
            json["stopReason"]
                .as_str()
                .unwrap()
                .contains("37 min of 30")
        );
    }

    #[test]
    fn the_meter_never_talks_about_the_context_window() {
        for now in [START + 60, START + 3600] {
            let line = said(hook_output(
                &session(1, 900_000),
                now,
                limits(Some(1_000_000), Some(30)),
            ));
            let lower = line.to_lowercase();
            assert!(
                !lower.contains("context") && !lower.contains("remaining"),
                "{line}"
            );
        }
    }

    #[test]
    fn a_short_number_is_written_for_a_person() {
        assert_eq!(compact(0), "0");
        assert_eq!(compact(999), "999");
        assert_eq!(compact(1_000), "1k");
        assert_eq!(compact(1_500), "1.5k");
        assert_eq!(compact(41_234), "41k");
        assert_eq!(compact(400_000), "400k");
        assert_eq!(compact(999_999), "999k");
        assert_eq!(compact(1_000_000), "1M");
        assert_eq!(compact(2_340_000), "2.3M");
    }

    #[test]
    fn the_event_gives_the_transcript_path_when_it_has_one() {
        assert_eq!(
            transcript_path(r#"{"hook_event_name":"PostToolUse","transcript_path":"/t/a.jsonl"}"#),
            Some("/t/a.jsonl".to_owned())
        );
        for event in [
            "",
            "[]",
            "{}",
            r#"{"transcript_path":3}"#,
            r#"{"transcript_path":""}"#,
        ] {
            assert_eq!(transcript_path(event), None, "{event:?}");
        }
    }

    #[test]
    fn numbers_and_times_are_written_for_a_person() {
        assert_eq!(grouped(0), "0");
        assert_eq!(grouped(999), "999");
        assert_eq!(grouped(1000), "1,000");
        assert_eq!(grouped(184_302), "184,302");
        assert_eq!(grouped(12_345_678), "12,345,678");
        assert_eq!(duration(0), "0s");
        assert_eq!(duration(59), "59s");
        assert_eq!(duration(192), "3m 12s");
        assert_eq!(duration(3723), "1h 2m 3s");
    }

    #[test]
    fn timestamps_are_read_as_utc() {
        assert_eq!(epoch_seconds("2025-01-02T03:04:05Z"), Some(START));
        assert_eq!(epoch_seconds("2025-01-02T03:04:05.999Z"), Some(START));
        assert_eq!(epoch_seconds("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(epoch_seconds("2024-02-29T00:00:00Z"), Some(1_709_164_800));
        for bad in [
            "",
            "2025-01-02",
            "2025-13-02T03:04:05Z",
            "2025-01-02T03:04:05",
            "x",
        ] {
            assert_eq!(epoch_seconds(bad), None, "{bad:?}");
        }
    }
}
