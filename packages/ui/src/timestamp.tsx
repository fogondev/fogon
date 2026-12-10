import { type HTMLAttributes, useEffect, useState } from "react";
import {
  formatAbsoluteTime,
  formatClockTime,
  formatDay,
  formatRelativeTime,
  type Instant,
  toEpoch,
} from "./labels.ts";
import { cn } from "./lib/cn.ts";

/** What a {@link Timestamp} shows: how long ago, the time of day, the day, or both. */
export type TimestampFormat = "relative" | "time" | "date" | "datetime";

/** Props of {@link Timestamp}. */
export interface TimestampProps extends Omit<HTMLAttributes<HTMLTimeElement>, "children"> {
  /** The moment: an RFC 3339 string from the daemon, a `Date` or epoch milliseconds. */
  at: Instant;
  format?: TimestampFormat;
  /** A fixed clock (tests and the gallery). Without it, a relative time follows the real clock. */
  now?: Instant;
  /** A fixed zone (tests and the gallery); the local zone by default. */
  timeZone?: string;
}

/** How often a relative time must be redrawn to stay right: often while it is minutes old, rarely after. */
function refreshEvery(ageMs: number): number {
  if (ageMs < 3_600_000) {
    return 15_000;
  }
  return 300_000;
}

/** The real clock, redrawn as often as a relative time of `at` needs. */
function useNow(at: number | null, enabled: boolean): number {
  const [now, setNow] = useState(() => Date.now());
  const period = at === null ? null : refreshEvery(Math.abs(now - at));
  useEffect(() => {
    if (!enabled || period === null) {
      return;
    }
    const id = setInterval(() => setNow(Date.now()), period);
    return () => clearInterval(id);
  }, [enabled, period]);
  return now;
}

/**
 * A moment in time: "5m ago" (by default) with the full date in its title, as a `<time>` with the machine
 * instant. A relative time keeps itself current. Nothing renders when the moment cannot be read.
 */
export function Timestamp({
  at,
  format = "relative",
  now,
  timeZone,
  className,
  ...props
}: TimestampProps) {
  const ms = toEpoch(at);
  const live = useNow(ms, format === "relative" && now === undefined);
  if (ms === null) {
    return null;
  }
  const options = { now: now ?? live, timeZone };
  const text =
    format === "relative"
      ? formatRelativeTime(ms, options)
      : format === "time"
        ? formatClockTime(ms, options)
        : format === "date"
          ? formatDay(ms, options)
          : formatAbsoluteTime(ms, options);
  return (
    <time
      dateTime={new Date(ms).toISOString()}
      title={formatAbsoluteTime(ms, options) ?? undefined}
      className={cn("whitespace-nowrap tabular-nums", className)}
      {...props}
    >
      {text}
    </time>
  );
}
