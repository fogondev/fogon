//! RFC 3339 timestamps and plain dates as Unix milliseconds, without a date crate.

const MS_PER_SECOND: i64 = 1000;
const SECONDS_PER_DAY: i64 = 86_400;

/// Days since 1970-01-01 of a civil date (proleptic Gregorian). Howard Hinnant's algorithm.
fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let year_of_era = year - era * 400;
    let shifted_month = (month + 9) % 12;
    let day_of_year = (153 * shifted_month + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

/// Civil date of a day count since 1970-01-01.
fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let shifted = days + 719_468;
    let era = shifted.div_euclid(146_097);
    let day_of_era = shifted - era * 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_part = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_part + 2) / 5 + 1;
    let month = if month_part < 10 {
        month_part + 3
    } else {
        month_part - 9
    };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    (year, month, day)
}

fn is_leap(year: i64) -> bool {
    (year % 4 == 0 && year % 100 != 0) || year % 400 == 0
}

fn days_in_month(year: i64, month: i64) -> i64 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        _ if is_leap(year) => 29,
        _ => 28,
    }
}

/// `digits` ASCII digits at the start of `text`, and the rest.
fn number(text: &str, digits: usize) -> Option<(i64, &str)> {
    let head = text.get(..digits)?;
    if !head.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    Some((head.parse().ok()?, &text[digits..]))
}

fn expect(text: &str, byte: char) -> Option<&str> {
    text.strip_prefix(byte)
}

/// Parses `YYYY-MM-DD` (00:00 UTC) into Unix milliseconds. Years 1970–9999; impossible dates
/// (`02-30`) are rejected.
#[must_use]
pub fn parse_date(text: &str) -> Option<i64> {
    let (year, rest) = number(text, 4)?;
    let (month, rest) = number(expect(rest, '-')?, 2)?;
    let (day, rest) = number(expect(rest, '-')?, 2)?;
    if !rest.is_empty() || !(1970..=9999).contains(&year) || !(1..=12).contains(&month) {
        return None;
    }
    if !(1..=days_in_month(year, month)).contains(&day) {
        return None;
    }
    Some(days_from_civil(year, month, day) * SECONDS_PER_DAY * MS_PER_SECOND)
}

/// Parses `YYYY-MM-DDTHH:MM:SS[.fraction](Z|±HH:MM)` into Unix milliseconds (UTC). The fraction is
/// truncated to milliseconds; a leap second (`:60`) is rejected.
#[must_use]
pub fn parse_rfc3339(text: &str) -> Option<i64> {
    let (date, rest) = text.split_once(['T', 't'])?;
    let day_start = parse_date(date)?;
    let (hour, rest) = number(rest, 2)?;
    let (minute, rest) = number(expect(rest, ':')?, 2)?;
    let (second, mut rest) = number(expect(rest, ':')?, 2)?;
    if hour > 23 || minute > 59 || second > 59 {
        return None;
    }
    let mut millis = 0;
    if let Some(fraction) = rest.strip_prefix('.') {
        let digits = fraction.bytes().take_while(u8::is_ascii_digit).count();
        if digits == 0 {
            return None;
        }
        let mut padded = fraction[..digits.min(3)].to_owned();
        while padded.len() < 3 {
            padded.push('0');
        }
        millis = padded.parse::<i64>().ok()?;
        rest = &fraction[digits..];
    }
    let offset_seconds = match rest {
        "Z" | "z" => 0,
        _ => {
            let sign = match rest.as_bytes().first()? {
                b'+' => 1,
                b'-' => -1,
                _ => return None,
            };
            let (offset_hour, tail) = number(&rest[1..], 2)?;
            let (offset_minute, tail) = number(expect(tail, ':')?, 2)?;
            if !tail.is_empty() || offset_hour > 23 || offset_minute > 59 {
                return None;
            }
            sign * (offset_hour * 3600 + offset_minute * 60)
        }
    };
    let seconds = hour * 3600 + minute * 60 + second - offset_seconds;
    let total = day_start + seconds * MS_PER_SECOND + millis;
    (total >= 0).then_some(total)
}

/// Formats Unix milliseconds as `YYYY-MM-DDTHH:MM:SSZ` (seconds, UTC). `None` for a negative
/// value or a year after 9999.
#[must_use]
pub fn format_rfc3339(millis: i64) -> Option<String> {
    if millis < 0 {
        return None;
    }
    let seconds = millis / MS_PER_SECOND;
    let (year, month, day) = civil_from_days(seconds / SECONDS_PER_DAY);
    if year > 9999 {
        return None;
    }
    let in_day = seconds % SECONDS_PER_DAY;
    Some(format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        in_day / 3600,
        in_day % 3600 / 60,
        in_day % 60
    ))
}

#[cfg(test)]
mod tests {
    use super::{format_rfc3339, parse_date, parse_rfc3339};

    #[test]
    fn parses_utc_offsets_and_fractions() {
        assert_eq!(parse_rfc3339("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(
            parse_rfc3339("2026-12-06T10:00:00.123456Z"),
            Some(1_796_551_200_123)
        );
        assert_eq!(
            parse_rfc3339("2026-12-06T07:00:00-03:00"),
            parse_rfc3339("2026-12-06T10:00:00Z")
        );
        assert_eq!(
            parse_rfc3339("2026-12-06T10:00:00.5Z"),
            Some(1_796_551_200_500)
        );
    }

    #[test]
    fn rejects_bad_text() {
        for bad in [
            "",
            "2026-02-30T00:00:00Z",
            "2026-13-01T00:00:00Z",
            "1969-12-31T23:59:59Z",
            "2026-12-06 10:00:00Z",
            "2026-12-06T24:00:00Z",
            "2026-12-06T10:00:60Z",
            "2026-12-06T10:00:00",
            "2026-12-06T10:00:00.Z",
            "2026-12-06T10:00:00+0300",
            "2026-12-06T10:00:00Zjunk",
            "\u{1b}[2J",
        ] {
            assert_eq!(parse_rfc3339(bad), None, "{bad:?}");
        }
        assert_eq!(parse_date("2024-02-29"), Some(1_709_164_800_000));
        assert_eq!(parse_date("2025-02-29"), None);
    }

    #[test]
    fn formats_what_it_parses() {
        let millis = parse_rfc3339("2026-12-06T10:20:30Z").expect("parse");
        assert_eq!(
            format_rfc3339(millis).as_deref(),
            Some("2026-12-06T10:20:30Z")
        );
        assert_eq!(format_rfc3339(-1), None);
    }
}
