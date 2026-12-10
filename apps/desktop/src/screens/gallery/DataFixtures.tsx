import {
  formatCost,
  formatDuration,
  formatTokens,
  issueStatusLabel,
  stationName,
  Timestamp,
} from "@fogon/ui";
import type { ReactNode } from "react";

/** Whether a fixture is shown alone (overlays open by themselves then, and stay closed in the full page). */
export interface FixtureContext {
  alone: boolean;
}

/** The gallery's clock and zone: fixed, so the relative times and their captures never change. */
export const NOW = "2026-12-10T17:00:00Z";
export const ZONE = "UTC";

/** `minutes` before the gallery's clock, as the daemon sends it. */
export function minutesAgo(minutes: number): string {
  return new Date(Date.parse(NOW) - minutes * 60_000).toISOString();
}

function Pair({ raw, shown }: { raw: string; shown: ReactNode }) {
  return (
    <>
      <dt className="font-mono text-label text-ink-faint">{raw}</dt>
      <dd className="text-body-sm text-ink-foreground tabular-nums">{shown}</dd>
    </>
  );
}

/** The data and display components of `packages/ui`, one fixture each. */
export const DATA_FIXTURES: Record<string, (context: FixtureContext) => ReactNode> = {
  timestamp: () => (
    <dl className="grid max-w-md grid-cols-[10rem_1fr] gap-x-4 gap-y-2">
      <Pair raw="40 s ago" shown={<Timestamp at={minutesAgo(0.66)} now={NOW} timeZone={ZONE} />} />
      <Pair raw="5 min ago" shown={<Timestamp at={minutesAgo(5)} now={NOW} timeZone={ZONE} />} />
      <Pair raw="3 h ago" shown={<Timestamp at={minutesAgo(180)} now={NOW} timeZone={ZONE} />} />
      <Pair
        raw="2 days ago"
        shown={<Timestamp at={minutesAgo(2 * 1440)} now={NOW} timeZone={ZONE} />}
      />
      <Pair
        raw="9 days ago"
        shown={<Timestamp at={minutesAgo(9 * 1440)} now={NOW} timeZone={ZONE} />}
      />
      <Pair
        raw='format="time"'
        shown={<Timestamp at={minutesAgo(5)} format="time" timeZone={ZONE} />}
      />
      <Pair
        raw='format="datetime"'
        shown={<Timestamp at={minutesAgo(5)} format="datetime" timeZone={ZONE} />}
      />
    </dl>
  ),
  labels: () => (
    <dl className="grid max-w-md grid-cols-[10rem_1fr] gap-x-4 gap-y-2">
      <Pair raw="in_dev" shown={issueStatusLabel("in_dev")} />
      <Pair raw="ready_for_human" shown={issueStatusLabel("ready_for_human")} />
      <Pair raw="chief-of-staff" shown={stationName("chief-of-staff")} />
      <Pair raw="unmapped" shown={stationName("unmapped")} />
      <Pair raw="1355100 (micros)" shown={formatCost(1_355_100)} />
      <Pair raw="744 (seconds)" shown={formatDuration(744)} />
      <Pair raw="99400 (tokens)" shown={formatTokens(99_400)} />
    </dl>
  ),
};
