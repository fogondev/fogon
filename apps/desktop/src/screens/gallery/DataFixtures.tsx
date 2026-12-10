import {
  AVATAR_SIZES,
  formatCost,
  formatDuration,
  formatTokens,
  IssueLink,
  issueStatusLabel,
  Kbd,
  Monogram,
  StationAvatar,
  StatusBadge,
  StatusDot,
  stationName,
  Timestamp,
} from "@fogon/ui";
import { STATUS_KEYS } from "@fogon/ui-tokens/status";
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

/** The five stations and two the kit has no color for. */
export const GALLERY_STATIONS = [
  "chief-of-staff",
  "architect",
  "developer",
  "devops",
  "ciso",
  "qa",
  "release-manager",
] as const;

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
  "status-badge": () => (
    <div className="flex flex-col gap-3">
      <div className="flex flex-wrap items-center gap-2">
        {STATUS_KEYS.map((status) => (
          <StatusBadge key={status} status={status} />
        ))}
      </div>
      <div className="flex flex-wrap items-center gap-2">
        {STATUS_KEYS.map((status) => (
          <StatusBadge key={status} status={status} size="sm" />
        ))}
      </div>
      <div className="flex flex-wrap items-center gap-2">
        <StatusBadge status="cooking" size="sm" label={issueStatusLabel("in_dev")} />
        <StatusBadge status="waiting" size="sm" label={issueStatusLabel("ready_for_human")} />
      </div>
    </div>
  ),
  "status-dot": () => (
    <div className="flex flex-wrap items-center gap-5">
      {STATUS_KEYS.map((status) => (
        <span key={status} className="inline-flex items-center gap-2 text-body-sm text-ink-muted">
          <StatusDot status={status} decorative />
          {status}
        </span>
      ))}
    </div>
  ),
  "station-avatar": () => (
    <div className="flex flex-col gap-4">
      {(["icon", "initials"] as const).map((variant) => (
        <div key={variant} className="flex flex-wrap items-center gap-3">
          {GALLERY_STATIONS.map((station) => (
            <StationAvatar
              key={station}
              station={station}
              variant={variant}
              label={stationName(station)}
            />
          ))}
        </div>
      ))}
      <div className="flex flex-wrap items-end gap-3">
        {AVATAR_SIZES.map((size) => (
          <StationAvatar key={size} station="developer" size={size} status="cooking" />
        ))}
        <StationAvatar station="chief-of-staff" size="lg" status="waiting" />
        <StationAvatar station="ciso" size="lg" status="idle" />
      </div>
      <ul className="flex max-w-xs flex-col gap-2">
        {GALLERY_STATIONS.slice(0, 5).map((station) => (
          <li key={station} className="flex items-center gap-2 text-body-sm text-ink-foreground">
            <StationAvatar station={station} size="xs" />
            {stationName(station)}
          </li>
        ))}
      </ul>
    </div>
  ),
  monogram: () => (
    <div className="flex flex-wrap items-center gap-3">
      <Monogram name="fogon" active />
      <Monogram name="fogon.dev" />
      <Monogram name="kitchen-sink" size="sm" />
      <Monogram name="Waitlist" size="default" />
      <Monogram name="api" size="lg" label="Project api" />
    </div>
  ),
  "issue-link": () => (
    <div className="flex max-w-sm flex-col gap-2 text-body-sm">
      <IssueLink issueKey="FOGO-2" title="Landing page hero and pricing copy" href="#issue" />
      <IssueLink
        issueKey="FOGO-153"
        title="The waitlist API answers 429 when a burst of signups arrives at once from one address"
        href="#issue"
      />
      <IssueLink issueKey="FOGO-7" href="#issue" />
      <IssueLink issueKey="FOGO-9" title="Plain text, no link" />
    </div>
  ),
  kbd: () => (
    <div className="flex flex-wrap items-center gap-4 text-body-sm text-ink-muted">
      <span className="inline-flex items-center gap-2">
        Search <Kbd keys={["⌘", "K"]} label="Command K" />
      </span>
      <span className="inline-flex items-center gap-2">
        Close <Kbd keys={["Esc"]} />
      </span>
      <span className="inline-flex items-center gap-2">
        New line <Kbd keys={["Shift", "Enter"]} />
      </span>
      <span className="inline-flex items-center gap-2">
        Collapse the sidebar <Kbd keys={["⌘", "\\"]} label="Command backslash" />
      </span>
    </div>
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
