import type { DateRange } from "@fogon/ui";

/** What a table cell shows for a value the daemon does not have. */
export const MISSING = "—";

/** A formatted value, or the dash when the formatter had nothing to show. */
export function orDash(text: string | null): string {
  return text ?? MISSING;
}

/** `YYYY-MM-DD` as the RFC 3339 instant at its midnight UTC; null when it is not a calendar date. */
export function dayToInstant(day: string): string | null {
  if (!/^\d{4}-\d{2}-\d{2}$/.test(day)) {
    return null;
  }
  const ms = Date.parse(`${day}T00:00:00Z`);
  return Number.isNaN(ms) || new Date(ms).toISOString().slice(0, 10) !== day
    ? null
    : `${day}T00:00:00Z`;
}

/** The day after `YYYY-MM-DD`, or null when it is not a calendar date. */
function nextDay(day: string): string | null {
  const at = dayToInstant(day);
  return at === null ? null : new Date(Date.parse(at) + 86_400_000).toISOString().slice(0, 10);
}

/**
 * A picked range of days as the daemon's `since` and `until`. The picker's range includes its last day; the
 * daemon's `until` excludes its instant, so it is the midnight after the last day (Dec 1 – Dec 4 is until Dec 5).
 * An open end is left out.
 */
export function rangeToParams(range: DateRange): { since?: string; until?: string } {
  const since = range.since === null ? null : dayToInstant(range.since);
  const end = range.until === null ? null : nextDay(range.until);
  const until = end === null ? null : dayToInstant(end);
  return {
    ...(since === null ? {} : { since }),
    ...(until === null ? {} : { until }),
  };
}

/**
 * A period the daemon reports (`since` included, `until` excluded) as the days it covers: the last day is the one
 * before `until` (a period that ends at midnight does not include that day). Null when an end cannot be read.
 */
export function periodToRange(since: unknown, until: unknown): DateRange | null {
  const from = typeof since === "string" ? Date.parse(since) : Number.NaN;
  const to = typeof until === "string" ? Date.parse(until) : Number.NaN;
  if (!Number.isFinite(from) || !Number.isFinite(to) || to <= from) {
    return null;
  }
  const day = (ms: number) => new Date(ms).toISOString().slice(0, 10);
  return { since: day(from), until: day(to - 1) };
}

/** A duration as "5m 30s", "23h 0m" or "2d 3h"; "—" when the daemon has no value. */
export function formatDuration(seconds: unknown): string {
  if (typeof seconds !== "number" || !Number.isFinite(seconds) || seconds < 0) {
    return "—";
  }
  const s = Math.floor(seconds);
  if (s < 60) {
    return `${s}s`;
  }
  if (s < 3600) {
    return `${Math.floor(s / 60)}m ${s % 60}s`;
  }
  if (s < 86400) {
    return `${Math.floor(s / 3600)}h ${Math.floor((s % 3600) / 60)}m`;
  }
  return `${Math.floor(s / 86400)}d ${Math.floor((s % 86400) / 3600)}h`;
}

/** A count with thousands separators; "—" when missing. */
export function formatCount(n: unknown): string {
  return typeof n === "number" && Number.isFinite(n) ? n.toLocaleString("en-US") : "—";
}

/** Millionths of a US dollar as "$0.0009"; "—" when the cost is unknown. */
export function formatCost(micros: unknown): string {
  return typeof micros === "number" && Number.isFinite(micros)
    ? `$${(micros / 1_000_000).toFixed(4)}`
    : "—";
}
