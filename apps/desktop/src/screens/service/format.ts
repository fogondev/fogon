/** Compact durations for the service board: "45s", "10m", "3h", "2d" (the largest unit that fits). */
export function formatSeconds(seconds: number): string {
  const s = Math.max(0, Math.floor(seconds));
  if (s < 60) {
    return `${s}s`;
  }
  if (s < 3600) {
    return `${Math.floor(s / 60)}m`;
  }
  if (s < 86400) {
    return `${Math.floor(s / 3600)}h`;
  }
  return `${Math.floor(s / 86400)}d`;
}

/** Seconds since an RFC 3339 time, or null when it is missing or unreadable. */
export function secondsSince(at: string | null, now = Date.now()): number | null {
  if (at === null) {
    return null;
  }
  const ms = Date.parse(at);
  return Number.isNaN(ms) ? null : Math.max(0, (now - ms) / 1000);
}

/** The time a rail issue waits, "—" when the daemon has no `fired_at` for it. */
export function formatAge(at: string | null, now = Date.now()): string {
  const s = secondsSince(at, now);
  return s === null ? "—" : formatSeconds(s);
}
