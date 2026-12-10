//! The turn meter hook (E-002): after each tool call, one line of context with the number of the
//! call, the tokens used so far and the time since the run started.
//!
//! The numbers come from the session transcript Claude Code points to (`transcript_path` of the
//! hook event), read with the same meter the evals use, so the tokens of a message that appears in
//! several lines count once. A meter must never break a turn: whatever cannot be read gives
//! `None`, and the command prints nothing.

use fogon_core::evals::domain::{MAX_LINE_BYTES, TurnMeter};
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

/// The JSON a `PostToolUse` hook prints to add the meter's line to the agent's context, from the
/// text of the transcript and the clock (seconds since the Unix epoch). `None` when the transcript
/// has no timestamp or no tool call yet.
#[must_use]
pub fn hook_output(transcript: &str, now: u64) -> Option<String> {
    let line = meter_line(transcript, now)?;
    serde_json::to_string(&serde_json::json!({
        "hookSpecificOutput": {"hookEventName": "PostToolUse", "additionalContext": line}
    }))
    .ok()
}

fn meter_line(transcript: &str, now: u64) -> Option<String> {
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
    let elapsed = now.saturating_sub(started?);
    Some(format!(
        "turn meter: tool call {calls}, {} tokens so far, {} since the run started",
        grouped(meter.total()),
        duration(elapsed)
    ))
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
            said(hook_output(&transcript, START + 192)),
            "turn meter: tool call 3, 2,165 tokens so far, 3m 12s since the run started"
        );
    }

    #[test]
    fn a_transcript_without_a_tool_call_or_a_timestamp_says_nothing() {
        assert_eq!(hook_output("", START), None);
        assert_eq!(hook_output("not json\n{}\n", START), None);
        let no_calls =
            r#"{"type":"user","timestamp":"2025-01-02T03:04:05Z","message":{"content":"hi"}}"#;
        assert_eq!(hook_output(no_calls, START), None);
        let mut no_time = assistant("msg_a", "1", 1, 1, "x");
        no_time = no_time.replace("\"timestamp\":\"x\",", "");
        assert_eq!(hook_output(&no_time, START), None);
    }

    #[test]
    fn a_clock_before_the_start_is_zero_seconds() {
        let transcript = assistant("msg_a", "1", 1, 1, "2025-01-02T03:04:05Z");
        assert!(
            said(hook_output(&transcript, 5))
                .ends_with("1,002 tokens so far, 0s since the run started")
        );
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
