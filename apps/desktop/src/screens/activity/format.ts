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
